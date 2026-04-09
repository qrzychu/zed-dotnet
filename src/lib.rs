mod fsac;
mod language_servers;

use fsac::{acquire_fsac, FsacAcquisition};
use language_servers::{Omnisharp, Roslyn};
use std::path::PathBuf;
use zed_extension_api::{
    self as zed,
    serde_json::{self, Map, Value},
    settings::LspSettings,
    LanguageServerInstallationStatus, Result,
};

const FSAUTOCOMPLETE_SERVER_ID: &str = "fsautocomplete";

struct DotnetExtension {
    omnisharp: Option<Omnisharp>,
    roslyn: Option<Roslyn>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "PascalCase")]
struct FsAutocompleteInitOptions {
    automatic_workspace_init: bool,
}

fn get_custom_args(settings_object: Option<&Map<String, Value>>) -> Vec<String> {
    if let Some(args) = settings_object
        .and_then(|s| s.get("fsac_custom_args"))
        .and_then(|v| v.as_array())
    {
        args.iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    } else {
        Vec::new()
    }
}

impl zed::Extension for DotnetExtension {
    fn new() -> Self {
        Self {
            omnisharp: None,
            roslyn: None,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &zed::LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        match language_server_id.as_ref() {
            Omnisharp::LANGUAGE_SERVER_ID => {
                let omnisharp = self.omnisharp.get_or_insert_with(Omnisharp::new);
                let omnisharp_binary =
                    omnisharp.language_server_binary(language_server_id, worktree)?;
                Ok(zed::Command {
                    command: omnisharp_binary.path,
                    args: omnisharp_binary.args.unwrap_or_else(|| vec!["-lsp".into()]),
                    env: Default::default(),
                })
            }
            Roslyn::LANGUAGE_SERVER_ID => {
                let roslyn = self.roslyn.get_or_insert_with(Roslyn::new);
                roslyn.language_server_cmd(language_server_id, worktree)
            }
            FSAUTOCOMPLETE_SERVER_ID => {
                let dotnet_path = match worktree.which("dotnet") {
                    Some(p) => p,
                    None => {
                        let error_msg = "dotnet executable not found in PATH".to_string();
                        zed::set_language_server_installation_status(
                            language_server_id,
                            &LanguageServerInstallationStatus::Failed(error_msg.clone()),
                        );
                        return Err(error_msg);
                    }
                };

                let settings =
                    LspSettings::for_worktree(language_server_id.as_ref(), worktree)?.settings;
                let settings_object = settings.as_ref().and_then(|v| v.as_object());

                let custom_args = get_custom_args(settings_object);
                let acquisition = match settings_object
                    .and_then(|s| s.get("fsac_custom_path"))
                    .and_then(|v| v.as_str())
                {
                    Some(custom_path) => FsacAcquisition {
                        fsac_path: PathBuf::from(custom_path),
                        env: Default::default(),
                    },
                    None => match acquire_fsac(language_server_id, worktree, &custom_args) {
                        Ok(a) => a,
                        Err(e) => {
                            zed::set_language_server_installation_status(
                                language_server_id,
                                &LanguageServerInstallationStatus::Failed(e.clone()),
                            );
                            return Err(e);
                        }
                    },
                };

                let mut final_args = vec![acquisition.fsac_path.to_string_lossy().to_string()];
                final_args.extend_from_slice(&custom_args);
                final_args.push("--adaptive-lsp-server-enabled".to_string());

                Ok(zed::Command {
                    command: dotnet_path,
                    args: final_args,
                    env: acquisition.env,
                })
            }
            language_server_id => Err(format!("unknown language server: {language_server_id}")),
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
        if language_server_id.as_ref() == FSAUTOCOMPLETE_SERVER_ID {
            let initialization_options = FsAutocompleteInitOptions {
                automatic_workspace_init: true,
            };
            return Ok(Some(serde_json::json!(initialization_options)));
        }
        Ok(None)
    }
}

zed::register_extension!(DotnetExtension);
