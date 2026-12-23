from __future__ import annotations

import io
import platform
import re
import shutil
import tarfile
import urllib.request
import zipfile
from pathlib import Path

import sublime
import sublime_plugin
from LSP.plugin import LspPlugin, OnPreStartContext, PluginStartError
from LSP.plugin.goto import LspSymbolDeclarationCommand, LspSymbolDefinitionCommand

# The goto-lsp release this package downloads.
SERVER_VERSION = "0.1.0"
RELEASE_URL = "https://github.com/JGJP/goto/releases/download/v{version}/goto-lsp-{target}.{ext}"

# Mirrors GOTO_RE in server/src/parse.rs
GOTO_LINE = re.compile(r"(?://+|/\*+|\*+|#+|<!--|--+|;+|%+|<%--)[ \t]*GOTO\b(?:\[\d+\])?[ \t]*:?[ \t]*\S")


def _target() -> tuple[str, str]:
    arch = "aarch64" if platform.machine().lower() in ("arm64", "aarch64") else "x86_64"
    if sublime.platform() == "osx":
        return arch + "-apple-darwin", "tar.gz"
    if sublime.platform() == "windows":
        return "x86_64-pc-windows-msvc", "zip"
    return arch + "-unknown-linux-musl", "tar.gz"


class Goto(LspPlugin):
    @classmethod
    def binary(cls) -> Path:
        name = "goto-lsp.exe" if sublime.platform() == "windows" else "goto-lsp"
        return cls.plugin_storage_path / SERVER_VERSION / name

    @classmethod
    def on_pre_start_async(cls, context: OnPreStartContext) -> None:
        binary = cls.binary()
        context.variables["goto_lsp"] = str(binary)
        if context.configuration.command != ["${goto_lsp}"] or binary.exists():
            return
        target, ext = _target()
        url = RELEASE_URL.format(version=SERVER_VERSION, target=target, ext=ext)
        try:
            with urllib.request.urlopen(url) as response:
                data = io.BytesIO(response.read())
        except OSError as e:
            raise PluginStartError("Could not download goto-lsp from {}: {}".format(url, e))
        shutil.rmtree(str(cls.plugin_storage_path), ignore_errors=True)
        binary.parent.mkdir(parents=True)
        if ext == "zip":
            zipfile.ZipFile(data).extractall(str(binary.parent))
        else:
            tarfile.open(fileobj=data).extractall(str(binary.parent))
        binary.chmod(0o755)


class _GotoSession:
    session_name = "LSP-goto"

    # LSP picks the best-scoring session regardless of session_name; only ask goto-lsp
    def best_session(self, capability, point=None):
        return self.session_by_name(self.session_name)


class LspGotoNextCommand(_GotoSession, LspSymbolDefinitionCommand):
    fallback_command = ""


class LspGotoPreviousCommand(_GotoSession, LspSymbolDeclarationCommand):
    pass


class GotoContextListener(sublime_plugin.EventListener):
    def on_query_context(self, view, key, operator, operand, match_all):
        if key != "goto.on_goto_line":
            return None
        sel = view.sel()
        hit = bool(sel) and bool(GOTO_LINE.search(view.substr(view.line(sel[0].b))))
        if operator == sublime.OP_EQUAL:
            return hit == bool(operand)
        if operator == sublime.OP_NOT_EQUAL:
            return hit != bool(operand)
        return None


def plugin_loaded() -> None:
    Goto.register()


def plugin_unloaded() -> None:
    Goto.unregister()
