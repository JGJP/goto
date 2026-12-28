import * as assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as path from 'node:path';
import * as vscode from 'vscode';

const root = vscode.workspace.workspaceFolders![0].uri;
const uri = (name: string) => vscode.Uri.joinPath(root, name);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function until<T>(what: string, fn: () => T | Promise<T>, ms = 20_000): Promise<NonNullable<T>> {
  const deadline = Date.now() + ms;
  let last: T;
  do {
    last = await fn();
    if (last) return last as NonNullable<T>;
    await sleep(100);
  } while (Date.now() < deadline);
  throw new Error(`timed out waiting for ${what}`);
}

function where() {
  const e = vscode.window.activeTextEditor!;
  return `${path.basename(e.document.uri.fsPath)}:${e.selection.active.line}`;
}

async function openAt(name: string, line: number, character = 0) {
  const editor = await vscode.window.showTextDocument(uri(name));
  editor.selection = new vscode.Selection(line, character, line, character);
  // let the extension's selection listener update goto.onComment
  await sleep(200);
  return editor;
}

const gotoDiagnostics = (name: string) =>
  vscode.languages.getDiagnostics(uri(name)).filter((d) => d.source === 'goto');

// Real key presses through the renderer's DevTools protocol, so keybinding `when` clauses are
// resolved by the workbench exactly as for a user.
async function press(key: 'F12', modifiers: { shift?: boolean; mod?: boolean } = {}) {
  const port = process.env.GOTO_TEST_CDP_PORT;
  const targets: { type: string; url: string; webSocketDebuggerUrl: string }[] = await (
    await fetch(`http://127.0.0.1:${port}/json/list`)
  ).json();
  const page = targets.find((t) => t.type === 'page' && t.url.includes('workbench'));
  assert.ok(page, 'workbench renderer target');
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r, e) => ((ws.onopen = r), (ws.onerror = e)));
  let id = 0;
  const pending = new Map<number, () => void>();
  ws.onmessage = (m) => pending.get(JSON.parse(String(m.data)).id)?.();
  const send = (method: string, params: object) =>
    new Promise<void>((r) => {
      pending.set(++id, r);
      ws.send(JSON.stringify({ id, method, params }));
    });
  const mod = modifiers.mod ? (process.platform === 'darwin' ? 4 : 2) : 0;
  const bits = mod | (modifiers.shift ? 8 : 0);
  const event = { key, code: key, windowsVirtualKeyCode: 123, nativeVirtualKeyCode: 123, modifiers: bits };
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...event });
  await send('Input.dispatchKeyEvent', { type: 'keyUp', ...event });
  ws.close();
}

suite('GOTO', () => {
  test('activates and starts the language client', async () => {
    const ext = vscode.extensions.getExtension('jgjp.goto');
    assert.ok(ext, 'extension is installed');
    await ext.activate();
    assert.ok(ext.isActive);
    const installed = process.env.GOTO_TEST_EXTENSIONS_DIR;
    if (installed) {
      assert.ok(fs.realpathSync(ext.extensionPath).startsWith(fs.realpathSync(installed)), ext.extensionPath);
      assert.equal(vscode.workspace.getConfiguration('goto').get('serverPath'), '');
      assert.ok(fs.existsSync(path.join(ext.extensionPath, 'server', 'goto-lsp')), 'bundled server');
    }
    // published by the server after its workspace scan, without opening anything
    await until('diagnostics from the server', () => gotoDiagnostics('app.ts').length);
  });

  test('goto.next and goto.previous cycle the ring', async () => {
    await openAt('app.ts', 4, 12);
    const visited = [];
    for (let i = 0; i < 3; i++) {
      await vscode.commands.executeCommand('goto.next');
      visited.push(where());
    }
    // [1] first, then unindexed by path
    assert.deepEqual(visited, ['routes.py:1', 'notes.md:2', 'app.ts:4']);
    await vscode.commands.executeCommand('goto.previous');
    assert.equal(where(), 'notes.md:2');

    await openAt('app.ts', 5);
    await vscode.commands.executeCommand('goto.next');
    assert.equal(where(), 'routes.py:2');
    await vscode.commands.executeCommand('goto.next');
    assert.equal(where(), 'app.ts:5');

    await openAt('app.ts', 0);
    await vscode.commands.executeCommand('goto.next');
    assert.equal(where(), 'app.ts:0', 'no-op off a GOTO line');

    await openAt('app.ts', 4);
    await vscode.commands.executeCommand('goto.next');
    assert.equal(where(), 'app.ts:4', 'no-op on code before a trailing GOTO comment');
  });

  test('F12 cycles on a GOTO comment and is Go to Definition elsewhere', async () => {
    await openAt('app.ts', 4, 12);
    await press('F12');
    await until('F12 to routes.py:1', () => where() === 'routes.py:1', 5000);
    await press('F12');
    await until('F12 to notes.md:2', () => where() === 'notes.md:2', 5000);
    // Mod+Shift+F12 is Peek Implementation unless goto.onComment holds
    await press('F12', { mod: true, shift: true });
    await until('Mod+Shift+F12 back to routes.py:1', () => where() === 'routes.py:1', 5000);

    // `helper()` on a plain line, and before a trailing GOTO comment: F12 must reach the
    // TypeScript definition, not goto.next
    for (const line of [7, 4]) {
      await openAt('app.ts', line, line === 7 ? 21 : 0);
      await until(
        `F12 from line ${line} to the definition of helper`,
        async () => {
          if (where() === `app.ts:${line}`) await press('F12');
          await sleep(500);
          return where() === 'app.ts:0';
        },
        30_000,
      );
    }
  });

  test('Go to Definition includes the next portal', async () => {
    const results = await vscode.commands.executeCommand<(vscode.Location | vscode.LocationLink)[]>(
      'vscode.executeDefinitionProvider',
      uri('app.ts'),
      new vscode.Position(4, 12),
    );
    const targets = results.map((r) =>
      'targetUri' in r ? `${path.basename(r.targetUri.fsPath)}:${r.targetRange.start.line}` : `${path.basename(r.uri.fsPath)}:${r.range.start.line}`,
    );
    assert.ok(targets.includes('routes.py:1'), targets.join(', '));
  });

  test('diagnostics flag an unpaired GOTO until it gets a partner', async () => {
    const [d] = await until('lonely diagnostic', () => gotoDiagnostics('app.ts'));
    assert.equal(d.range.start.line, 6);
    assert.equal(d.severity, vscode.DiagnosticSeverity.Warning);
    assert.match(d.message, /'lonely'/);

    const routes = await vscode.workspace.openTextDocument(uri('routes.py'));
    const edit = new vscode.WorkspaceEdit();
    edit.insert(routes.uri, new vscode.Position(3, 0), '# GOTO: lonely\n');
    assert.ok(await vscode.workspace.applyEdit(edit));
    await until('diagnostic to clear', () => gotoDiagnostics('app.ts').length === 0);

    await vscode.window.showTextDocument(routes);
    await vscode.commands.executeCommand('workbench.action.files.revert');
    await until('diagnostic to return', () => gotoDiagnostics('app.ts').length === 1);
  });

  test('completion offers existing ids after "// GOTO: "', async () => {
    const doc = await vscode.workspace.openTextDocument({ language: 'typescript', content: '// GOTO: ' });
    const list = await vscode.commands.executeCommand<vscode.CompletionList>(
      'vscode.executeCompletionItemProvider',
      doc.uri,
      new vscode.Position(0, 9),
    );
    const labels = list.items.map((i) => (typeof i.label === 'string' ? i.label : i.label.label));
    for (const id of ['user payload', 'ordered', 'lonely']) assert.ok(labels.includes(id), labels.join(', '));
  });

  test("code action deletes a ring everywhere and keeps code before the comment", async () => {
    const actions = await vscode.commands.executeCommand<vscode.CodeAction[]>(
      'vscode.executeCodeActionProvider',
      uri('app.ts'),
      new vscode.Range(4, 0, 4, 0),
    );
    const action = actions.find((a) => a.title.startsWith("Delete GOTO 'user payload' everywhere"));
    assert.ok(action?.edit, actions.map((a) => a.title).join(', '));
    assert.ok(await vscode.workspace.applyEdit(action.edit));

    const text = async (name: string) => (await vscode.workspace.openTextDocument(uri(name))).getText();
    assert.equal(
      await text('app.ts'),
      'export function helper(): number {\n  return 1;\n}\n\nhelper();\n// GOTO[0]: ordered\n' +
        'export const answer = helper(); // GOTO: lonely\nexport const again = helper();\n',
    );
    assert.equal(await text('routes.py'), 'def handler():\n    return {}\n# GOTO: ordered\n');
    assert.equal(await text('notes.md'), '# Notes\n\n');
  });

  suiteTeardown(() => vscode.commands.executeCommand('_workbench.revertAllDirty'));
});
