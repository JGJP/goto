use std::fs;

use zed_extension_api::{
    self as zed, Architecture, DownloadedFileType, GithubReleaseOptions, LanguageServerId,
    LanguageServerInstallationStatus, Os, Result,
};

const REPO: &str = "JGJP/goto";
const SERVER: &str = "goto-lsp";

struct Goto {
    cached_path: Option<String>,
}

impl Goto {
    fn server_path(&mut self, id: &LanguageServerId, worktree: &zed::Worktree) -> Result<String> {
        if let Some(path) = worktree.which(SERVER) {
            return Ok(path);
        }
        if let Some(path) = &self.cached_path {
            if fs::metadata(path).is_ok_and(|m| m.is_file()) {
                return Ok(path.clone());
            }
        }

        zed::set_language_server_installation_status(
            id,
            &LanguageServerInstallationStatus::CheckingForUpdate,
        );
        let release = zed::latest_github_release(
            REPO,
            GithubReleaseOptions {
                require_assets: true,
                pre_release: false,
            },
        )?;

        let (os, arch) = zed::current_platform();
        let target = match (os, arch) {
            (Os::Mac, Architecture::Aarch64) => "aarch64-apple-darwin",
            (Os::Mac, Architecture::X8664) => "x86_64-apple-darwin",
            (Os::Linux, Architecture::Aarch64) => "aarch64-unknown-linux-musl",
            (Os::Linux, Architecture::X8664) => "x86_64-unknown-linux-musl",
            (Os::Windows, Architecture::X8664) => "x86_64-pc-windows-msvc",
            _ => return Err(format!("no {SERVER} release for {os:?} {arch:?}")),
        };
        let (ext, file_type, exe) = match os {
            Os::Windows => ("zip", DownloadedFileType::Zip, ".exe"),
            _ => ("tar.gz", DownloadedFileType::GzipTar, ""),
        };
        let asset_name = format!("{SERVER}-{target}.{ext}");
        let asset = release
            .assets
            .iter()
            .find(|a| a.name == asset_name)
            .ok_or_else(|| format!("release {} has no asset {asset_name}", release.version))?;

        let dir = format!("{SERVER}-{}", release.version);
        let path = format!("{dir}/{SERVER}{exe}");
        if !fs::metadata(&path).is_ok_and(|m| m.is_file()) {
            zed::set_language_server_installation_status(
                id,
                &LanguageServerInstallationStatus::Downloading,
            );
            zed::download_file(&asset.download_url, &dir, file_type)
                .map_err(|e| format!("failed to download {asset_name}: {e}"))?;
            zed::make_file_executable(&path)?;

            for entry in fs::read_dir(".").map_err(|e| e.to_string())?.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(&format!("{SERVER}-")) && name != dir {
                    fs::remove_dir_all(entry.path()).ok();
                }
            }
        }

        zed::set_language_server_installation_status(id, &LanguageServerInstallationStatus::None);
        self.cached_path = Some(path.clone());
        Ok(path)
    }
}

impl zed::Extension for Goto {
    fn new() -> Self {
        Goto { cached_path: None }
    }

    fn language_server_command(
        &mut self,
        id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        Ok(zed::Command {
            command: self.server_path(id, worktree)?,
            args: vec![],
            env: Default::default(),
        })
    }
}

zed::register_extension!(Goto);
