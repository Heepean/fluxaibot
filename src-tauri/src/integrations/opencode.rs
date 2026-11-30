//! OpenCode integration adapter.

use crate::domain::{CompatibilityTier, FeatureState, IntegrationInfo, IntegrationStatus};
use crate::integrations::IntegrationAdapter;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct OpenCodeAdapter;

impl OpenCodeAdapter {
    pub fn new() -> Self {
        OpenCodeAdapter
    }

    fn detect_opencode(&self) -> Option<PathBuf> {
        crate::platform::Platform::find_executable("opencode")
            .or_else(|| crate::platform::Platform::find_executable("opencode.exe"))
            .or_else(|| {
                std::env::var_os("APPDATA")
                    .map(PathBuf::from)
                    .and_then(|app_data| find_desktop_cli(&app_data))
            })
            .or_else(|| {
                std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .and_then(|local_app_data| find_desktop_app(&local_app_data))
            })
    }
}

fn find_desktop_app(local_app_data: &Path) -> Option<PathBuf> {
    let executable = local_app_data
        .join("Programs")
        .join("ai.opencode.desktop")
        .join("OpenCode.exe");
    executable.is_file().then_some(executable)
}

fn find_desktop_cli(app_data: &Path) -> Option<PathBuf> {
    let cli_root = app_data.join("ai.opencode.desktop").join("cli");
    fs::read_dir(cli_root)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let executable = entry.path().join("opencode-cli.exe");
            let modified = fs::metadata(&executable).ok()?.modified().ok()?;
            Some((modified, executable))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, executable)| executable)
}

impl IntegrationAdapter for OpenCodeAdapter {
    fn app_name(&self) -> &str {
        "OpenCode"
    }

    fn detect(&self) -> Result<Option<IntegrationInfo>, String> {
        let exe = self.detect_opencode();
        let features = vec![
            FeatureState {
                name: "chat".to_string(),
                supported: false,
                note: Some(
                    "Custom provider configuration is not implemented or verified".to_string(),
                ),
            },
            FeatureState {
                name: "tools".to_string(),
                supported: false,
                note: Some("Tool calling has not been tested end to end".to_string()),
            },
            FeatureState {
                name: "streaming".to_string(),
                supported: false,
                note: Some("API integration has not been tested end to end".to_string()),
            },
        ];

        if let Some(exe) = &exe {
            Ok(Some(IntegrationInfo {
                app: self.app_name().to_string(),
                detected_version: None,
                executable: Some(exe.clone()),
                status: IntegrationStatus::Detected,
                protocol: None,
                last_verified: None,
                notes: Some(
                    "OpenCode configuration is manual. FluxAiBot can generate a provider snippet for currently loaded LM Studio models, but does not edit OpenCode files or verify a request."
                        .to_string(),
                ),
                tier: CompatibilityTier::D,
                features,
            }))
        } else {
            Ok(Some(IntegrationInfo {
                app: self.app_name().to_string(),
                detected_version: None,
                executable: None,
                status: IntegrationStatus::NotDetected,
                protocol: None,
                last_verified: None,
                notes: Some("OpenCode not found".to_string()),
                tier: CompatibilityTier::D,
                features: vec![],
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_desktop_cli_in_versioned_appdata_directory() {
        let app_data = tempfile::tempdir().unwrap();
        let executable = app_data
            .path()
            .join("ai.opencode.desktop")
            .join("cli")
            .join("2.2.5-x64")
            .join("opencode-cli.exe");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, b"").unwrap();

        assert_eq!(find_desktop_cli(app_data.path()), Some(executable));
    }

    #[test]
    fn finds_desktop_app_in_local_appdata_directory() {
        let local_app_data = tempfile::tempdir().unwrap();
        let executable = local_app_data
            .path()
            .join("Programs")
            .join("ai.opencode.desktop")
            .join("OpenCode.exe");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, b"").unwrap();

        assert_eq!(find_desktop_app(local_app_data.path()), Some(executable));
    }
}
