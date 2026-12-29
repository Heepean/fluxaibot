//! Helpers for starting `.strata` model packs through the installed Strata
//! Terminal. FluxAiBot's built-in llama.cpp runtime cannot read `.strata`.
//! Strata serves the model on FluxAiBot's loopback runtime port with the app's
//! API token, so the existing gateway and chat UI keep working unchanged.

use super::KvCacheMode;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const LAUNCH_TIMEOUT: Duration = Duration::from_secs(1800);
const STOP_TIMEOUT: Duration = Duration::from_secs(180);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(180);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn is_strata_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("strata"))
}

/// `MTP.strata`, `Vision.strata` and similar companion files are not models.
pub fn is_strata_sidecar(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.contains("mtp") || lower.contains("vision") || lower.contains("loop")
}

pub fn preset_name(model_id: &str) -> String {
    format!("FluxAiBot {model_id}")
}

fn kv_argument(kv: KvCacheMode) -> &'static str {
    match kv {
        KvCacheMode::Auto | KvCacheMode::Q8_0 => "int8",
        KvCacheMode::Q4_0 => "q4_0",
        KvCacheMode::F16 => "fp16",
    }
}

pub fn build_launch_args(
    model_path: &Path,
    port: u16,
    context_tokens: u32,
    kv: KvCacheMode,
    token: &str,
    preset: &str,
) -> Vec<String> {
    // `--model-path` alone makes Strata detect the pack and list it as a
    // custom build. Passing `--family`/`--model` makes it look for Strata's
    // own canonical filename instead of the user's file.
    let mut args: Vec<String> = vec!["launch".to_string()];
    args.extend([
        "--model-path".to_string(),
        model_path.to_string_lossy().into_owned(),
        "--context".to_string(),
        context_tokens.to_string(),
        "--kv".to_string(),
        kv_argument(kv).to_string(),
        "--drafting".to_string(),
        "mtp".to_string(),
        "--vision".to_string(),
        "off".to_string(),
        "--port".to_string(),
        port.to_string(),
        "--access".to_string(),
        "local".to_string(),
        "--api-key".to_string(),
        token.to_string(),
        "--save-preset".to_string(),
        preset.to_string(),
        "--restart".to_string(),
        "--yes".to_string(),
        "--no-tui".to_string(),
    ]);
    args
}

struct StrataCli {
    python: PathBuf,
    script: PathBuf,
    terminal: PathBuf,
}

fn locate_strata() -> Result<StrataCli, String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|home| PathBuf::from(home).join("AppData").join("Local"))
        })
        .ok_or_else(|| "Cannot locate LOCALAPPDATA to find Strata Terminal".to_string())?;
    let terminal = local.join("Strata").join("terminal").join("current");
    let python = terminal.join("python").join("python.exe");
    let script = terminal.join("strata.py");
    if python.is_file() && script.is_file() {
        Ok(StrataCli {
            python,
            script,
            terminal,
        })
    } else {
        Err(
            "Strata Terminal не установлен: FluxAiBot запускает .strata-модели через него. \
             Установите Strata Terminal с github.com/Niko1221/Strata (install.ps1)."
                .to_string(),
        )
    }
}

fn base_command(cli: &StrataCli) -> Command {
    let mut command = Command::new(&cli.python);
    command
        .arg(&cli.script)
        .current_dir(&cli.terminal)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONNOUSERSITE", "1")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

fn output_tail(output: &std::process::Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut combined = format!("{}\n{}", stdout.trim(), stderr.trim());
    combined = combined.trim().to_string();
    let chars: Vec<char> = combined.chars().collect();
    if chars.len() > 3000 {
        chars[chars.len() - 3000..].iter().collect()
    } else {
        combined
    }
}

async fn wait_until_healthy(port: u16, token: &str, limit: Duration) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| format!("Strata health client: {error}"))?;
    let url = format!("http://127.0.0.1:{port}/health");
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        let failure = match client.get(&url).bearer_auth(token).send().await {
            Ok(response) if response.status().is_success() => return Ok(()),
            Ok(response) => Some(format!("HTTP {}", response.status())),
            Err(error) => Some(error.to_string()),
        };
        if tokio::time::Instant::now() >= deadline {
            let detail = failure.as_deref().unwrap_or("нет ответа");
            return Err(format!(
                "Сервер Strata не стал готов за {} с: {detail}",
                limit.as_secs()
            ));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

pub async fn launch(
    model_path: &Path,
    port: u16,
    context_tokens: u32,
    kv: KvCacheMode,
    token: &str,
    preset: &str,
) -> Result<(), String> {
    let cli = locate_strata()?;
    let args = build_launch_args(model_path, port, context_tokens, kv, token, preset);
    let mut command = base_command(&cli);
    command.args(&args);
    let output = tokio::time::timeout(LAUNCH_TIMEOUT, command.output())
        .await
        .map_err(|_| {
            format!(
                "Strata launch не завершился за {} с",
                LAUNCH_TIMEOUT.as_secs()
            )
        })?
        .map_err(|error| format!("Не удалось запустить Strata Terminal: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Strata launch завершился с ошибкой ({}):\n{}",
            output.status,
            output_tail(&output)
        ));
    }
    wait_until_healthy(port, token, HEALTH_TIMEOUT).await
}

pub async fn stop(preset: &str) -> Result<(), String> {
    let cli = locate_strata()?;
    let mut command = base_command(&cli);
    command.args(["launch", "--stop", "--preset", preset]);
    let output = tokio::time::timeout(STOP_TIMEOUT, command.output())
        .await
        .map_err(|_| format!("Strata stop не завершился за {} с", STOP_TIMEOUT.as_secs()))?
        .map_err(|error| format!("Не удалось остановить Strata Terminal: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Strata stop завершился с ошибкой ({}):\n{}",
            output.status,
            output_tail(&output)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_strata_files_and_skips_sidecars() {
        assert!(is_strata_path(Path::new("model.strata")));
        assert!(is_strata_path(Path::new("model.STRATA")));
        assert!(!is_strata_path(Path::new("model.gguf")));
        assert!(is_strata_sidecar(Path::new("Qwen4-35B-A3B-MTP.strata")));
        assert!(is_strata_sidecar(Path::new("Qwen4-35B-A3B-Vision.strata")));
        assert!(!is_strata_sidecar(Path::new(
            "Swift-Qwen4-35B-A3B-Compact-v3-Multilingual-Fix.strata"
        )));
    }

    #[test]
    fn builds_qwen4_launch_arguments_for_the_app_port() {
        let args = build_launch_args(
            Path::new("C:\\models\\Swift-Qwen4-35B-A3B-Compact-v3-Multilingual-Fix.strata"),
            12346,
            65_536,
            KvCacheMode::Auto,
            "secret-token",
            "FluxAiBot local-test",
        );
        let joined = args.join(" ");
        assert_eq!(args.first().map(String::as_str), Some("launch"));
        // Custom .strata files must not be paired with --family/--model:
        // Strata would then look for its own canonical filename.
        assert!(!args.iter().any(|arg| arg == "--family" || arg == "--model"));
        assert!(joined.contains("--context 65536"));
        assert!(joined.contains("--kv int8"));
        assert!(joined.contains("--drafting mtp"));
        assert!(joined.contains("--port 12346"));
        assert!(joined.contains("--access local"));
        assert!(joined.contains("--api-key secret-token"));
        assert!(joined.contains("--save-preset FluxAiBot local-test"));
        assert!(joined.contains("--no-tui"));
    }
}
