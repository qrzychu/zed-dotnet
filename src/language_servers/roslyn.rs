use zed_extension_api::{self as zed, settings::LspSettings, LanguageServerId, Result};

use crate::tool_installer::ToolInstaller;

const INSTALLER: ToolInstaller = ToolInstaller {
    tool_dir: "roslyn-tool",
    package_id: "roslyn-language-server",
    binary_name: "roslyn-language-server",
    prerelease: true,
};

pub struct Roslyn;

impl Roslyn {
    pub const LANGUAGE_SERVER_ID: &'static str = "roslyn";

    pub fn language_server_cmd(
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
        auto_update: bool,
    ) -> Result<zed::Command> {
        let binary_settings = LspSettings::for_worktree(Self::LANGUAGE_SERVER_ID, worktree)
            .ok()
            .and_then(|s| s.binary);
        let binary_args = binary_settings.as_ref().and_then(|b| b.arguments.clone());

        if let Some(path) = binary_settings.and_then(|b| b.path) {
            return Ok(zed::Command {
                command: path,
                args: binary_args.unwrap_or_default(),
                env: Default::default(),
            });
        }

        let binary_path = INSTALLER.resolve(language_server_id, worktree, auto_update)?;
        Ok(Self::build_command(&binary_path, binary_args))
    }

    fn build_command(path: &str, user_args: Option<Vec<String>>) -> zed::Command {
        let mut args = vec!["--stdio".to_string(), "--autoLoadProjects".to_string()];
        if let Some(extra) = user_args {
            args.extend(extra);
        }
        zed::Command {
            command: path.to_string(),
            args,
            env: Default::default(),
        }
    }

    pub fn configuration_options(
        worktree: &zed::Worktree,
    ) -> Result<Option<zed::serde_json::Value>> {
        let settings = LspSettings::for_worktree(Self::LANGUAGE_SERVER_ID, worktree)
            .ok()
            .and_then(|s| s.settings);
        Ok(settings.map(Self::transform_settings_for_roslyn))
    }

    fn transform_settings_for_roslyn(settings: zed::serde_json::Value) -> zed::serde_json::Value {
        let mut roslyn_config = zed::serde_json::json!({
            // These code lenses show up as "Unknown Command" in Zed and don't do anything when clicked. Disable them by default.
            "csharp|code_lens.dotnet_enable_references_code_lens": false,
            "csharp|code_lens.dotnet_enable_tests_code_lens": false,
            // Enable inlay hints in the language server by default.
            // This way, enabling inlay hints in Zed will cause inlay hints to show up in C# without extra configuration.
            "csharp|inlay_hints.dotnet_enable_inlay_hints_for_parameters": true,
            "csharp|inlay_hints.dotnet_enable_inlay_hints_for_literal_parameters": true,
            "csharp|inlay_hints.dotnet_enable_inlay_hints_for_indexer_parameters": true,
            "csharp|inlay_hints.dotnet_enable_inlay_hints_for_object_creation_parameters": true,
            "csharp|inlay_hints.dotnet_enable_inlay_hints_for_other_parameters": true,
            "csharp|inlay_hints.csharp_enable_inlay_hints_for_types": true,
            "csharp|inlay_hints.csharp_enable_inlay_hints_for_implicit_variable_types": true,
            "csharp|inlay_hints.csharp_enable_inlay_hints_for_lambda_parameter_types": true,
            "csharp|inlay_hints.csharp_enable_inlay_hints_for_implicit_object_creation": true,
            "csharp|inlay_hints.csharp_enable_inlay_hints_for_collection_expressions": true,
        });

        let config_map = roslyn_config.as_object_mut().unwrap();
        if let zed::serde_json::Value::Object(settings_map) = settings {
            for (key, value) in settings_map {
                if key.contains('|') {
                    // Already in the language|category format
                    if let zed::serde_json::Value::Object(nested) = value {
                        for (nested_key, nested_value) in nested {
                            config_map.insert(format!("{key}.{nested_key}"), nested_value);
                        }
                    }
                } else if key.contains('.') {
                    // Direct roslyn-format setting
                    config_map.insert(key, value);
                }
            }
        }

        roslyn_config
    }
}
