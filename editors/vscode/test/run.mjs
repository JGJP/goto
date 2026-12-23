// Usage: node test/run.mjs [path/to/goto.vsix]
// Without a VSIX, runs the suite against this checkout with goto.serverPath pointing at
// $GOTO_SERVER (default: server/target/release/goto-lsp). With one, installs it into an isolated
// extensions dir and runs the suite against it, using the bundled server.
import { execFileSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  downloadAndUnzipVSCode,
  resolveCliArgsFromVSCodeExecutablePath,
  runTests,
} from '@vscode/test-electron';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const vsix = process.argv[2] && resolve(process.argv[2]);
const exe = process.platform === 'win32' ? 'goto-lsp.exe' : 'goto-lsp';
const server = resolve(process.env.GOTO_SERVER ?? join(root, '../../server/target/release', exe));
if (!vsix && !existsSync(server)) {
  console.error(`server not found: ${server} (cargo build --release in server/, or set GOTO_SERVER)`);
  process.exit(1);
}

const freePort = () =>
  new Promise((done) => {
    const s = createServer().listen(0, '127.0.0.1', () => {
      const { port } = s.address();
      s.close(() => done(port));
    });
  });

const vscode = await downloadAndUnzipVSCode({
  version: process.env.VSCODE_VERSION ?? 'stable',
  cachePath: join(root, '.vscode-test'),
});
const tmp = mkdtempSync(join(tmpdir(), 'goto-vscode-'));
const workspace = join(tmp, 'workspace');
cpSync(join(root, 'test/fixture'), workspace, { recursive: true });
mkdirSync(join(workspace, '.vscode'));
writeFileSync(
  join(workspace, '.vscode/settings.json'),
  JSON.stringify(vsix ? {} : { 'goto.serverPath': server }),
);
mkdirSync(join(tmp, 'user/User'), { recursive: true });
writeFileSync(join(tmp, 'user/User/settings.json'), JSON.stringify({ 'chat.disableAIFeatures': true }));
const profile = [`--user-data-dir=${join(tmp, 'user')}`, `--extensions-dir=${join(tmp, 'extensions')}`];

if (vsix) {
  const [cli, ...args] = resolveCliArgsFromVSCodeExecutablePath(vscode, { reuseMachineInstall: true });
  execFileSync(cli, [...args, ...profile, '--install-extension', vsix], {
    stdio: 'inherit',
    shell: process.platform === 'win32',
  });
}

const cdpPort = await freePort();
let code = 1;
try {
  code = await runTests({
    vscodeExecutablePath: vscode,
    // The VSIX run needs some development extension to host the tests; an empty one keeps the
    // installed GOTO the only copy.
    extensionDevelopmentPath: vsix ? join(root, 'test/vsix-host') : root,
    extensionTestsPath: join(root, 'out/test/index.js'),
    launchArgs: [workspace, ...profile, `--remote-debugging-port=${cdpPort}`],
    extensionTestsEnv: {
      GOTO_TEST_CDP_PORT: String(cdpPort),
      GOTO_TEST_EXTENSIONS_DIR: vsix ? join(tmp, 'extensions') : undefined,
    },
  });
} catch (err) {
  console.error(err);
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
process.exit(code);
