mod parse;

use std::collections::HashMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crossbeam_channel::{Receiver, Sender, select, unbounded};
use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use lsp_types::notification::{self as notif, Notification as _};
use lsp_types::request::{self as req, Request as _};
use lsp_types::*;
use parse::Goto;
use serde_json::{Value, json};

const MAX_FILE_SIZE: u64 = 2 * 1024 * 1024;
const HIDDEN_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "coverage",
];

type Files = HashMap<String, Vec<Goto>>;

struct Server {
    conn: Connection,
    roots: Vec<PathBuf>,
    /// Open buffers, keyed by normalized uri. These win over `disk`.
    open: HashMap<String, (String, Vec<Goto>)>,
    /// Files on disk that contain gotos.
    disk: Files,
    disk_ready: bool,
    published: HashMap<String, Vec<Diagnostic>>,
    scans: (Sender<Files>, Receiver<Files>),
    next_request: i32,
}

fn main() -> Result<(), Box<dyn Error + Sync + Send>> {
    if std::env::args().any(|a| a == "--version") {
        println!("goto-lsp {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let (conn, io) = Connection::stdio();
    let capabilities = ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncKind::FULL.into()),
        definition_provider: Some(OneOf::Left(true)),
        declaration_provider: Some(DeclarationCapability::Simple(true)),
        references_provider: Some(OneOf::Left(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(CodeActionProviderCapability::Simple(true)),
        completion_provider: Some(CompletionOptions {
            trigger_characters: Some(vec![":".into()]),
            ..Default::default()
        }),
        workspace: Some(WorkspaceServerCapabilities {
            workspace_folders: Some(WorkspaceFoldersServerCapabilities {
                supported: Some(true),
                change_notifications: Some(OneOf::Left(true)),
            }),
            file_operations: None,
        }),
        ..Default::default()
    };
    let init = json!({
        "capabilities": capabilities,
        "serverInfo": { "name": "goto-lsp", "version": env!("CARGO_PKG_VERSION") },
    });
    let (id, params) = conn.initialize_start()?;
    let params: InitializeParams = serde_json::from_value(params)?;
    conn.initialize_finish(id, init)?;

    let mut server = Server {
        conn,
        roots: initial_roots(&params),
        open: HashMap::new(),
        disk: HashMap::new(),
        disk_ready: false,
        published: HashMap::new(),
        scans: unbounded(),
        next_request: 0,
    };
    if watch_supported(&params) {
        server.register_watcher();
    }
    server.scan_in_background();
    server.run()?;
    drop(server);
    io.join()?;
    Ok(())
}

fn initial_roots(params: &InitializeParams) -> Vec<PathBuf> {
    if let Some(folders) = &params.workspace_folders {
        return folders.iter().filter_map(|f| uri_path(&f.uri)).collect();
    }
    #[allow(deprecated)]
    params
        .root_uri
        .as_ref()
        .and_then(uri_path)
        .into_iter()
        .collect()
}

fn watch_supported(params: &InitializeParams) -> bool {
    let watch = params
        .capabilities
        .workspace
        .as_ref()
        .and_then(|w| w.did_change_watched_files);
    watch.and_then(|w| w.dynamic_registration).unwrap_or(false)
}

fn uri_path(uri: &Uri) -> Option<PathBuf> {
    url::Url::parse(uri.as_str()).ok()?.to_file_path().ok()
}

fn path_key(path: &Path) -> Option<String> {
    Some(url::Url::from_file_path(path).ok()?.to_string())
}

/// Clients spell the same file differently (e.g. `c%3A` vs `c:`), so key by a re-encoded path.
fn key(uri: &Uri) -> String {
    uri_path(uri)
        .and_then(|p| path_key(&p))
        .unwrap_or_else(|| uri.as_str().to_string())
}

fn to_uri(key: &str) -> Uri {
    Uri::from_str(key).expect("keys are valid uris")
}

fn read_gotos(path: &Path) -> Option<Vec<Goto>> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE_SIZE {
        return None;
    }
    let gotos = parse::parse(&std::fs::read_to_string(path).ok()?);
    (!gotos.is_empty()).then_some(gotos)
}

fn scan(roots: &[PathBuf]) -> Files {
    let mut files = Files::new();
    let Some((first, rest)) = roots.split_first() else {
        return files;
    };
    let mut walk = ignore::WalkBuilder::new(first);
    for root in rest {
        walk.add(root);
    }
    walk.filter_entry(|e| !HIDDEN_DIRS.contains(&e.file_name().to_str().unwrap_or("")));
    for entry in walk.build().flatten() {
        if entry.file_type().is_some_and(|t| t.is_file()) {
            if let (Some(gotos), Some(k)) = (read_gotos(entry.path()), path_key(entry.path())) {
                files.insert(k, gotos);
            }
        }
    }
    files
}

fn is_hidden(path: &Path) -> bool {
    path.components().any(|c| {
        let name = c.as_os_str().to_str().unwrap_or("");
        name.starts_with('.') || HIDDEN_DIRS.contains(&name)
    })
}

fn range(line: u32, start: u32, end: u32) -> Range {
    Range::new(Position::new(line, start), Position::new(line, end))
}

fn location(key: &str, g: &Goto) -> Location {
    Location::new(to_uri(key), range(g.line, g.tag_start, g.tag_end))
}

fn deletion(g: &Goto) -> TextEdit {
    let r = if g.cut_start > 0 {
        range(g.line, g.cut_start, g.line_end)
    } else if g.last_line {
        range(g.line, 0, g.line_end)
    } else {
        Range::new(Position::new(g.line, 0), Position::new(g.line + 1, 0))
    };
    TextEdit::new(r, String::new())
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

impl Server {
    fn run(&mut self) -> Result<(), Box<dyn Error + Sync + Send>> {
        loop {
            select! {
                recv(self.conn.receiver) -> msg => match msg? {
                    Message::Request(r) => {
                        if self.conn.handle_shutdown(&r)? {
                            return Ok(());
                        }
                        self.on_request(r);
                    }
                    Message::Notification(n) => self.on_notification(n),
                    Message::Response(_) => {}
                },
                recv(self.scans.1) -> files => {
                    self.disk = files?;
                    self.disk_ready = true;
                    self.publish_diagnostics();
                }
            }
        }
    }

    fn send(&self, msg: impl Into<Message>) {
        let _ = self.conn.sender.send(msg.into());
    }

    fn scan_in_background(&self) {
        let (roots, tx) = (self.roots.clone(), self.scans.0.clone());
        std::thread::spawn(move || tx.send(scan(&roots)));
    }

    fn register_watcher(&mut self) {
        self.next_request += 1;
        let opts = DidChangeWatchedFilesRegistrationOptions {
            watchers: vec![FileSystemWatcher {
                glob_pattern: GlobPattern::String("**/*".into()),
                kind: None,
            }],
        };
        let params = RegistrationParams {
            registrations: vec![Registration {
                id: "goto-watch".into(),
                method: notif::DidChangeWatchedFiles::METHOD.into(),
                register_options: Some(serde_json::to_value(opts).unwrap()),
            }],
        };
        let id = RequestId::from(format!("goto-{}", self.next_request));
        self.send(Request::new(
            id,
            req::RegisterCapability::METHOD.into(),
            params,
        ));
    }

    // -- state ------------------------------------------------------------------------------

    fn gotos_in(&self, key: &str) -> &[Goto] {
        match self.open.get(key) {
            Some((_, gotos)) => gotos,
            None => self.disk.get(key).map_or(&[], |g| g),
        }
    }

    fn all(&self) -> impl Iterator<Item = (&str, &Goto)> {
        let open = self
            .open
            .iter()
            .flat_map(|(k, (_, g))| g.iter().map(move |g| (k.as_str(), g)));
        let disk = self
            .disk
            .iter()
            .filter(|(k, _)| !self.open.contains_key(*k))
            .flat_map(|(k, g)| g.iter().map(move |g| (k.as_str(), g)));
        open.chain(disk)
    }

    fn counts(&self) -> HashMap<&str, usize> {
        let mut counts = HashMap::new();
        for (_, g) in self.all() {
            *counts.entry(g.id.as_str()).or_default() += 1;
        }
        counts
    }

    /// Every goto sharing `id`, in cycle order: explicit [N] indices first, then the rest by
    /// file and line.
    fn ring(&self, id: &str) -> Vec<(&str, &Goto)> {
        let mut ring: Vec<_> = self.all().filter(|(_, g)| g.id == id).collect();
        ring.sort_by_key(|(k, g)| (g.order.is_none(), g.order, *k, g.line));
        ring
    }

    fn goto_on_line(&self, key: &str, line: u32) -> Option<&Goto> {
        self.gotos_in(key).iter().find(|g| g.line == line)
    }

    /// The goto under the cursor; code before a trailing comment is left to other servers.
    fn goto_at(&self, key: &str, pos: Position) -> Option<&Goto> {
        self.goto_on_line(key, pos.line)
            .filter(|g| pos.character >= g.start)
    }

    fn set_open(&mut self, key: String, text: String) {
        let gotos = parse::parse(&text);
        self.open.insert(key, (text, gotos));
        self.publish_diagnostics();
    }

    fn rescan_file(&mut self, key: &str) {
        let gotos = url::Url::parse(key)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .and_then(|p| if is_hidden(&p) { None } else { read_gotos(&p) });
        match gotos {
            Some(g) => self.disk.insert(key.to_string(), g),
            None => self.disk.remove(key),
        };
    }

    fn publish_diagnostics(&mut self) {
        if !self.disk_ready {
            return;
        }
        let counts = self.counts();
        let mut by_file: HashMap<&str, Vec<Diagnostic>> = HashMap::new();
        for (k, g) in self.all() {
            if counts[g.id.as_str()] == 1 {
                by_file.entry(k).or_default().push(Diagnostic {
                    range: range(g.line, g.tag_start, g.line_end),
                    severity: Some(DiagnosticSeverity::WARNING),
                    source: Some("goto".into()),
                    message: format!("No other GOTO '{}' to cycle to", g.id),
                    ..Default::default()
                });
            }
        }
        let mut now: HashMap<String, Vec<Diagnostic>> = by_file
            .into_iter()
            .map(|(k, d)| (k.to_string(), d))
            .collect();
        for k in self.published.keys() {
            now.entry(k.clone()).or_default();
        }
        for (k, diagnostics) in &now {
            if self.published.get(k).unwrap_or(&Vec::new()) != diagnostics {
                let params = PublishDiagnosticsParams::new(to_uri(k), diagnostics.clone(), None);
                self.send(Notification::new(
                    notif::PublishDiagnostics::METHOD.into(),
                    params,
                ));
            }
        }
        now.retain(|_, d| !d.is_empty());
        self.published = now;
    }

    // -- notifications ----------------------------------------------------------------------

    fn on_notification(&mut self, n: Notification) {
        match n.method.as_str() {
            notif::DidOpenTextDocument::METHOD => {
                if let Ok(p) = serde_json::from_value::<DidOpenTextDocumentParams>(n.params.clone())
                {
                    self.set_open(key(&p.text_document.uri), p.text_document.text);
                }
            }
            notif::DidChangeTextDocument::METHOD => {
                if let Ok(mut p) =
                    serde_json::from_value::<DidChangeTextDocumentParams>(n.params.clone())
                {
                    if let Some(change) = p.content_changes.pop() {
                        self.set_open(key(&p.text_document.uri), change.text);
                    }
                }
            }
            notif::DidCloseTextDocument::METHOD => {
                if let Ok(p) =
                    serde_json::from_value::<DidCloseTextDocumentParams>(n.params.clone())
                {
                    let k = key(&p.text_document.uri);
                    self.open.remove(&k);
                    self.rescan_file(&k);
                    self.publish_diagnostics();
                }
            }
            notif::DidChangeWatchedFiles::METHOD => {
                if let Ok(p) =
                    serde_json::from_value::<DidChangeWatchedFilesParams>(n.params.clone())
                {
                    for change in p.changes {
                        self.rescan_file(&key(&change.uri));
                    }
                    self.publish_diagnostics();
                }
            }
            notif::DidChangeWorkspaceFolders::METHOD => {
                if let Ok(p) =
                    serde_json::from_value::<DidChangeWorkspaceFoldersParams>(n.params.clone())
                {
                    let removed: Vec<_> = p
                        .event
                        .removed
                        .iter()
                        .filter_map(|f| uri_path(&f.uri))
                        .collect();
                    self.roots.retain(|r| !removed.contains(r));
                    self.roots
                        .extend(p.event.added.iter().filter_map(|f| uri_path(&f.uri)));
                    self.scan_in_background();
                }
            }
            _ => {}
        }
    }

    // -- requests ---------------------------------------------------------------------------

    fn on_request(&mut self, r: Request) {
        if !self.disk_ready {
            if let Ok(files) = self.scans.1.recv() {
                self.disk = files;
                self.disk_ready = true;
                self.publish_diagnostics();
            }
        }
        let result = match r.method.as_str() {
            req::GotoDefinition::METHOD => self.cycle(&r, 1),
            req::GotoDeclaration::METHOD => self.cycle(&r, -1),
            req::References::METHOD => self.references(&r),
            req::WorkspaceSymbolRequest::METHOD => self.workspace_symbols(&r),
            req::CodeActionRequest::METHOD => self.code_actions(&r),
            req::Completion::METHOD => self.completion(&r),
            _ => {
                let msg = format!("unhandled method {}", r.method);
                self.send(Response::new_err(
                    r.id,
                    lsp_server::ErrorCode::MethodNotFound as i32,
                    msg,
                ));
                return;
            }
        };
        self.send(Response::new_ok(r.id, result));
    }

    fn position(r: &Request) -> Option<(String, Position)> {
        let p: TextDocumentPositionParams = serde_json::from_value(r.params.clone()).ok()?;
        Some((key(&p.text_document.uri), p.position))
    }

    fn cycle(&mut self, r: &Request, step: isize) -> Value {
        let Some((k, pos)) = Self::position(r) else {
            return Value::Null;
        };
        let Some(id) = self.goto_at(&k, pos).map(|g| g.id.clone()) else {
            return Value::Null;
        };
        if self.ring(&id).len() <= 1 {
            // Files changed outside the editor without a watcher can be stale: rescan once.
            self.disk = scan(&self.roots);
            self.disk_ready = true;
            self.publish_diagnostics();
        }
        let ring = self.ring(&id);
        if ring.len() <= 1 {
            return Value::Null;
        }
        let here = ring
            .iter()
            .position(|(rk, g)| *rk == k && g.line == pos.line)
            .unwrap_or(0);
        let (nk, ng) = ring[(here as isize + step).rem_euclid(ring.len() as isize) as usize];
        json!(location(nk, ng))
    }

    fn references(&self, r: &Request) -> Value {
        let Some((k, pos)) = Self::position(r) else {
            return Value::Null;
        };
        let Some(g) = self.goto_at(&k, pos) else {
            return Value::Null;
        };
        let locations: Vec<_> = self
            .ring(&g.id)
            .iter()
            .map(|(k, g)| location(k, g))
            .collect();
        json!(locations)
    }

    fn workspace_symbols(&self, r: &Request) -> Value {
        let query = r
            .params
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        #[allow(deprecated)]
        let symbols: Vec<_> = self
            .all()
            .filter(|(_, g)| g.id.to_lowercase().contains(&query))
            .map(|(k, g)| SymbolInformation {
                name: format!("GOTO: {}", g.id),
                kind: SymbolKind::KEY,
                tags: None,
                deprecated: None,
                location: location(k, g),
                container_name: None,
            })
            .collect();
        json!(symbols)
    }

    fn workspace_edit<'a>(gotos: impl Iterator<Item = (&'a str, &'a Goto)>) -> WorkspaceEdit {
        let mut changes: HashMap<Uri, Vec<TextEdit>> = HashMap::new();
        for (k, g) in gotos {
            changes.entry(to_uri(k)).or_default().push(deletion(g));
        }
        WorkspaceEdit::new(changes)
    }

    fn code_actions(&self, r: &Request) -> Value {
        let Ok(p) = serde_json::from_value::<CodeActionParams>(r.params.clone()) else {
            return Value::Null;
        };
        let k = key(&p.text_document.uri);
        let Some(g) = self.goto_on_line(&k, p.range.start.line) else {
            return json!([]);
        };
        let counts = self.counts();
        let mut actions = Vec::new();
        let ring = self.ring(&g.id);
        if ring.len() > 1 {
            actions.push(CodeAction {
                title: format!("Delete GOTO '{}' everywhere ({})", g.id, ring.len()),
                kind: Some(CodeActionKind::REFACTOR),
                edit: Some(Self::workspace_edit(ring.into_iter())),
                ..Default::default()
            });
        } else {
            actions.push(CodeAction {
                title: format!("Remove dead GOTO '{}'", g.id),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(p.context.diagnostics.clone()),
                edit: Some(Self::workspace_edit(std::iter::once((k.as_str(), g)))),
                is_preferred: Some(true),
                ..Default::default()
            });
        }
        let dead: Vec<_> = self
            .all()
            .filter(|(_, g)| counts[g.id.as_str()] == 1)
            .collect();
        if dead.len() > 1 {
            actions.push(CodeAction {
                title: format!("Remove all dead GOTOs in workspace ({})", dead.len()),
                kind: Some(CodeActionKind::QUICKFIX),
                edit: Some(Self::workspace_edit(dead.into_iter())),
                ..Default::default()
            });
        }
        json!(actions)
    }

    fn completion(&self, r: &Request) -> Value {
        let Some((k, pos)) = Self::position(r) else {
            return Value::Null;
        };
        let Some((text, _)) = self.open.get(&k) else {
            return Value::Null;
        };
        let Some(line) = text.lines().nth(pos.line as usize) else {
            return Value::Null;
        };
        let before: String = String::from_utf16_lossy(
            &line
                .encode_utf16()
                .take(pos.character as usize)
                .collect::<Vec<_>>(),
        );
        let Some(start) = parse::id_prefix_start(&before) else {
            return Value::Null;
        };
        let replace = range(pos.line, start, pos.character);
        // the half-typed id on this line is itself a goto; leave it out
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for (_, g) in self
            .all()
            .filter(|(gk, g)| !(*gk == k && g.line == pos.line))
        {
            *counts.entry(g.id.as_str()).or_default() += 1;
        }
        let items: Vec<_> = counts
            .iter()
            .map(|(id, n)| CompletionItem {
                label: id.to_string(),
                kind: Some(CompletionItemKind::REFERENCE),
                detail: Some(if *n == 1 {
                    "unpaired".into()
                } else {
                    plural(*n, "portal")
                }),
                // unpaired ids are the ones most likely being completed
                sort_text: Some(format!("{}{}", if *n == 1 { 0 } else { 1 }, id)),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                    replace,
                    id.to_string(),
                ))),
                ..Default::default()
            })
            .collect();
        json!(items)
    }
}
