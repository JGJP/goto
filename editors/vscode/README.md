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

The format is a comment delimiter, `GOTO`, an optional `[N]` order index, an optional colon, and the id.

## Usage

- **F12** on a GOTO line jumps to the next GOTO in the ring; **Shift+Cmd+F12** (Shift+Ctrl+F12 on Windows/Linux) to the previous. Elsewhere F12 is your normal Go to Definition.
- **GOTO: Next in Ring** / **GOTO: Previous in Ring** in the Command Palette.
- Find References lists the whole ring, workspace symbols search GOTOs by id, and ids complete after `GOTO:`.
- Dead GOTOs (an id with no partner) get a warning and a quick fix.

The `goto-lsp` server is bundled. To use your own build, set `goto.serverPath`.

More, including other editors: [github.com/JGJP/goto](https://github.com/JGJP/goto).
