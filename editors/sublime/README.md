# LSP-goto

Portals in your comments for Sublime Text: every `GOTO` comment sharing an id, in any file and language, forms a ring you can jump around. This is the Sublime Text client for [goto-lsp](https://github.com/JGJP/goto); see that repo for the full description.

```ts
fetchUser(id) // GOTO: user payload
```

```py
return user.to_json()  # GOTO: user payload
```

## Install

Install [LSP](https://packagecontrol.io/packages/LSP), then **LSP-goto** from Package Control. The server binary downloads on first start.

## Usage

On a GOTO line:

- **LSP-goto: Next in Ring** / **LSP-goto: Previous in Ring** (command palette) jump around the ring. LSP's Goto Definition / Goto Declaration do the same.
- LSP: Find References lists the whole ring.
- An unpaired GOTO gets a warning, with code actions to remove it or delete a whole ring.

To cycle with F12 / Cmd+Shift+F12 (Ctrl+Shift+F12 on Windows and Linux) only while the caret is on a GOTO comment, open **Preferences: LSP-goto Key Bindings** and copy the example bindings into your user key bindings.

## Settings

**Preferences: LSP-goto Settings**. To use a `goto-lsp` from your `PATH` instead of the downloaded one, set `"command": ["goto-lsp"]`.

This package is developed in [JGJP/goto](https://github.com/JGJP/goto/tree/main/editors/sublime); please open issues and pull requests there.
