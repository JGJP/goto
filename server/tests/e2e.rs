use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Client {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
    diagnostics: Vec<Value>,
}

impl Client {
    fn send(&mut self, msg: Value) {
        let body = msg.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let mut len = 0;
        loop {
            let mut line = String::new();
            self.stdout.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(n) = line.strip_prefix("Content-Length: ") {
                len = n.trim().parse().unwrap();
            }
        }
        let mut buf = vec![0; len];
        self.stdout.read_exact(&mut buf).unwrap();
        serde_json::from_slice(&buf).unwrap()
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let msg = self.recv();
            if msg["id"] == id && msg.get("method").is_none() {
                return msg["result"].clone();
            }
            if msg["method"] == "textDocument/publishDiagnostics" {
                self.diagnostics.push(msg["params"].clone());
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }
}

fn uri(path: &Path) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

fn at(path: &Path, line: u32) -> Value {
    at_col(path, line, 0)
}

fn at_col(path: &Path, line: u32, character: u32) -> Value {
    json!({"textDocument": {"uri": uri(path)}, "position": {"line": line, "character": character}})
}

fn target(loc: &Value) -> (String, u64) {
    (
        loc["uri"].as_str().unwrap().to_string(),
        loc["range"]["start"]["line"].as_u64().unwrap(),
    )
}

#[test]
fn cycles_references_actions_and_diagnostics() {
    let dir = std::env::temp_dir().join(format!("goto-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("node_modules")).unwrap();
    let (a, b, c) = (dir.join("a.ts"), dir.join("b.py"), dir.join("c.md"));
    std::fs::write(&a, "x();\n// GOTO: ring\nfoo(); // GOTO[0]: ring\n").unwrap();
    std::fs::write(&b, "# GOTO: ring\n# GOTO: lonely\n").unwrap();
    std::fs::write(&c, "<!-- GOTO: other -->\n").unwrap();
    std::fs::write(dir.join("node_modules/x.js"), "// GOTO: ring\n").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_goto-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut client = Client {
        stdin: child.stdin.take().unwrap(),
        stdout: BufReader::new(child.stdout.take().unwrap()),
        next_id: 0,
        diagnostics: Vec::new(),
    };
    let caps = client.request(
        "initialize",
        json!({"capabilities": {}, "workspaceFolders": [{"uri": uri(&dir), "name": "t"}]}),
    );
    assert_eq!(caps["serverInfo"]["name"], "goto-lsp");
    client.notify("initialized", json!({}));

    // [0] comes first, then unindexed by file and line: a.ts:2 -> a.ts:1 -> b.py:0 -> a.ts:2
    let next = client.request("textDocument/definition", at_col(&a, 2, 10));
    assert_eq!(target(&next), (uri(&a), 1));
    let next = client.request("textDocument/definition", at(&a, 1));
    assert_eq!(target(&next), (uri(&b), 0));
    let prev = client.request("textDocument/declaration", at_col(&a, 2, 10));
    assert_eq!(target(&prev), (uri(&b), 0));
    assert_eq!(
        client.request("textDocument/definition", at(&a, 0)),
        Value::Null
    );
    assert_eq!(
        client.request("textDocument/definition", at(&b, 1)),
        Value::Null
    );

    let refs = client.request("textDocument/references", at(&b, 0));
    assert_eq!(refs.as_array().unwrap().len(), 3, "node_modules is skipped");

    // unsaved buffer contents win over disk
    client.notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri(&c), "languageId": "markdown", "version": 1,
            "text": "<!-- GOTO: lonely -->\n"}}),
    );
    let next = client.request("textDocument/definition", at(&b, 1));
    assert_eq!(target(&next), (uri(&c), 0));

    let dead: Vec<_> = client
        .diagnostics
        .iter()
        .filter(|d| !d["diagnostics"].as_array().unwrap().is_empty())
        .map(|d| d["uri"].as_str().unwrap().to_string())
        .collect();
    assert!(dead.contains(&uri(&b)) && dead.contains(&uri(&c)));
    let last = client
        .diagnostics
        .iter()
        .rev()
        .find(|d| d["uri"] == uri(&b))
        .unwrap();
    assert!(
        last["diagnostics"].as_array().unwrap().is_empty(),
        "lonely is paired now"
    );

    let actions = client.request(
        "textDocument/codeAction",
        json!({"textDocument": {"uri": uri(&a)},
            "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 0}},
            "context": {"diagnostics": []}}),
    );
    let edit = &actions[0]["edit"]["changes"];
    assert_eq!(edit.as_object().unwrap().len(), 2);
    let a_edits = edit[uri(&a)].as_array().unwrap();
    let trailing = a_edits
        .iter()
        .find(|e| e["range"]["start"]["line"] == 2)
        .unwrap();
    assert_eq!(trailing["range"]["start"]["character"], 6, "keeps foo();");

    client.notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri(&a), "languageId": "typescript", "version": 1,
            "text": "// GOTO: "}}),
    );
    let mut pos = at(&a, 0);
    pos["position"]["character"] = json!(9);
    let items = client.request("textDocument/completion", pos);
    let items = items.as_array().unwrap();
    let labels: Vec<_> = items.iter().map(|i| i["label"].as_str().unwrap()).collect();
    assert!(labels.contains(&"ring") && labels.contains(&"lonely"));
    let ring = items.iter().find(|i| i["label"] == "ring").unwrap();
    assert_eq!(ring["detail"], "unpaired", "a.ts gotos are gone");

    client.request("shutdown", Value::Null);
    client.notify("exit", Value::Null);
    child.wait().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
