//! LM Studio model management through its documented CLI.

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::Mutex;
use tokio::time::{sleep, timeout, Instant};

const DEFAULT_SERVER_PORT: u16 = 1234;
const CLI_TIMEOUT: Duration = Duration::from_secs(30);
const LOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const SERVER_START_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LmStudioModel {
    pub model_key: String,
    pub display_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub architecture: Option<String>,
    pub loaded: bool,
    pub model_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LmStudioStatus {
    pub detected: bool,
    pub executable: Option<PathBuf>,
    pub version: Option<String>,
    pub server_running: bool,
    pub server_port: Option<u16>,
    pub models: Vec<LmStudioModel>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LmStudioLoadResult {
    pub model: LmStudioModel,
    pub estimate: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogEntry {
    model_key: String,
    display_name: String,
    path: String,
    size_bytes: u64,
    architecture: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoadedEntry {
    #[serde(default)]
    identifier: String,
    #[serde(default)]
    model_key: String,
    #[serde(default)]
    path: String,
}

#[derive(Debug, Deserialize)]
struct RawServerState {
    running: bool,
    port: Option<u16>,
}

#[derive(Debug)]
struct CommandResult {
    output: Output,
}

impl CommandResult {
    fn text(&self) -> String {
        let stdout = String::from_utf8_lossy(&self.output.stdout)
            .trim()
            .to_string();
        if !stdout.is_empty() {
            stdout
        } else {
            String::from_utf8_lossy(&self.output.stderr)
                .trim()
                .to_string()
        }
    }

    fn diagnostic(&self) -> String {
        failure_diagnostic(&self.output.stdout, &self.output.stderr)
    }

    fn require_success(self, operation: &str) -> Result<String, String> {
        if self.output.status.success() {
            Ok(self.text())
        } else {
            let text = self.diagnostic();
            let detail = if text.is_empty() {
                "LM Studio CLI returned no diagnostic".to_string()
            } else {
                text
            };
            Err(format!("{operation} failed: {detail}"))
        }
    }
}

fn failure_diagnostic(stdout: &[u8], stderr: &[u8]) -> String {
    let stdout = clean_diagnostic(stdout);
    let stderr = clean_diagnostic(stderr);
    let combined = [stdout, stderr]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let lines = combined.lines().collect::<Vec<_>>();
    let tail = lines
        .iter()
        .rev()
        .take(30)
        .rev()
        .copied()
        .collect::<Vec<_>>();
    let diagnostic = tail.join("\n");
    let chars = diagnostic.chars().count();
    if chars > 4000 {
        diagnostic.chars().skip(chars - 4000).collect()
    } else {
        diagnostic
    }
}

#[derive(Default)]
pub struct LmStudioManager {
    operation_lock: Mutex<()>,
}

impl LmStudioManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn status(&self) -> Result<LmStudioStatus, String> {
        let Some(executable) = super::super::integrations::lm_studio::find_lms_executable() else {
            return Ok(LmStudioStatus {
                detected: false,
                executable: None,
                version: None,
                server_running: false,
                server_port: None,
                models: Vec::new(),
            });
        };

        let version = run_lms(&executable, vec!["--version".into()], CLI_TIMEOUT)
            .await?
            .require_success("Reading LM Studio CLI version")?;
        let catalog_json = run_lms(
            &executable,
            vec!["ls".into(), "--llm".into(), "--json".into()],
            CLI_TIMEOUT,
        )
        .await?
        .require_success("Listing LM Studio models")?;
        let catalog = parse_catalog(&catalog_json)?;

        let loaded_json = run_lms(&executable, vec!["ps".into(), "--json".into()], CLI_TIMEOUT)
            .await?
            .require_success("Listing loaded LM Studio models")?;
        let loaded = parse_loaded(&loaded_json)?;

        let server_state = query_server_state(&executable).await?;
        let models = catalog
            .into_iter()
            .map(|model| {
                let loaded_model = loaded.iter().find(|entry| {
                    (!entry.model_key.is_empty() && entry.model_key == model.model_key)
                        || (!entry.path.is_empty() && entry.path == model.path)
                        || (!entry.identifier.is_empty() && entry.identifier == model.model_key)
                });
                let model_id = loaded_model.and_then(|entry| {
                    if !entry.identifier.is_empty() {
                        Some(entry.identifier.clone())
                    } else if !entry.model_key.is_empty() {
                        Some(entry.model_key.clone())
                    } else if !model.model_key.is_empty() {
                        Some(model.model_key.clone())
                    } else {
                        None
                    }
                });
                LmStudioModel {
                    model_key: model.model_key,
                    display_name: model.display_name,
                    path: model.path,
                    size_bytes: model.size_bytes,
                    architecture: model.architecture,
                    loaded: loaded_model.is_some(),
                    model_id,
                }
            })
            .collect();

        Ok(LmStudioStatus {
            detected: true,
            executable: Some(executable),
            version: Some(version),
            server_running: server_state.running,
            server_port: server_state.port,
            models,
        })
    }

    pub async fn load_model(&self, model_key: &str) -> Result<LmStudioLoadResult, String> {
        let _operation = self.operation_lock.lock().await;
        let initial_status = self.status().await?;
        let model = initial_status
            .models
            .iter()
            .find(|model| model.model_key == model_key)
            .cloned()
            .ok_or_else(|| format!("LM Studio model was not found: {model_key}"))?;

        let executable = initial_status
            .executable
            .ok_or_else(|| "LM Studio CLI is unavailable".to_string())?;

        let estimate = if model.loaded {
            "Already loaded; no new estimate was run.".to_string()
        } else {
            run_lms(
                &executable,
                vec!["load".into(), "--estimate-only".into(), model_key.into()],
                LOAD_TIMEOUT,
            )
            .await?
            .require_success("Estimating LM Studio model resources")?
        };

        Self::ensure_server_running(&executable, initial_status.server_running).await?;

        if model.loaded {
            return Ok(LmStudioLoadResult { model, estimate });
        }

        run_lms(
            &executable,
            vec![
                "load".into(),
                model_key.into(),
                "--identifier".into(),
                model_key.into(),
                "--yes".into(),
            ],
            LOAD_TIMEOUT,
        )
        .await?
        .require_success("Loading the LM Studio model")?;

        let final_status = self.status().await?;
        if !final_status.server_running {
            return Err(
                "The LM Studio model loaded, but its local API server is not running".into(),
            );
        }
        let mut model = final_status
            .models
            .into_iter()
            .find(|entry| entry.model_key == model_key && entry.loaded)
            .ok_or_else(|| {
                format!(
                    "LM Studio CLI returned success, but model {model_key} is not listed as loaded"
                )
            })?;
        if model.model_id.is_none() {
            model.model_id = Some(model_key.to_string());
        }
        Ok(LmStudioLoadResult { model, estimate })
    }

    async fn ensure_server_running(executable: &Path, already_running: bool) -> Result<(), String> {
        if already_running {
            return Ok(());
        }

        run_lms(
            executable,
            vec![
                "server".into(),
                "start".into(),
                "--port".into(),
                DEFAULT_SERVER_PORT.to_string().into(),
                "--bind".into(),
                "127.0.0.1".into(),
            ],
            SERVER_START_TIMEOUT,
        )
        .await?
        .require_success("Starting the LM Studio local server")?;

        let deadline = Instant::now() + SERVER_START_TIMEOUT;
        loop {
            if query_server_state(executable).await?.running {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err("Timed out waiting for the LM Studio local server".into());
            }
            sleep(Duration::from_millis(250)).await;
        }
    }

    pub async fn unload_model(&self, model_key: &str) -> Result<(), String> {
        let _operation = self.operation_lock.lock().await;
        let status = self.status().await?;
        let loaded_model = status
            .models
            .into_iter()
            .find(|model| model.loaded && model.model_key == model_key)
            .ok_or_else(|| format!("LM Studio model is not loaded: {model_key}"))?;
        let executable = status
            .executable
            .ok_or_else(|| "LM Studio CLI is unavailable".to_string())?;

        run_lms(
            &executable,
            vec!["unload".into(), model_key.into()],
            LOAD_TIMEOUT,
        )
        .await?
        .require_success("Unloading the LM Studio model")?;

        let final_status = self.status().await?;
        if final_status
            .models
            .iter()
            .any(|model| model.loaded && model.model_key == loaded_model.model_key)
        {
            return Err(format!(
                "LM Studio CLI returned success, but model {model_key} is still listed as loaded"
            ));
        }
        Ok(())
    }
}

async fn run_lms(
    executable: &Path,
    args: Vec<OsString>,
    duration: Duration,
) -> Result<CommandResult, String> {
    let mut command = Command::new(executable);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    let allowed_environment = [
        "SystemRoot",
        "PATH",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "HOME",
        "USER",
        "LOGNAME",
        "LANG",
        "LC_ALL",
        "TMPDIR",
        "XDG_RUNTIME_DIR",
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "DISPLAY",
        "WAYLAND_DISPLAY",
    ];
    let environment = std::env::vars()
        .filter(|(key, _)| {
            allowed_environment
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(key))
        })
        .collect::<Vec<_>>();
    command.env_clear().envs(environment);

    let output = timeout(duration, command.output())
        .await
        .map_err(|_| {
            format!(
                "LM Studio CLI timed out after {} seconds",
                duration.as_secs()
            )
        })?
        .map_err(|error| format!("Failed to start LM Studio CLI: {error}"))?;
    Ok(CommandResult { output })
}

fn clean_diagnostic(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut cleaned = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for character in chars.by_ref() {
                if ('@'..='~').contains(&character) {
                    break;
                }
            }
        } else if character == '\r' {
            cleaned.push('\n');
        } else {
            cleaned.push(character);
        }
    }
    cleaned.trim().to_string()
}

async fn query_server_state(executable: &Path) -> Result<RawServerState, String> {
    let result = run_lms(
        executable,
        vec!["server".into(), "status".into()],
        CLI_TIMEOUT,
    )
    .await?;
    let text = result.text();
    parse_server_state(&text).map_err(|error| {
        if result.output.status.success() {
            error
        } else {
            let diagnostic = result.diagnostic();
            if diagnostic.is_empty() {
                format!("Checking LM Studio server status failed: {text}")
            } else {
                format!("Checking LM Studio server status failed: {diagnostic}")
            }
        }
    })
}

fn parse_catalog(json: &str) -> Result<Vec<CatalogEntry>, String> {
    serde_json::from_str(json)
        .map_err(|error| format!("LM Studio returned an invalid model catalog: {error}"))
}

fn parse_loaded(json: &str) -> Result<Vec<LoadedEntry>, String> {
    serde_json::from_str(json)
        .map_err(|error| format!("LM Studio returned an invalid loaded-model list: {error}"))
}

fn parse_server_state(text: &str) -> Result<RawServerState, String> {
    let normalized = text.to_ascii_lowercase();
    if normalized.contains("not running")
        || normalized.contains("not currently running")
        || normalized.contains("stopped")
    {
        return Ok(RawServerState {
            running: false,
            port: None,
        });
    }
    if normalized.contains("running") {
        let port = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .windows(2)
            .find_map(|words| {
                (words[0].eq_ignore_ascii_case("port"))
                    .then(|| words[1].trim_matches(|character: char| !character.is_ascii_digit()))
                    .and_then(|value| value.parse::<u16>().ok())
            });
        return Ok(RawServerState {
            running: true,
            port,
        });
    }
    Err(format!(
        "LM Studio returned an unrecognized server status: {text}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_load_reports_stderr_after_progress_and_strips_terminal_controls() {
        let error = failure_diagnostic(
            b"Loading model 68%\rLoading model 68%\x1b[?25l",
            b"Not enough GPU memory to load model\x1b[?25h",
        );

        assert!(error.contains("Loading model 68%"));
        assert!(error.contains("Not enough GPU memory to load model"));
        assert!(!error.contains('\u{1b}'));
    }

    #[test]
    fn failed_command_diagnostic_is_limited_to_recent_output() {
        let stdout = (0..40)
            .map(|line| format!("progress {line}\n"))
            .collect::<String>();
        let error = failure_diagnostic(stdout.as_bytes(), b"final error");

        assert!(error.contains("final error"));
        assert!(!error.contains("progress 0"));
        assert!(error.contains("progress 39"));
    }

    #[test]
    fn parses_lm_studio_catalog_and_loaded_models() {
        let catalog = parse_catalog(
            r#"[{"type":"llm","modelKey":"qwen-coder","displayName":"Qwen Coder","path":"local/Qwen.gguf","sizeBytes":1234,"architecture":"qwen3"}]"#,
        )
        .unwrap();
        let loaded = parse_loaded(
            r#"[{"identifier":"qwen-coder","path":"local/Qwen.gguf","displayName":"Qwen Coder"}]"#,
        )
        .unwrap();

        assert_eq!(catalog[0].model_key, "qwen-coder");
        assert_eq!(catalog[0].size_bytes, 1234);
        assert_eq!(loaded[0].identifier, "qwen-coder");
        assert_eq!(loaded[0].path, "local/Qwen.gguf");
    }

    #[test]
    fn parses_lm_studio_server_status_without_guessing_the_port() {
        assert_eq!(
            parse_server_state("The server is running on port 1234.")
                .unwrap()
                .port,
            Some(1234)
        );
        assert!(
            !parse_server_state("The server is not running.")
                .unwrap()
                .running
        );
        assert!(parse_server_state("server status unknown").is_err());
    }

    #[tokio::test]
    #[ignore = "requires an installed LM Studio CLI; read-only status check"]
    async fn reads_live_cli_status_without_loading_models() {
        let status = LmStudioManager::new().status().await.unwrap();
        assert!(status.detected);
        assert!(status.version.is_some());
    }
}
