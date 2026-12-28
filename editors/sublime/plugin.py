from __future__ import annotations

import re

import sublime
import sublime_plugin
from LSP.plugin import (
    LspPlugin,
    LspTextCommand,
    OnPreStartContext,
    PluginStartError,
    Request,
    text_document_position_params,
)
from lsp_utils import (
    InstallDirectory,
    PlatformAssets,
    UnsupportedPlatformError,
    download_and_extract_github_asset,
    select_platform_asset,
)

# The goto-lsp release this package downloads.
SERVER_VERSION = "0.1.5"
REPOSITORY = "JGJP/goto"
TARGETS: PlatformAssets = {
    "linux-arm64": "aarch64-unknown-linux-musl",
    "linux-x64": "x86_64-unknown-linux-musl",
    "osx-arm64": "aarch64-apple-darwin",
    "osx-x64": "x86_64-apple-darwin",
    "windows-x64": "x86_64-pc-windows-msvc",
}
IS_WINDOWS = sublime.platform() == "windows"
BINARY_NAME = "goto-lsp.exe" if IS_WINDOWS else "goto-lsp"

# Mirrors GOTO_RE in server/src/parse.rs
GOTO_COMMENT = re.compile(r"(?://+|/\*+|\*+|#+|<!--|--+|;+|%+|<%--)[ \t]*GOTO\b(?:\[\d+\])?[ \t]*:?[ \t]*\S")


class Goto(LspPlugin):
    @classmethod
    def on_pre_start_async(cls, context: OnPreStartContext) -> None:
        if not any("${goto_lsp}" in arg for arg in context.configuration.command):
            return
        try:
            target = select_platform_asset(TARGETS)
        except UnsupportedPlatformError:
            raise PluginStartError(
                'No prebuilt goto-lsp for this system; set "command" to a goto-lsp you built.'
            ) from None
        archive = "goto-lsp-{}.{}".format(target, "zip" if IS_WINDOWS else "tar.gz")
        install_dir = InstallDirectory(cls.plugin_storage_path, "server", SERVER_VERSION, archive)
        server_dir = install_dir.install(
            lambda path: download_and_extract_github_asset(
                REPOSITORY, "v" + SERVER_VERSION, archive, path, executables=[BINARY_NAME]
            )
        )
        context.variables["goto_lsp"] = str(server_dir / BINARY_NAME)


class LspGotoNextCommand(LspTextCommand):
    method = "textDocument/definition"

    def run(self, edit: sublime.Edit) -> None:
        session = self.session_by_name(self.session_name)
        sel = self.view.sel()
        if not session or not sel:
            return
        params = text_document_position_params(self.view, sel[0].b)
        session.send_request(Request(self.method, params, self.view), self._on_result)

    def _on_result(self, location) -> None:
        window = self.view.window()
        if not window:
            return
        if not location:
            window.status_message("No other GOTO in this ring")
            return
        self.view.run_command("add_jump_record", {"selection": [(r.a, r.b) for r in self.view.sel()]})
        window.run_command("lsp_open_location", {"location": location, "session_name": self.session_name})


class LspGotoPreviousCommand(LspGotoNextCommand):
    method = "textDocument/declaration"


class GotoContextListener(sublime_plugin.EventListener):
    def on_query_context(self, view, key, operator, operand, match_all):
        if key != "goto.on_goto_comment":
            return None
        hit = False
        if sel := view.sel():
            line = view.line(sel[0].b)
            m = GOTO_COMMENT.search(view.substr(line))
            # only on the comment itself, so F12 on code before a trailing comment still works
            hit = bool(m) and sel[0].b - line.begin() >= m.start()
        if operator == sublime.OP_EQUAL:
            return hit == bool(operand)
        if operator == sublime.OP_NOT_EQUAL:
            return hit != bool(operand)
        return None


def plugin_loaded() -> None:
    Goto.register()


def plugin_unloaded() -> None:
    Goto.unregister()
