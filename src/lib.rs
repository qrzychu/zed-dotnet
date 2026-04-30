mod language_servers;
mod tool_installer;

use language_servers::{Omnisharp, Roslyn};
use tool_installer::ToolInstaller;
use zed_extension_api::{self as zed, settings::LspSettings, Result};

const FSAC_SERVER_ID: &str = "fsautocomplete";

const FSAC_INSTALLER: ToolInstaller = ToolInstaller {
    tool_dir: "fsac-tool",
    package_id: "fsautocomplete",
    binary_name: "fsautocomplete",
    prerelease: false,
};

#[derive(serde::Serialize)]
#[serde(rename_all = "PascalCase")]
struct FsAutocompleteInitOptions {
    automatic_workspace_init: bool,
}

struct DotnetExtension {
    omnisharp: Option<Omnisharp>,
}

fn auto_update_enabled(language_server_id: &zed::LanguageServerId, worktree: &zed::Worktree) -> bool {
    LspSettings::for_worktree(language_server_id.as_ref(), worktree)
        .ok()
        .and_then(|s| s.settings)
        .as_ref()
        .and_then(|v| v.as_object())
        .and_then(|o| o.get("auto_update_lsp"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

impl zed::Extension for DotnetExtension {
    fn new() -> Self {
        Self { omnisharp: None }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        match language_server_id.as_ref() {
            Omnisharp::LANGUAGE_SERVER_ID => {
                let omnisharp = self.omnisharp.get_or_insert_with(Omnisharp::new);
                let binary = omnisharp.language_server_binary(language_server_id, worktree)?;
                Ok(zed::Command {
                    command: binary.path,
                    args: binary.args.unwrap_or_else(|| vec!["-lsp".into()]),
                    env: Default::default(),
                })
            }
            Roslyn::LANGUAGE_SERVER_ID => {
                let auto_update = auto_update_enabled(language_server_id, worktree);
                Roslyn::language_server_cmd(language_server_id, worktree, auto_update)
            }
            FSAC_SERVER_ID => {
                let settings = LspSettings::for_worktree(FSAC_SERVER_ID, worktree)?.settings;
                let settings_obj = settings.as_ref().and_then(|v| v.as_object());

                let custom_args: Vec<String> = settings_obj
                    .and_then(|s| s.get("fsac_custom_arguments"))
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                    .unwrap_or_default();

                let binary = if let Some(path) = settings_obj
                    .and_then(|s| s.get("fsac_custom_path"))
                    .and_then(|v| v.as_str())
                {
                    path.to_string()
                } else {
                    let auto_update = auto_update_enabled(language_server_id, worktree);
                    FSAC_INSTALLER.resolve(language_server_id, worktree, auto_update)?
                };

                let mut args = custom_args;
                args.push("--adaptive-lsp-server-enabled".into());

                Ok(zed::Command {
                    command: binary,
                    args,
                    env: Default::default(),
                })
            }
            id => Err(format!("unknown language server: {id}")),
        }
    }

    fn language_server_workspace_configuration(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<zed::serde_json::Value>> {
        if language_server_id.as_ref() == Roslyn::LANGUAGE_SERVER_ID {
            return Roslyn::configuration_options(worktree);
        }
        Ok(None)
    }

    fn language_server_initialization_options(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        _worktree: &zed::Worktree,
    ) -> Result<Option<zed::serde_json::Value>> {
        if language_server_id.as_ref() == FSAC_SERVER_ID {
            return Ok(Some(zed::serde_json::json!(FsAutocompleteInitOptions {
                automatic_workspace_init: true,
            })));
        }
        Ok(None)
    }
}

zed::register_extension!(DotnetExtension);
