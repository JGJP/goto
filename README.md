# GOTO

Portals in your comments. Every `GOTO` comment that shares an id, in any file and any language, forms a ring; go to definition on one jumps to the next.

```ts
// api/client.ts
fetchUser(id) // GOTO: user payload
```

```py
# server/routes.py
return user.to_json()  # GOTO: user payload
```

The format is a comment delimiter, `GOTO`, an optional `[N]` order index, an optional colon, and the id. Ids may contain spaces.

| Action | What it does |
| --- | --- |
| Go to definition | Next GOTO in the ring, wrapping around |
| Go to declaration | Previous GOTO in the ring |
| Find references | Every GOTO in the ring |
| Workspace symbols | Search GOTOs by id |
| Completion after `GOTO:` | Existing ids, unpaired ones first |
| Diagnostics | Warns about dead GOTOs (an id with no partner) |
| Code actions | Delete a whole ring, remove a dead GOTO, remove every dead GOTO |

Ring order is explicit `[N]` indices first, then the rest by file path and line. On a line that isn't a GOTO, your other language servers answer go to definition as usual.

Workspace scanning respects `.gitignore` and skips `node_modules`, `target`, `dist`, `build`, `vendor`, `coverage` and files over 2 MB. Unsaved buffer contents win over what's on disk.

## Install

Everything is a thin client around one language server, `goto-lsp`, a single binary attached to each [release](https://github.com/JGJP/goto/releases). Or build it: `cargo install --git https://github.com/JGJP/goto goto-lsp`.

### VS Code, Cursor, VSCodium

Install **GOTO** from the [Marketplace](https://marketplace.visualstudio.com/items?itemName=jgjp.goto) or [Open VSX](https://open-vsx.org/extension/jgjp/goto). The server is bundled.

### Neovim (0.11+)

With [lazy.nvim](https://github.com/folke/lazy.nvim):

```lua
{ "JGJP/goto", build = ":GotoInstall", opts = {} }
```

`:GotoInstall` downloads the server into the plugin directory; without it, `goto-lsp` from your `PATH` is used. The server attaches to every buffer, so `vim.lsp.buf.definition()` (`<C-]>`), `vim.lsp.buf.declaration()` and `grr` work on GOTO lines. `:GotoNext` and `:GotoPrev` ask only this server:

```lua
vim.keymap.set("n", "]g", "<cmd>GotoNext<cr>")
vim.keymap.set("n", "[g", "<cmd>GotoPrev<cr>")
```

### Sublime Text

Install [LSP](https://packagecontrol.io/packages/LSP), then **LSP-goto** from Package Control. The server downloads on first start. Use the `LSP-goto: Next/Previous in Ring` commands, or LSP's Goto Definition / Declaration; **Preferences: LSP-goto Key Bindings** has F12 bindings to copy. Published from this repo to [JGJP/LSP-goto](https://github.com/JGJP/LSP-goto) on each release.

### Zed

Install the **GOTO** extension (`goto-lsp`). The server downloads on first start, unless `goto-lsp` is on your `PATH`. It runs alongside your other language servers; if you've set `language_servers` for a language without `"..."`, add `"goto-lsp"` to that list.

### Helix

Put `goto-lsp` on your `PATH` and add it to the languages you want in `languages.toml`:

```toml
[language-server.goto]
command = "goto-lsp"

[[language]]
name = "typescript"
language-servers = ["typescript-language-server", "goto"]
```

`gd` cycles forward, `gD` backward.

## Layout

| Path | |
| --- | --- |
| `server/` | `goto-lsp`, the Rust language server |
| `editors/vscode/` | VS Code extension |
| `editors/zed/` | Zed extension |
| `editors/sublime/` | Sublime Text package, published as LSP-goto |
| `lua/`, `plugin/` | Neovim plugin (at the root so plugin managers find it) |
