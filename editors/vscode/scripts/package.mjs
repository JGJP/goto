// Usage: node scripts/package.mjs <vscode-target> [path/to/goto-lsp]
// Without a binary path, uses server/target/<rust-target>/release/goto-lsp from the repo.
import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const RUST_TARGETS = {
  'darwin-arm64': 'aarch64-apple-darwin',
  'darwin-x64': 'x86_64-apple-darwin',
  'linux-x64': 'x86_64-unknown-linux-musl',
  'linux-arm64': 'aarch64-unknown-linux-musl',
  'win32-x64': 'x86_64-pc-windows-msvc',
};

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const [target, binaryArg] = process.argv.slice(2);
if (!RUST_TARGETS[target]) {
  console.error(`usage: package.mjs <${Object.keys(RUST_TARGETS).join('|')}> [binary]`);
  process.exit(1);
}
const exe = target.startsWith('win32') ? 'goto-lsp.exe' : 'goto-lsp';
const binary = resolve(binaryArg ?? join(root, '../../server/target', RUST_TARGETS[target], 'release', exe));
if (!existsSync(binary)) {
  console.error(`binary not found: ${binary}`);
  process.exit(1);
}

const serverDir = join(root, 'server');
rmSync(serverDir, { recursive: true, force: true });
mkdirSync(serverDir);
copyFileSync(binary, join(serverDir, exe));
chmodSync(join(serverDir, exe), 0o755);

const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, stdio: 'inherit', shell: process.platform === 'win32' });
run('pnpm', ['run', 'build']);
// Dependencies are bundled into dist/extension.js by esbuild.
run('pnpm', ['exec', 'vsce', 'package', '--target', target, '--no-dependencies']);
