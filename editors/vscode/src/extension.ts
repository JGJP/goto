import * as fs from 'node:fs';
import * as path from 'node:path';
import * as vscode from 'vscode';
import { LanguageClient, Location } from 'vscode-languageclient/node';

// Cheap mirror of GOTO_RE in server/src/parse.rs: a comment delimiter, GOTO, optional [N], optional colon, an id.
const GOTO_RE = /(?:\/\/+|\/\*+|\*+|#+|<!--|--+|;+|%+|<%--)[ \t]*GOTO\b(?:\[\d+\])?[ \t]*:?[ \t]*[^\s:]/;

let client: LanguageClient | undefined;

export async function activate(context: vscode.ExtensionContext) {
  const command = findServer(context);
  if (!command) {
    vscode.window.showErrorMessage(
      'GOTO: goto-lsp not found. Set "goto.serverPath" or put goto-lsp on your PATH.',
    );
    return;
  }

  client = new LanguageClient(
    'goto',
    'GOTO',
    { command },
    { documentSelector: [{ scheme: 'file' }, { scheme: 'untitled' }] },
  );

  const updateContext = (editor = vscode.window.activeTextEditor) => {
    const match = editor && GOTO_RE.exec(editor.document.lineAt(editor.selection.active.line).text);
    // only on the comment itself, so F12 on code before a trailing comment still goes to its definition
    const onComment = !!match && editor.selection.active.character >= match.index;
    vscode.commands.executeCommand('setContext', 'goto.onComment', onComment);
  };

  context.subscriptions.push(
    vscode.commands.registerCommand('goto.next', () => jump('textDocument/definition')),
    vscode.commands.registerCommand('goto.previous', () => jump('textDocument/declaration')),
    vscode.window.onDidChangeTextEditorSelection((e) => updateContext(e.textEditor)),
    vscode.window.onDidChangeActiveTextEditor(updateContext),
  );
  updateContext();

  try {
    await client.start();
  } catch (err) {
    vscode.window.showErrorMessage(`GOTO: failed to start ${command}: ${err}`);
  }
}

export function deactivate() {
  return client?.stop();
}

function findServer(context: vscode.ExtensionContext): string | undefined {
  const exe = process.platform === 'win32' ? 'goto-lsp.exe' : 'goto-lsp';
  const configured = vscode.workspace.getConfiguration('goto').get<string>('serverPath');
  if (configured) return configured;
  const bundled = context.asAbsolutePath(path.join('server', exe));
  if (fs.existsSync(bundled)) return bundled;
  return (process.env.PATH ?? '')
    .split(path.delimiter)
    .map((dir) => path.join(dir, exe))
    .find((p) => fs.existsSync(p));
}

async function jump(method: string) {
  const editor = vscode.window.activeTextEditor;
  if (!client || !editor) return;
  const params = client.code2ProtocolConverter.asTextDocumentPositionParams(editor.document, editor.selection.active);
  const result = await client.sendRequest<Location | Location[] | null>(method, params);
  const loc = Array.isArray(result) ? result[0] : result;
  if (!loc) return;
  const target = client.protocol2CodeConverter.asLocation(loc);
  await vscode.window.showTextDocument(target.uri, { selection: target.range });
}
