use std::fs;
use zed_extension_api::{self as zed, serde_json, LanguageServerInstallationStatus, Os, Result};

fn version_key(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit())
        .filter_map(|s| s.parse().ok())
        .collect()
}

pub struct ToolInstaller {
    pub tool_dir: &'static str,
    pub package_id: &'static str,
    pub binary_name: &'static str,
    pub prerelease: bool,
}

impl ToolInstaller {
    /// Returns the absolute path for `tool_dir`.
    ///
    /// `run_command()` spawns processes that inherit Zed's CWD (not the
    /// extension work dir), while WASI filesystem ops resolve relative to
    /// the extension work dir.  Using an absolute path ensures both see the
    /// same directory.
    fn abs_tool_dir(&self) -> String {
        std::env::current_dir()
            .map(|cwd| cwd.join(self.tool_dir).to_string_lossy().into_owned())
            .unwrap_or_else(|_| self.tool_dir.to_string())
    }

    pub fn resolve(
        &self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
        auto_update: bool,
    ) -> Result<String> {
        println!(
            "[dotnet] resolving {} (tool_dir={}, prerelease={}, auto_update={})",
            self.package_id, self.tool_dir, self.prerelease, auto_update
        );

        // 1. Use whatever is already on PATH
        match worktree.which(self.binary_name) {
            Some(path) => {
                println!("[dotnet] {} found in PATH: {}", self.binary_name, path);
                zed::set_language_server_installation_status(
                    language_server_id,
                    &LanguageServerInstallationStatus::None,
                );
                return Ok(path);
            }
            None => println!(
                "[dotnet] {} not found in PATH, checking local install",
                self.binary_name
            ),
        }

        match worktree.which("dotnet") {
            Some(p) => println!("[dotnet] dotnet found at: {}", p),
            None => {
                println!("[dotnet] dotnet not found in PATH");
                return Err("dotnet not found in PATH".to_string());
            }
        }

        println!("[dotnet] ensuring tool dir exists: {}", self.tool_dir);
        fs::create_dir_all(self.tool_dir)
            .map_err(|e| format!("failed to create {}: {e}", self.tool_dir))?;

        println!("[dotnet] checking installed version in {}", self.tool_dir);
        let installed = self.installed_version()?;
        println!("[dotnet] installed version: {:?}", installed);

        match installed {
            None => {
                println!("[dotnet] not installed, running dotnet tool install");
                zed::set_language_server_installation_status(
                    language_server_id,
                    &LanguageServerInstallationStatus::Downloading,
                );
                self.install().map_err(|e| {
                    zed::set_language_server_installation_status(
                        language_server_id,
                        &LanguageServerInstallationStatus::Failed(e.clone()),
                    );
                    e
                })?;
                println!("[dotnet] install completed, verifying binary");
                self.verify_binary(language_server_id)?;
                println!("[dotnet] binary verified ok");
                zed::set_language_server_installation_status(
                    language_server_id,
                    &LanguageServerInstallationStatus::None,
                );
            }
            Some(ref installed_ver) => {
                if auto_update {
                    println!(
                        "[dotnet] {} {} installed, running dotnet tool update",
                        self.package_id, installed_ver
                    );
                    zed::set_language_server_installation_status(
                        language_server_id,
                        &LanguageServerInstallationStatus::CheckingForUpdate,
                    );
                    self.update().map_err(|e| {
                        zed::set_language_server_installation_status(
                            language_server_id,
                            &LanguageServerInstallationStatus::Failed(e.clone()),
                        );
                        e
                    })?;
                    println!("[dotnet] update completed");
                    zed::set_language_server_installation_status(
                        language_server_id,
                        &LanguageServerInstallationStatus::None,
                    );
                } else {
                    println!(
                        "[dotnet] {} {} installed, checking for newer version",
                        self.package_id, installed_ver
                    );
                    zed::set_language_server_installation_status(
                        language_server_id,
                        &LanguageServerInstallationStatus::CheckingForUpdate,
                    );
                    match self.latest_version() {
                        Ok(latest) if latest != *installed_ver => {
                            println!("[dotnet] update available: {} -> {}", installed_ver, latest);
                            zed::set_language_server_installation_status(
                                language_server_id,
                                &LanguageServerInstallationStatus::Failed(format!(
                                    "{} {} installed, update available ({}) \
                                     — set auto_update_lsp: true to update automatically",
                                    self.package_id, installed_ver, latest
                                )),
                            );
                        }
                        Ok(latest) => {
                            println!("[dotnet] {} is up to date ({})", self.package_id, latest);
                            zed::set_language_server_installation_status(
                                language_server_id,
                                &LanguageServerInstallationStatus::None,
                            );
                        }
                        Err(e) => {
                            println!("[dotnet] version check skipped: {}", e);
                            zed::set_language_server_installation_status(
                                language_server_id,
                                &LanguageServerInstallationStatus::None,
                            );
                        }
                    }
                }
            }
        }

        let path = self.binary_path();
        println!("[dotnet] resolved binary path: {}", path);
        Ok(path)
    }

    fn install(&self) -> Result<()> {
        let mut args = vec![
            "tool".into(),
            "install".into(),
            "--tool-path".into(),
            self.abs_tool_dir(),
            self.package_id.into(),
        ];
        if self.prerelease {
            args.push("--prerelease".into());
        }
        println!("[dotnet] running: dotnet {}", args.join(" "));

        let output = zed::Command {
            command: "dotnet".to_string(),
            args,
            env: Default::default(),
        }
        .output()
        .map_err(|e| format!("failed to run dotnet tool install: {e}"))?;

        println!("[dotnet] tool install exit status: {:?}", output.status);
        println!(
            "[dotnet] tool install stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        println!(
            "[dotnet] tool install stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        if output.status != Some(0) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "dotnet tool install {} failed: {stderr}",
                self.package_id
            ));
        }
        Ok(())
    }

    fn update(&self) -> Result<()> {
        let mut args = vec![
            "tool".into(),
            "update".into(),
            "--tool-path".into(),
            self.abs_tool_dir(),
            self.package_id.into(),
        ];
        if self.prerelease {
            args.push("--prerelease".into());
        }
        println!("[dotnet] running: dotnet {}", args.join(" "));

        let output = zed::Command {
            command: "dotnet".to_string(),
            args,
            env: Default::default(),
        }
        .output()
        .map_err(|e| format!("failed to run dotnet tool update: {e}"))?;

        println!("[dotnet] tool update exit status: {:?}", output.status);
        println!(
            "[dotnet] tool update stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        println!(
            "[dotnet] tool update stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        if output.status != Some(0) {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "dotnet tool update {} failed: {stderr}",
                self.package_id
            ));
        }
        Ok(())
    }

    fn installed_version(&self) -> Result<Option<String>> {
        if !std::path::Path::new(self.tool_dir).exists() {
            println!("[dotnet] tool dir does not exist: {}", self.tool_dir);
            return Ok(None);
        }

        let abs_dir = self.abs_tool_dir();
        println!(
            "[dotnet] running: dotnet tool list --tool-path {}",
            abs_dir
        );
        let output = zed::Command {
            command: "dotnet".to_string(),
            args: vec![
                "tool".into(),
                "list".into(),
                "--tool-path".into(),
                abs_dir,
            ],
            env: Default::default(),
        }
        .output()
        .map_err(|e| format!("failed to run dotnet tool list: {e}"))?;

        println!("[dotnet] tool list exit status: {:?}", output.status);
        println!(
            "[dotnet] tool list stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        println!(
            "[dotnet] tool list stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        if output.status != Some(0) {
            return Ok(None);
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines().skip(2) {
            let mut cols = line.split_whitespace();
            if let (Some(id), Some(version)) = (cols.next(), cols.next()) {
                if id.eq_ignore_ascii_case(self.package_id) {
                    println!("[dotnet] found installed: {} {}", id, version);
                    if !self.binary_exists() {
                        println!(
                            "[dotnet] {} listed by dotnet tool list but binary missing — treating as uninstalled",
                            self.package_id
                        );
                        return Ok(None);
                    }
                    return Ok(Some(version.to_string()));
                }
            }
        }

        println!("[dotnet] {} not found in tool list output", self.package_id);
        Ok(None)
    }

    fn binary_exists(&self) -> bool {
        let path = self.binary_path();
        let exists = std::path::Path::new(&path).exists();
        println!("[dotnet] binary exists check '{}': {}", path, exists);
        exists
    }

    fn latest_version(&self) -> Result<String> {
        let mut args = vec![
            "package".into(),
            "search".into(),
            self.package_id.into(),
            "--exact-match".into(),
            "--format".into(),
            "json".into(),
        ];
        if self.prerelease {
            args.push("--prerelease".into());
        }
        println!("[dotnet] running: dotnet {}", args.join(" "));

        let output = zed::Command {
            command: "dotnet".to_string(),
            args,
            env: Default::default(),
        }
        .output()
        .map_err(|e| format!("dotnet package search unavailable: {e}"))?;

        println!("[dotnet] package search exit status: {:?}", output.status);
        println!(
            "[dotnet] package search stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        println!(
            "[dotnet] package search stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        if output.status != Some(0) {
            return Err("dotnet package search failed (requires .NET 8+ SDK)".into());
        }

        let json: serde_json::Value = serde_json::from_slice(&output.stdout)
            .map_err(|e| format!("failed to parse dotnet package search output: {e}"))?;

        let mut versions: Vec<String> = json["searchResult"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|source| source["packages"].as_array())
            .flatten()
            .filter_map(|pkg| {
                pkg["version"]
                    .as_str()
                    .or_else(|| pkg["latestVersion"].as_str())
            })
            .map(String::from)
            .collect();

        versions.sort_by(|a, b| version_key(a).cmp(&version_key(b)));
        versions.dedup();
        println!("[dotnet] versions found across all sources: {:?}", versions);

        versions
            .into_iter()
            .last()
            .ok_or_else(|| format!("no version found for {}", self.package_id))
    }

    fn verify_binary(&self, language_server_id: &zed::LanguageServerId) -> Result<()> {
        let path = self.binary_path();
        println!("[dotnet] verifying binary exists: {}", path);

        if std::path::Path::new(&path).exists() {
            return Ok(());
        }

        let actual = fs::read_dir(self.tool_dir)
            .ok()
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_else(|| "<unreadable>".into());

        println!(
            "[dotnet] binary not found; actual contents of {}: [{}]",
            self.tool_dir, actual
        );

        let msg = format!(
            "dotnet tool install succeeded but binary '{}' not found in '{}'; \
             actual contents: [{}]",
            path, self.tool_dir, actual
        );
        zed::set_language_server_installation_status(
            language_server_id,
            &LanguageServerInstallationStatus::Failed(msg.clone()),
        );
        Err(msg)
    }

    fn binary_path(&self) -> String {
        let (os, _) = zed::current_platform();
        match os {
            Os::Windows => format!("{}/{}.cmd", self.tool_dir, self.binary_name),
            _ => format!("{}/{}", self.tool_dir, self.binary_name),
        }
    }
}
