//! Application state shared across Tauri commands and the local API gateway.

use crate::domain::{CapabilityDocument, ModelRecord, RuntimeState};
use crate::integrations::IntegrationRegistry;
use crate::model_hub::{self, DownloadProgress, DownloadState, HubSearchResult};
use crate::runtime::gpu::{self, ComputeDevice, RuntimeBackend};
use crate::runtime::lm_studio::LmStudioManager;
use crate::runtime::process_supervisor::ProcessSupervisor;
use crate::runtime::strata;
use crate::runtime::{KvCacheMode, LoadMode};
use crate::security::TokenManager;
use crate::storage::Storage;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use tokio::sync::{watch, Mutex, RwLock};
use tokio::task::JoinHandle;
use tokio::time::Instant;

const RUNTIME_LABEL: &str = "llama-server";
const RUNTIME_PORT: u16 = 12346;
const GATEWAY_PORT: u16 = 12345;
const API_TOKEN_SETTING: &str = "gateway_api_token";
const RUNTIME_CONTEXT_SETTING: &str = "runtime_context_tokens";
const RUNTIME_KV_CACHE_SETTING: &str = "runtime_kv_cache";
const DEFAULT_RUNTIME_CONTEXT_TOKENS: u32 = 8192;
const RUNTIME_CONTEXT_OPTIONS: [u32; 7] = [8192, 32768, 65536, 131072, 200000, 262144, 1_000_000];
const RUNTIME_MEMORY_FALLBACK_CONTEXT_OPTIONS: [u32; 2] = [2048, 4096];
const MAX_GGUF_METADATA_KEY_BYTES: u64 = 16 * 1024;
const MAX_GGUF_METADATA_ENTRIES: u64 = 1_000_000;
const RUNTIME_READINESS_TIMEOUT: Duration = Duration::from_secs(900);
const RUNTIME_CONTEXT_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RUNTIME_LAUNCH_ATTEMPTS: usize = 6;
#[cfg(windows)]
const RUNTIME_MANIFEST: &str = include_str!("../resources/runtime-manifest.json");
#[cfg(target_os = "linux")]
const RUNTIME_MANIFEST: &str = include_str!("../resources/runtime-manifest-linux.json");
#[cfg(not(any(windows, target_os = "linux")))]
const RUNTIME_MANIFEST: &str = include_str!("../resources/runtime-manifest.json");
const EMBEDDED_CPU_RUNTIME_ID: u16 = 101;
const EMBEDDED_VULKAN_RUNTIME_ID: u16 = 102;
const EMBEDDED_CUDA_RUNTIME_ID: u16 = 103;

#[cfg(windows)]
const RUNTIME_ENV_VARS: &[&str] = &["SystemRoot", "PATH", "TEMP", "TMP"];
#[cfg(target_os = "linux")]
const RUNTIME_ENV_VARS: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_DIRS",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "LD_LIBRARY_PATH",
    "VK_ICD_FILENAMES",
    "VK_DRIVER_FILES",
    "VK_ADD_DRIVER_FILES",
    "VK_LOADER_DRIVERS_SELECT",
    "AMD_VULKAN_ICD",
    "RADV_PERFTEST",
];
#[cfg(not(any(windows, target_os = "linux")))]
const RUNTIME_ENV_VARS: &[&str] = &["PATH", "HOME", "TMPDIR"];

fn runtime_environment_allowlist() -> Vec<String> {
    RUNTIME_ENV_VARS
        .iter()
        .map(|name| (*name).to_string())
        .collect()
}

async fn load_or_create_api_token(storage: &Storage) -> AppResult<TokenManager> {
    if let Some(token) = storage.get_setting(API_TOKEN_SETTING).await? {
        if token.len() != 32 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("The saved API token is invalid".to_string());
        }
        return Ok(TokenManager::with_token(token));
    }

    let token = TokenManager::generate();
    storage
        .set_setting(API_TOKEN_SETTING, token.token())
        .await?;
    Ok(token)
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(module_name: *const u16) -> *mut std::ffi::c_void;
    fn FindResourceW(
        module: *mut std::ffi::c_void,
        name: *const u16,
        resource_type: *const u16,
    ) -> *mut std::ffi::c_void;
    fn LoadResource(
        module: *mut std::ffi::c_void,
        resource: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn LockResource(resource: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn SizeofResource(module: *mut std::ffi::c_void, resource: *mut std::ffi::c_void) -> u32;
}

pub type AppResult<T> = Result<T, String>;

#[derive(Deserialize)]
struct RuntimeManifest {
    version: String,
    source_commit: String,
    sha256: String,
    #[serde(default)]
    vulkan_sha256: Option<String>,
    #[serde(default)]
    cuda_sha256: Option<String>,
    #[serde(default)]
    cuda_dependencies: Vec<RuntimeDependency>,
}

#[derive(Deserialize)]
struct RuntimeDependency {
    filename: String,
    sha256: String,
}

pub struct AppState {
    pub storage: Arc<Storage>,
    pub supervisor: Arc<ProcessSupervisor>,
    pub lm_studio: Arc<LmStudioManager>,
    pub runtime_state: Arc<RwLock<RuntimeState>>,
    pub integrations: Arc<RwLock<IntegrationRegistry>>,
    pub capabilities: Arc<RwLock<CapabilityDocument>>,
    pub token: Arc<TokenManager>,
    pub gateway_port: u16,
    pub runtime_port: u16,
    pub gateway_running: Arc<RwLock<bool>>,
    pub gateway_error: Arc<RwLock<Option<String>>>,
    pub runtime_error: Arc<RwLock<Option<String>>>,
    pub runtime_warning: Arc<RwLock<Option<String>>>,
    pub runtime_backend: Arc<RwLock<Option<RuntimeBackend>>>,
    pub compute_device: Arc<RwLock<Option<ComputeDevice>>>,
    pub compute_devices: Arc<RwLock<Option<Vec<ComputeDevice>>>>,
    compute_device_warnings: Arc<RwLock<Option<Vec<String>>>>,
    pub active_model: Arc<RwLock<Option<ModelRecord>>>,
    pub runtime_context_tokens: Arc<RwLock<u32>>,
    pub runtime_effective_context_tokens: Arc<RwLock<Option<u32>>>,
    pub runtime_kv_cache: Arc<RwLock<KvCacheMode>>,
    pub runtime_effective_kv_cache: Arc<RwLock<Option<KvCacheMode>>>,
    pub runtime_effective_load_mode: Arc<RwLock<Option<LoadMode>>>,
    pub models_folder: Arc<RwLock<Option<PathBuf>>>,
    pub model_roots: Arc<RwLock<Vec<PathBuf>>>,
    pub discovered_models: Arc<RwLock<Vec<ModelRecord>>>,
    pub http_client: reqwest::Client,
    pub download_progress: Arc<RwLock<DownloadProgress>>,
    operation_lock: Mutex<()>,
    hardware_probe_lock: Mutex<()>,
    runtime_cancel: Mutex<Option<watch::Sender<bool>>>,
    download_cancel: Mutex<Option<watch::Sender<bool>>>,
    download_task: Mutex<Option<JoinHandle<()>>>,
}

impl AppState {
    pub async fn new() -> Result<Arc<Self>, String> {
        let data_dir = crate::platform::Platform::app_data_dir()?;
        let storage = Arc::new(
            Storage::new(data_dir)
                .await
                .map_err(|e| format!("Failed to initialize storage: {e}"))?,
        );
        let api_token = load_or_create_api_token(&storage).await?;
        let saved_context = storage
            .get_setting(RUNTIME_CONTEXT_SETTING)
            .await
            .map_err(|e| format!("Failed to restore the runtime context setting: {e}"))?;
        let runtime_context_tokens = match saved_context {
            Some(value) => {
                let tokens = value
                    .parse::<u32>()
                    .map_err(|e| format!("Saved runtime context size is invalid: {e}"))?;
                validate_runtime_context_tokens(tokens)?;
                tokens
            }
            None => DEFAULT_RUNTIME_CONTEXT_TOKENS,
        };
        let saved_kv_cache = storage
            .get_setting(RUNTIME_KV_CACHE_SETTING)
            .await
            .map_err(|e| format!("Failed to restore the runtime KV-cache setting: {e}"))?;
        let runtime_kv_cache = saved_kv_cache
            .as_deref()
            .and_then(KvCacheMode::parse)
            .unwrap_or(KvCacheMode::Auto);
        let saved_models_folder = storage
            .get_setting("models_folder")
            .await
            .map_err(|e| format!("Failed to restore the last models folder: {e}"))?
            .map(PathBuf::from);
        let models_folder = saved_models_folder.or_else(|| {
            crate::platform::Platform::home_dir()
                .map(|home| home.join("Ai-me"))
                .filter(|path| path.is_dir())
        });
        let http_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;
        let capabilities = CapabilityDocument {
            protocols: vec!["openai-chat-completions".to_string()],
            endpoints: vec![
                "/health".to_string(),
                "/v1/models".to_string(),
                "/v1/chat/completions".to_string(),
                "/mcp".to_string(),
                "/hub/v1/capabilities".to_string(),
                "/hub/v1/status".to_string(),
            ],
            model_capabilities: vec!["chat".to_string(), "streaming".to_string()],
        };

        Ok(Arc::new(Self {
            storage,
            supervisor: Arc::new(ProcessSupervisor::new()),
            lm_studio: Arc::new(LmStudioManager::new()),
            runtime_state: Arc::new(RwLock::new(RuntimeState::Stopped)),
            integrations: Arc::new(RwLock::new(IntegrationRegistry::new())),
            capabilities: Arc::new(RwLock::new(capabilities)),
            token: Arc::new(api_token),
            gateway_port: GATEWAY_PORT,
            runtime_port: RUNTIME_PORT,
            gateway_running: Arc::new(RwLock::new(false)),
            gateway_error: Arc::new(RwLock::new(None)),
            runtime_error: Arc::new(RwLock::new(None)),
            runtime_warning: Arc::new(RwLock::new(None)),
            runtime_backend: Arc::new(RwLock::new(None)),
            compute_device: Arc::new(RwLock::new(None)),
            compute_devices: Arc::new(RwLock::new(None)),
            compute_device_warnings: Arc::new(RwLock::new(None)),
            active_model: Arc::new(RwLock::new(None)),
            runtime_context_tokens: Arc::new(RwLock::new(runtime_context_tokens)),
            runtime_effective_context_tokens: Arc::new(RwLock::new(None)),
            runtime_kv_cache: Arc::new(RwLock::new(runtime_kv_cache)),
            runtime_effective_kv_cache: Arc::new(RwLock::new(None)),
            runtime_effective_load_mode: Arc::new(RwLock::new(None)),
            models_folder: Arc::new(RwLock::new(models_folder)),
            model_roots: Arc::new(RwLock::new(Vec::new())),
            discovered_models: Arc::new(RwLock::new(Vec::new())),
            http_client,
            download_progress: Arc::new(RwLock::new(DownloadProgress::default())),
            operation_lock: Mutex::new(()),
            hardware_probe_lock: Mutex::new(()),
            runtime_cancel: Mutex::new(None),
            download_cancel: Mutex::new(None),
            download_task: Mutex::new(None),
        }))
    }

    pub async fn get_status(&self) -> AppResult<serde_json::Value> {
        let runtime_state = self.runtime_state.read().await.as_str().to_string();
        let models_folder = self.models_folder.read().await.clone();
        let active_model = self.active_model.read().await.clone();
        let model_count = self.discovered_models.read().await.len();
        let gateway_running = *self.gateway_running.read().await;
        let gateway_error = self.gateway_error.read().await.clone();
        let runtime_error = self.runtime_error.read().await.clone();
        let runtime_warning = self.runtime_warning.read().await.clone();
        let runtime_backend = self
            .runtime_backend
            .read()
            .await
            .map(|backend| backend.as_str());
        let compute_device = self.compute_device.read().await.clone();
        let compute_devices = self
            .compute_devices
            .read()
            .await
            .clone()
            .unwrap_or_default();
        let runtime_context_tokens = *self.runtime_context_tokens.read().await;
        let runtime_effective_context_tokens = *self.runtime_effective_context_tokens.read().await;
        let runtime_kv_cache = self.runtime_kv_cache.read().await.as_str();
        let runtime_effective_kv_cache = self
            .runtime_effective_kv_cache
            .read()
            .await
            .map(|mode| mode.as_str());
        let runtime_load_mode = self
            .runtime_effective_load_mode
            .read()
            .await
            .map(|mode| mode.as_str());

        Ok(json!({
            "runtime_state": runtime_state,
            "runtime_url": format!("http://127.0.0.1:{}", self.runtime_port),
            "api_url": format!("http://127.0.0.1:{}", self.gateway_port),
            "gateway_running": gateway_running,
            "gateway_error": gateway_error,
            "runtime_error": runtime_error,
            "runtime_warning": runtime_warning,
            "runtime_backend": runtime_backend,
            "runtime_context_tokens": runtime_context_tokens,
            "runtime_effective_context_tokens": runtime_effective_context_tokens,
            "runtime_kv_cache": runtime_kv_cache,
            "runtime_effective_kv_cache": runtime_effective_kv_cache,
            "runtime_load_mode": runtime_load_mode,
            "runtime_readiness_timeout_seconds": RUNTIME_READINESS_TIMEOUT.as_secs(),
            "compute_device": compute_device,
            "compute_devices": compute_devices,
            "data_dir": self.storage.data_dir().to_string_lossy().to_string(),
            "active_model": active_model.map(|model| json!({
                "id": model.id,
                "display_name": model.display_name,
            })),
            "model_count": model_count,
            "models_folder": models_folder.map(|path| path.to_string_lossy().to_string()),
        }))
    }

    pub async fn discover_integrations(&self) -> AppResult<serde_json::Value> {
        let registry = self.integrations.read().await;
        serde_json::to_value(registry.discover_all())
            .map_err(|e| format!("Failed to serialize integrations: {e}"))
    }

    pub async fn get_lm_studio_status(&self) -> AppResult<serde_json::Value> {
        let status = self.lm_studio.status().await?;
        serde_json::to_value(status)
            .map_err(|error| format!("Failed to serialize LM Studio status: {error}"))
    }

    pub async fn load_lm_studio_model(&self, model_key: &str) -> AppResult<serde_json::Value> {
        let model = self.lm_studio.load_model(model_key).await?;
        serde_json::to_value(model)
            .map_err(|error| format!("Failed to serialize loaded LM Studio model: {error}"))
    }

    pub async fn unload_lm_studio_model(&self, model_key: &str) -> AppResult<()> {
        self.lm_studio.unload_model(model_key).await
    }

    pub async fn search_huggingface_models(
        &self,
        query: &str,
        max_size_gb: Option<u64>,
    ) -> AppResult<HubSearchResult> {
        let max_size_bytes = max_size_gb.map(|size| size.saturating_mul(1024 * 1024 * 1024));
        let (devices, hardware_warnings) = self.detect_compute_devices().await?;
        let mut result = model_hub::search_models(query, max_size_bytes, &devices).await?;
        result.hardware_warnings = hardware_warnings;
        Ok(result)
    }

    async fn detect_compute_devices(&self) -> AppResult<(Vec<ComputeDevice>, Vec<String>)> {
        let _probe = self.hardware_probe_lock.lock().await;
        if let Some(devices) = self.compute_devices.read().await.clone() {
            let warnings = self
                .compute_device_warnings
                .read()
                .await
                .clone()
                .unwrap_or_default();
            return Ok((devices, warnings));
        }

        let manifest: RuntimeManifest = serde_json::from_str(RUNTIME_MANIFEST)
            .map_err(|error| format!("Invalid bundled runtime manifest: {error}"))?;
        let mut devices = Vec::new();
        let mut warnings = Vec::new();
        for backend in [RuntimeBackend::Cuda, RuntimeBackend::Vulkan] {
            let bundled = match backend {
                RuntimeBackend::Cuda => manifest.cuda_sha256.is_some(),
                RuntimeBackend::Vulkan => manifest.vulkan_sha256.is_some(),
                RuntimeBackend::Cpu => false,
            };
            if !bundled {
                continue;
            }
            // Do not extract and hash the large CUDA runtime on a PC without
            // an NVIDIA driver. This avoids hundreds of megabytes of SSD reads
            // on every launch on AMD/Intel systems.
            if backend == RuntimeBackend::Cuda && !nvidia_driver_present() {
                continue;
            }
            let executable = match Self::extract_embedded_runtime_for_backend(
                self.storage.data_dir(),
                backend,
            ) {
                Ok(path) => path,
                Err(error) => {
                    warnings.push(format!(
                        "{} runtime is unavailable: {error}",
                        backend.as_str()
                    ));
                    continue;
                }
            };
            match gpu::probe_backend(&executable, backend).await {
                Ok(Some(device)) => devices.push(device),
                Ok(None) => {}
                Err(error) => warnings.push(error),
            }
        }
        *self.compute_devices.write().await = Some(devices.clone());
        *self.compute_device_warnings.write().await = Some(warnings.clone());
        Ok((devices, warnings))
    }

    pub async fn start_huggingface_download(
        self: &Arc<Self>,
        repo_id: String,
        revision: String,
        files: Vec<String>,
    ) -> AppResult<()> {
        let _operation = self.operation_lock.lock().await;
        {
            let mut download_task = self.download_task.lock().await;
            if download_task
                .as_ref()
                .is_some_and(|task| !task.is_finished())
            {
                return Err("A model download is already running".to_string());
            }
            if let Some(task) = download_task.take() {
                task.await
                    .map_err(|error| format!("Previous download task failed: {error}"))?;
            }
        }

        if !matches!(
            *self.runtime_state.read().await,
            RuntimeState::Stopped | RuntimeState::Failed
        ) {
            return Err("Stop the active model before downloading another model".to_string());
        }

        let destination_root = self
            .models_folder
            .read()
            .await
            .clone()
            .filter(|path| path.is_dir())
            .unwrap_or_else(|| self.storage.data_dir().join("models"));
        let (cancel_sender, cancel_receiver) = watch::channel(false);
        *self.download_cancel.lock().await = Some(cancel_sender);
        *self.download_progress.write().await = DownloadProgress {
            state: DownloadState::Preparing,
            repo_id: Some(repo_id.clone()),
            ..DownloadProgress::default()
        };

        let app_state = Arc::clone(self);
        let task = tokio::spawn(async move {
            let download_result = model_hub::download_model(
                &repo_id,
                &revision,
                &files,
                &destination_root,
                Arc::clone(&app_state.download_progress),
                cancel_receiver.clone(),
            )
            .await;

            match download_result {
                Ok(_) => {
                    if let Err(error) = app_state
                        .scan_models(&[destination_root.to_string_lossy().to_string()])
                        .await
                    {
                        app_state
                            .fail_download(format!(
                            "Model was downloaded, but scanning the model folder failed: {error}"
                        ))
                            .await;
                    }
                }
                Err(error) => {
                    let state = if *cancel_receiver.borrow() || error == "Download cancelled" {
                        DownloadState::Cancelled
                    } else {
                        DownloadState::Failed
                    };
                    let mut progress = app_state.download_progress.write().await;
                    progress.state = state;
                    progress.error = (error != "Download cancelled").then_some(error);
                    progress.file_name = None;
                }
            }
            *app_state.download_cancel.lock().await = None;
        });
        *self.download_task.lock().await = Some(task);
        Ok(())
    }

    pub async fn get_huggingface_download_progress(&self) -> DownloadProgress {
        self.download_progress.read().await.clone()
    }

    pub async fn cancel_huggingface_download(&self) -> AppResult<()> {
        let cancel = self.download_cancel.lock().await.clone();
        if let Some(cancel) = cancel {
            cancel
                .send(true)
                .map_err(|error| format!("Could not cancel model download: {error}"))?;
        }
        Ok(())
    }

    async fn fail_download(&self, error: String) {
        let mut progress = self.download_progress.write().await;
        progress.state = DownloadState::Failed;
        progress.error = Some(error);
        progress.file_name = None;
    }

    pub async fn get_capabilities(&self) -> AppResult<serde_json::Value> {
        let capabilities = self.capabilities.read().await;
        serde_json::to_value(capabilities.clone())
            .map_err(|e| format!("Failed to serialize capabilities: {e}"))
    }

    pub fn api_token(&self) -> &str {
        self.token.token()
    }

    pub async fn set_gateway_status(&self, running: bool, error: Option<String>) {
        *self.gateway_running.write().await = running;
        *self.gateway_error.write().await = error;
    }

    pub async fn set_runtime_context_tokens(&self, tokens: u32) -> AppResult<()> {
        validate_runtime_context_tokens(tokens)?;
        let _operation = self.operation_lock.lock().await;
        if !matches!(
            *self.runtime_state.read().await,
            RuntimeState::Stopped | RuntimeState::Failed
        ) {
            return Err("Stop the active model before changing its context size.".to_string());
        }
        self.storage
            .set_setting(RUNTIME_CONTEXT_SETTING, &tokens.to_string())
            .await
            .map_err(|e| format!("Failed to save the runtime context setting: {e}"))?;
        *self.runtime_context_tokens.write().await = tokens;
        Ok(())
    }

    pub async fn set_runtime_kv_cache(&self, mode: KvCacheMode) -> AppResult<()> {
        let _operation = self.operation_lock.lock().await;
        if !matches!(
            *self.runtime_state.read().await,
            RuntimeState::Stopped | RuntimeState::Failed
        ) {
            return Err("Stop the active model before changing the KV-cache mode.".to_string());
        }
        self.storage
            .set_setting(RUNTIME_KV_CACHE_SETTING, mode.as_str())
            .await
            .map_err(|e| format!("Failed to save the runtime KV-cache setting: {e}"))?;
        *self.runtime_kv_cache.write().await = mode;
        Ok(())
    }

    pub async fn start_runtime(&self, model_id: &str) -> AppResult<serde_json::Value> {
        let _operation = self.operation_lock.lock().await;
        if self
            .download_task
            .lock()
            .await
            .as_ref()
            .is_some_and(|task| !task.is_finished())
        {
            return Err(
                "Wait for the model download to finish before starting a model".to_string(),
            );
        }
        if runtime_start_is_idempotent(
            *self.runtime_state.read().await,
            self.active_model
                .read()
                .await
                .as_ref()
                .map(|model| model.id.as_str()),
            model_id,
        )? {
            let manifest: RuntimeManifest = serde_json::from_str(RUNTIME_MANIFEST)
                .map_err(|e| format!("Invalid bundled runtime manifest: {e}"))?;
            let active_is_strata = self
                .active_model
                .read()
                .await
                .as_ref()
                .is_some_and(|model| strata::is_strata_path(&model.file_path));
            return Ok(json!({
                "status": "ready",
                "model": model_id,
                "runtime_version": if active_is_strata { "strata".to_string() } else { manifest.version.clone() },
                "runtime_commit": if active_is_strata { String::new() } else { manifest.source_commit.clone() },
                "runtime_backend": self.runtime_backend.read().await.map(|backend| backend.as_str()),
                "context_tokens": *self.runtime_effective_context_tokens.read().await,
                "kv_cache": self
                    .runtime_effective_kv_cache
                    .read()
                    .await
                    .map(|mode| mode.as_str()),
                "load_mode": self
                    .runtime_effective_load_mode
                    .read()
                    .await
                    .map(|mode| mode.as_str()),
                "already_running": true,
            }));
        }
        let model = self
            .discovered_models
            .read()
            .await
            .iter()
            .find(|model| model.id == model_id)
            .cloned()
            .ok_or_else(|| {
                "Select a discovered GGUF model before starting the runtime".to_string()
            })?;
        let model_path = self.validate_model_path(&model).await?;
        if let Some(shard) = parse_gguf_shard(&model_path) {
            if shard.index != 1 {
                return Err(format!(
                    "Это часть {} из {} набора GGUF. Выберите первую часть набора, чтобы llama.cpp смог найти остальные файлы.",
                    shard.index, shard.total
                ));
            }
            let missing = missing_shard_parts(&model_path);
            if !missing.is_empty() {
                return Err(format!(
                    "Набор GGUF неполный: отсутствуют {}. Скачайте все части набора в одну папку.",
                    missing.join(", ")
                ));
            }
        }
        if strata::is_strata_path(&model_path) {
            return self.start_strata_runtime(model).await;
        }
        let lora_adapters =
            find_companion_lora_adapters(&model_path, model.architecture.as_deref());
        let context_tokens = *self.runtime_context_tokens.read().await;
        let context_warning = validate_model_context(&model_path, context_tokens)?;
        let (devices, hardware_warnings) = self.detect_compute_devices().await?;
        let requested_kv_cache = *self.runtime_kv_cache.read().await;
        let estimated_memory = model_hub::estimated_ram(model.size_bytes);
        let available_memory = available_model_memory_bytes(&devices);
        let initial_load_mode =
            choose_load_mode(model.size_bytes, available_memory, context_tokens);
        let mut launch_attempts =
            runtime_launch_attempts(context_tokens, requested_kv_cache, initial_load_mode);
        let mut startup_warnings = hardware_warnings;
        if let Some(warning) = context_warning {
            startup_warnings.push(warning);
        }
        if !lora_adapters.is_empty() {
            let names = lora_adapters
                .iter()
                .filter_map(|path| path.file_name().and_then(|name| name.to_str()))
                .collect::<Vec<_>>()
                .join(", ");
            startup_warnings.push(format!("К модели применены LoRA-адаптеры: {names}."));
        }
        if estimated_memory > available_memory {
            startup_warnings.push(
                "Оценка памяти модели выше доступной. FluxAiBot попробует запустить её с экономичным KV-кэшем; на слабом ПК загрузка может быть медленной, а при нехватке памяти контекст уменьшится автоматически."
                    .to_string(),
            );
        }
        if initial_load_mode == LoadMode::Mmap
            && model_exceeds_memory_budget(model.size_bytes, available_memory)
        {
            startup_warnings.push(
                "Модель не помещается в ОЗУ и VRAM с запасом: используется mmap. Windows может активно читать SSD; для меньшей нагрузки уменьшите контекст или выберите более компактный GGUF."
                    .to_string(),
            );
        }

        {
            let mut state = self.runtime_state.write().await;
            if !matches!(*state, RuntimeState::Stopped | RuntimeState::Failed) {
                return Err(format!(
                    "Cannot start runtime while it is {}",
                    state.as_str()
                ));
            }
            *state = RuntimeState::Starting;
        }
        *self.runtime_error.write().await = None;
        *self.runtime_warning.write().await = None;
        *self.runtime_backend.write().await = None;
        *self.compute_device.write().await = None;
        *self.active_model.write().await = None;
        *self.runtime_effective_context_tokens.write().await = None;
        *self.runtime_effective_kv_cache.write().await = None;
        *self.runtime_effective_load_mode.write().await = None;
        let (cancel_sender, cancel_receiver) = watch::channel(false);
        *self.runtime_cancel.lock().await = Some(cancel_sender);

        let manifest: RuntimeManifest = serde_json::from_str(RUNTIME_MANIFEST)
            .map_err(|e| format!("Invalid bundled runtime manifest: {e}"))?;
        let env_allowlist = runtime_environment_allowlist();
        let candidate_backends = devices
            .iter()
            .map(|device| device.backend)
            .collect::<Vec<_>>();
        let candidate_backends = candidate_backends
            .into_iter()
            .chain(std::iter::once(RuntimeBackend::Cpu))
            .collect::<Vec<_>>();
        let mut selected_backend = None;
        let mut selected_device = None;
        let mut effective_context_tokens = context_tokens;
        let mut selected_kv_cache = launch_attempts
            .first()
            .map(|attempt| attempt.kv_cache)
            .unwrap_or(KvCacheMode::F16);
        let mut selected_load_mode = initial_load_mode;
        let mut startup_errors = Vec::new();

        'backends: for backend in candidate_backends {
            if *cancel_receiver.borrow() {
                startup_errors.push("Runtime startup was canceled".to_string());
                break;
            }
            let executable = match Self::extract_embedded_runtime_for_backend(
                self.storage.data_dir(),
                backend,
            ) {
                Ok(path) => path,
                Err(error) => {
                    startup_errors.push(format!(
                        "{} runtime is unavailable: {error}",
                        backend.as_str()
                    ));
                    continue;
                }
            };
            let mut attempt_index = 0;
            while attempt_index < launch_attempts.len() {
                if *cancel_receiver.borrow() {
                    startup_errors.push("Runtime startup was canceled".to_string());
                    break 'backends;
                }
                let attempt = launch_attempts[attempt_index];
                let attempt_context_tokens = attempt.context_tokens;
                let attempt_kv_cache = attempt.kv_cache;

                let args = build_runtime_args(
                    &model_path,
                    &model.id,
                    self.runtime_port,
                    attempt_context_tokens,
                    attempt_kv_cache,
                    attempt.load_mode,
                    backend,
                    self.token.token(),
                    model.architecture.as_deref(),
                    &lora_adapters,
                );

                let launch_result = async {
                    self.supervisor
                        .spawn(
                            RUNTIME_LABEL,
                            executable.clone(),
                            args,
                            &env_allowlist,
                            Some(model_path.parent().unwrap_or(Path::new(".")).to_path_buf()),
                        )
                        .await?;
                    *self.runtime_state.write().await = RuntimeState::Loading;
                    self.wait_for_runtime(cancel_receiver.clone()).await
                }
                .await;

                match launch_result {
                    Ok(()) => {
                        selected_backend = Some(backend);
                        selected_device = devices
                            .iter()
                            .find(|device| device.backend == backend)
                            .cloned();
                        selected_kv_cache = attempt_kv_cache;
                        selected_load_mode = attempt.load_mode;
                        effective_context_tokens = attempt_context_tokens;
                        match self.probe_runtime_context_tokens().await {
                            Ok(Some(actual_context_tokens)) => {
                                if actual_context_tokens != attempt_context_tokens {
                                    startup_warnings.push(format!(
                                        "Фактический размер контекста — {actual_context_tokens} токенов, а не {attempt_context_tokens}: не хватило памяти для запрошенного контекста."
                                    ));
                                }
                                effective_context_tokens = actual_context_tokens;
                            }
                            Ok(None) => startup_warnings.push(
                                "Не удалось подтвердить фактический размер контекста у runtime."
                                    .to_string(),
                            ),
                            Err(error) => startup_warnings.push(format!(
                                "Не удалось прочитать фактический размер контекста: {error}"
                            )),
                        }
                        break 'backends;
                    }
                    Err(error) => {
                        let diagnostics =
                            match self.supervisor.kill_with_diagnostics(RUNTIME_LABEL).await {
                                Ok(diagnostics) => diagnostics,
                                Err(cleanup_error) => {
                                    startup_errors.push(format!(
                                    "{error}; additionally failed to stop runtime: {cleanup_error}"
                                ));
                                    break 'backends;
                                }
                            };
                        // A tensor-dimension failure is format-level and cannot be
                        // fixed by another backend. An unknown architecture is
                        // backend-specific here: the bundled CUDA binary is a
                        // legacy build, while the Vulkan/CPU binaries support
                        // newer architectures.
                        let backend_independent =
                            has_unsupported_gguf_tensor_dimensions(&diagnostics);
                        let memory_failure = has_memory_allocation_failure(&error, &diagnostics);
                        let flash_attention_failure =
                            has_flash_attention_failure(&error, &diagnostics);
                        let error = format_runtime_startup_failure(&error, &diagnostics);
                        if *cancel_receiver.borrow() {
                            startup_errors.push(error);
                            break 'backends;
                        }
                        if backend_independent {
                            startup_errors
                                .push(format!("{} startup failed: {error}", backend.as_str()));
                            break 'backends;
                        }
                        if memory_failure && attempt.load_mode == LoadMode::None {
                            let fallback = RuntimeLaunchAttempt {
                                context_tokens: attempt_context_tokens,
                                kv_cache: attempt_kv_cache,
                                load_mode: LoadMode::Mmap,
                            };
                            if !launch_attempts.contains(&fallback)
                                && launch_attempts.len() < MAX_RUNTIME_LAUNCH_ATTEMPTS + 4
                            {
                                let insert_at = launch_attempts
                                    .iter()
                                    .rposition(|candidate| {
                                        candidate.context_tokens == attempt_context_tokens
                                    })
                                    .map(|index| index + 1)
                                    .unwrap_or(attempt_index + 1);
                                launch_attempts.insert(insert_at, fallback);
                                startup_errors.push(format!(
                                    "{} could not load the model into RAM at {} tokens; a memory-mapped fallback may read the SSD more often.",
                                    backend.as_str(),
                                    attempt_context_tokens
                                ));
                            }
                        }
                        if attempt_kv_cache.requires_flash_attention() && flash_attention_failure {
                            let fallback = RuntimeLaunchAttempt {
                                context_tokens: attempt_context_tokens,
                                kv_cache: KvCacheMode::F16,
                                load_mode: attempt.load_mode,
                            };
                            if !launch_attempts.contains(&fallback)
                                && launch_attempts.len() < MAX_RUNTIME_LAUNCH_ATTEMPTS + 2
                            {
                                startup_errors.push(format!(
                                    "{} could not use quantized KV cache {} (Flash Attention is unavailable); retrying with f16 at {} tokens.",
                                    backend.as_str(),
                                    attempt_kv_cache.as_str(),
                                    attempt_context_tokens
                                ));
                                launch_attempts.insert(attempt_index + 1, fallback);
                                attempt_index += 1;
                                continue;
                            }
                        }
                        if memory_failure {
                            if let Some(next_attempt) = launch_attempts.get(attempt_index + 1) {
                                startup_errors.push(format!(
                                    "{} could not allocate enough memory at {} tokens with KV {}; retrying with {} tokens and KV {}.",
                                    backend.as_str(),
                                    attempt_context_tokens,
                                    attempt_kv_cache.as_str(),
                                    next_attempt.context_tokens,
                                    next_attempt.kv_cache.as_str()
                                ));
                                attempt_index += 1;
                                continue;
                            }
                        }
                        startup_errors.push(format!(
                            "{} startup failed at {} tokens with KV {}: {error}",
                            backend.as_str(),
                            attempt_context_tokens,
                            attempt_kv_cache.as_str()
                        ));
                        break;
                    }
                }
            }
        }

        *self.runtime_cancel.lock().await = None;
        let Some(backend) = selected_backend else {
            let error = if startup_errors.is_empty() {
                "No compatible runtime backend could be started".to_string()
            } else {
                startup_errors.join("\n\n")
            };
            *self.runtime_state.write().await = RuntimeState::Failed;
            *self.runtime_error.write().await = Some(error.clone());
            return Err(error);
        };

        *self.active_model.write().await = Some(model.clone());
        *self.runtime_backend.write().await = Some(backend);
        *self.compute_device.write().await = selected_device.clone();
        *self.runtime_effective_context_tokens.write().await = Some(effective_context_tokens);
        *self.runtime_effective_kv_cache.write().await = Some(selected_kv_cache);
        *self.runtime_effective_load_mode.write().await = Some(selected_load_mode);
        if selected_load_mode != launch_attempts[0].load_mode {
            startup_warnings.push(format!(
                "Способ загрузки переключён на {} из-за нехватки памяти для режима {}; возможна повышенная нагрузка на SSD.",
                selected_load_mode.as_str(),
                launch_attempts[0].load_mode.as_str()
            ));
        }
        if selected_kv_cache != launch_attempts[0].kv_cache {
            startup_warnings.push(format!(
                "KV-кэш переключён на {} из-за нехватки памяти для режима {}.",
                selected_kv_cache.as_str(),
                launch_attempts[0].kv_cache.as_str()
            ));
        }
        if backend == RuntimeBackend::Cpu {
            startup_warnings.push(
                "Модель работает на CPU через mmap; ответы могут быть значительно медленнее."
                    .to_string(),
            );
        }
        if effective_context_tokens < context_tokens {
            startup_warnings
                .push("Контекст автоматически уменьшен из-за нехватки памяти.".to_string());
        }
        if !startup_errors.is_empty() {
            startup_warnings.extend(startup_errors);
        }
        *self.runtime_warning.write().await =
            (!startup_warnings.is_empty()).then(|| startup_warnings.join("\n"));
        *self.runtime_state.write().await = RuntimeState::Ready;
        Ok(json!({
            "status": "ready",
            "model": model.id,
            "runtime_version": manifest.version,
            "runtime_commit": manifest.source_commit,
            "runtime_backend": backend.as_str(),
            "context_tokens": effective_context_tokens,
            "requested_context_tokens": context_tokens,
            "kv_cache": selected_kv_cache.as_str(),
            "load_mode": selected_load_mode.as_str(),
            "compute_device": selected_device,
            "warning": self.runtime_warning.read().await.clone(),
        }))
    }

    /// Start a `.strata` pack through the installed Strata Terminal. Strata
    /// listens on FluxAiBot's loopback runtime port and accepts its API token,
    /// so the gateway and the built-in chat keep working without changes.
    async fn start_strata_runtime(&self, model: ModelRecord) -> AppResult<serde_json::Value> {
        let context_tokens = *self.runtime_context_tokens.read().await;
        let kv_cache = *self.runtime_kv_cache.read().await;
        {
            let mut state = self.runtime_state.write().await;
            if !matches!(*state, RuntimeState::Stopped | RuntimeState::Failed) {
                return Err(format!(
                    "Cannot start runtime while it is {}",
                    state.as_str()
                ));
            }
            *state = RuntimeState::Starting;
        }
        *self.runtime_error.write().await = None;
        *self.runtime_warning.write().await = None;
        *self.runtime_backend.write().await = None;
        *self.compute_device.write().await = None;
        *self.active_model.write().await = None;
        *self.runtime_effective_context_tokens.write().await = None;
        *self.runtime_effective_kv_cache.write().await = None;
        *self.runtime_effective_load_mode.write().await = None;

        let preset = strata::preset_name(&model.id);
        if let Err(error) = strata::launch(
            &model.file_path,
            self.runtime_port,
            context_tokens,
            kv_cache,
            self.token.token(),
            &preset,
        )
        .await
        {
            *self.runtime_state.write().await = RuntimeState::Failed;
            *self.runtime_error.write().await = Some(error.clone());
            return Err(error);
        }

        let effective_kv = match kv_cache {
            KvCacheMode::Auto | KvCacheMode::Q8_0 => KvCacheMode::Q8_0,
            other => other,
        };
        let warning = "Модель запущена через движок Strata (Windows HIP). Режим загрузки llama.cpp не используется."
            .to_string();
        *self.active_model.write().await = Some(model.clone());
        *self.runtime_effective_context_tokens.write().await = Some(context_tokens);
        *self.runtime_effective_kv_cache.write().await = Some(effective_kv);
        *self.runtime_warning.write().await = Some(warning.clone());
        *self.runtime_state.write().await = RuntimeState::Ready;
        Ok(json!({
            "status": "ready",
            "model": model.id,
            "runtime_version": "strata",
            "runtime_backend": null,
            "context_tokens": context_tokens,
            "requested_context_tokens": context_tokens,
            "kv_cache": effective_kv.as_str(),
            "warning": warning,
        }))
    }

    async fn wait_for_runtime(&self, mut cancel: watch::Receiver<bool>) -> AppResult<()> {
        let health_url = format!("http://127.0.0.1:{}/health", self.runtime_port);
        let deadline = Instant::now() + RUNTIME_READINESS_TIMEOUT;
        let mut last_error = "runtime did not report ready".to_string();
        let mut last_health_error = None;

        loop {
            if !self.supervisor.is_running(RUNTIME_LABEL).await? {
                let detail = last_health_error.as_deref().unwrap_or(last_error.as_str());
                return Err(format!("llama-server exited before readiness: {detail}"));
            }

            let response = tokio::select! {
                _ = cancel.changed() => {
                    if *cancel.borrow() {
                        return Err("Runtime startup was canceled".to_string());
                    }
                    continue;
                }
                response = self.http_client.get(&health_url).bearer_auth(self.token.token()).send() => response,
            };
            match response {
                Ok(response) if response.status().is_success() => return Ok(()),
                Ok(response) => {
                    let status = response.status();
                    match response.text().await {
                        Ok(body) if !body.trim().is_empty() => {
                            let detail = body.chars().take(240).collect::<String>();
                            last_error = format!("health endpoint returned {status}: {detail}");
                            last_health_error = Some(last_error.clone());
                        }
                        Ok(_) => {
                            last_error = format!("health endpoint returned {status}");
                            last_health_error = Some(last_error.clone());
                        }
                        Err(error) => {
                            last_error = format!(
                                "health endpoint returned {status}; failed to read response: {error}"
                            );
                            last_health_error = Some(last_error.clone());
                        }
                    }
                }
                Err(error) => {
                    last_error = error.to_string();
                }
            }

            if Instant::now() >= deadline {
                let detail = last_health_error.as_deref().unwrap_or(last_error.as_str());
                return Err(format!(
                    "llama-server did not become ready within {} seconds: {detail}",
                    RUNTIME_READINESS_TIMEOUT.as_secs()
                ));
            }

            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    async fn probe_runtime_context_tokens(&self) -> AppResult<Option<u32>> {
        let props_url = format!("http://127.0.0.1:{}/props", self.runtime_port);
        let response = self
            .http_client
            .get(&props_url)
            .bearer_auth(self.token.token())
            .timeout(RUNTIME_CONTEXT_PROBE_TIMEOUT)
            .send()
            .await
            .map_err(|error| format!("runtime /props request failed: {error}"))?
            .error_for_status()
            .map_err(|error| format!("runtime /props returned an error: {error}"))?;
        let payload: serde_json::Value = response
            .json()
            .await
            .map_err(|error| format!("runtime /props returned invalid JSON: {error}"))?;
        let Some(context_tokens) = payload
            .pointer("/default_generation_settings/n_ctx")
            .and_then(serde_json::Value::as_u64)
        else {
            return Ok(None);
        };
        Ok(u32::try_from(context_tokens).ok())
    }

    async fn validate_model_path(&self, model: &ModelRecord) -> AppResult<PathBuf> {
        let roots = self.model_roots.read().await.clone();
        let original_metadata = std::fs::symlink_metadata(&model.file_path)
            .map_err(|e| format!("Cannot inspect selected model: {e}"))?;
        if !original_metadata.file_type().is_file() {
            return Err("The selected model must be a regular GGUF file".to_string());
        }
        let path = model
            .file_path
            .canonicalize()
            .map_err(|e| format!("Cannot resolve selected model path: {e}"))?;
        let supported_extension =
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("gguf") || ext.eq_ignore_ascii_case("strata")
                });
        if !supported_extension {
            return Err("The selected model must be a regular GGUF or .strata file".to_string());
        }
        if is_multimodal_projector(&path) {
            return Err(
                "Это файл визуального проектора mmproj, его нельзя запустить отдельно. \
                 Выберите основной GGUF-файл модели."
                    .to_string(),
            );
        }

        let contained = roots.iter().any(|root| {
            root.canonicalize()
                .map(|canonical_root| path.starts_with(canonical_root))
                .unwrap_or(false)
        });
        if !contained {
            return Err(
                "The selected model is outside the folders scanned by FluxAiBot".to_string(),
            );
        }
        let modified_unix_nanos = modified_unix_nanos(&original_metadata)?;
        if original_metadata.len() != model.size_bytes
            || modified_unix_nanos != model.modified_unix_nanos
        {
            return Err(
                "The model file changed after scanning. Scan the model folder again.".into(),
            );
        }
        Ok(path)
    }

    pub fn extract_embedded_runtime(data_dir: &Path) -> AppResult<PathBuf> {
        Self::extract_embedded_runtime_for_backend(data_dir, RuntimeBackend::Cpu)
    }

    pub fn extract_embedded_runtime_for_backend(
        data_dir: &Path,
        backend: RuntimeBackend,
    ) -> AppResult<PathBuf> {
        let manifest: RuntimeManifest = serde_json::from_str(RUNTIME_MANIFEST)
            .map_err(|e| format!("Invalid bundled runtime manifest: {e}"))?;
        let (binary, expected_sha256) = match backend {
            RuntimeBackend::Cpu => (
                embedded_runtime_resource(EMBEDDED_CPU_RUNTIME_ID)?,
                manifest.sha256.as_str(),
            ),
            RuntimeBackend::Vulkan => (
                embedded_runtime_resource(EMBEDDED_VULKAN_RUNTIME_ID)?,
                manifest
                    .vulkan_sha256
                    .as_deref()
                    .ok_or_else(|| "No Vulkan runtime is bundled".to_string())?,
            ),
            RuntimeBackend::Cuda => {
                let expected_sha256 = manifest
                    .cuda_sha256
                    .as_deref()
                    .ok_or_else(|| "No CUDA runtime is bundled".to_string())?;
                let binary = embedded_runtime_resource(EMBEDDED_CUDA_RUNTIME_ID)?;
                let path = extract_runtime_binary(
                    data_dir,
                    backend,
                    &manifest.version,
                    binary,
                    expected_sha256,
                )?;
                for dependency in &manifest.cuda_dependencies {
                    let binary = embedded_cuda_dependency(&dependency.filename)?;
                    extract_runtime_dependency(
                        data_dir,
                        &dependency.filename,
                        binary,
                        &dependency.sha256,
                    )?;
                }
                return Ok(path);
            }
        };
        extract_runtime_binary(
            data_dir,
            backend,
            &manifest.version,
            binary,
            expected_sha256,
        )
    }

    pub async fn stop_runtime(&self) -> AppResult<serde_json::Value> {
        if let Some(cancel) = self.runtime_cancel.lock().await.as_ref() {
            cancel.send_replace(true);
        }
        let _operation = self.operation_lock.lock().await;
        let mut state = self.runtime_state.write().await;
        if *state == RuntimeState::Stopped {
            return Ok(json!({"status": "stopped"}));
        }
        *state = RuntimeState::Stopping;
        drop(state);

        let strata_model_id = self
            .active_model
            .read()
            .await
            .as_ref()
            .filter(|model| strata::is_strata_path(&model.file_path))
            .map(|model| model.id.clone());
        if let Some(model_id) = strata_model_id {
            if let Err(error) = strata::stop(&strata::preset_name(&model_id)).await {
                *self.runtime_state.write().await = RuntimeState::Failed;
                *self.runtime_error.write().await = Some(error.clone());
                return Err(error);
            }
        } else if let Err(error) = self.supervisor.kill(RUNTIME_LABEL).await {
            *self.runtime_state.write().await = RuntimeState::Failed;
            *self.runtime_error.write().await = Some(error.clone());
            return Err(error);
        }

        *self.active_model.write().await = None;
        *self.runtime_error.write().await = None;
        *self.runtime_warning.write().await = None;
        *self.runtime_backend.write().await = None;
        *self.compute_device.write().await = None;
        *self.runtime_effective_context_tokens.write().await = None;
        *self.runtime_effective_kv_cache.write().await = None;
        *self.runtime_effective_load_mode.write().await = None;
        *self.runtime_state.write().await = RuntimeState::Stopped;
        Ok(json!({"status": "stopped"}))
    }

    pub async fn scan_models(&self, folders: &[String]) -> AppResult<serde_json::Value> {
        if folders.is_empty() {
            return Err("Select at least one folder to scan for GGUF models".to_string());
        }

        let folders = folders.to_vec();
        let (models, roots) = tokio::task::spawn_blocking(move || scan_model_folders(&folders))
            .await
            .map_err(|e| format!("Model scan task failed: {e}"))??;
        let first_folder = roots.first().cloned();
        if let Some(folder) = &first_folder {
            self.storage
                .set_setting("models_folder", &folder.to_string_lossy())
                .await
                .map_err(|e| format!("Failed to remember the models folder: {e}"))?;
        }
        *self.models_folder.write().await = first_folder;
        *self.model_roots.write().await = roots;
        *self.discovered_models.write().await = models.clone();

        let summaries = models
            .iter()
            .map(|model| {
                json!({
                    "id": model.id,
                    "display_name": model.display_name,
                    "path": model.file_path.to_string_lossy(),
                    "size": model.size_bytes,
                    "architecture": model.architecture.clone(),
                    "context_length": model.context_metadata,
                    "quantization": model.quantization.clone(),
                    "shard_index": parse_gguf_shard(&model.file_path).map(|shard| shard.index),
                    "shard_total": parse_gguf_shard(&model.file_path).map(|shard| shard.total),
                    "shard_missing": missing_shard_parts(&model.file_path).len(),
                    "role": if is_multimodal_projector(&model.file_path) {
                        "projector"
                    } else {
                        "model"
                    },
                })
            })
            .collect::<Vec<_>>();
        Ok(json!({"models": summaries}))
    }

    pub async fn shutdown(&self) {
        let _ = self.cancel_huggingface_download().await;
        if let Some(task) = self.download_task.lock().await.take() {
            if let Err(error) = task.await {
                eprintln!("Failed to reap model download task during shutdown: {error}");
            }
        }
        if let Err(error) = self.stop_runtime().await {
            eprintln!("Failed to stop llama-server during shutdown: {error}");
        }
        self.storage.close().await;
    }

    pub async fn run_supervisor(&self) {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            interval.tick().await;
            if *self.runtime_state.read().await != RuntimeState::Ready {
                continue;
            }
            if self
                .active_model
                .read()
                .await
                .as_ref()
                .is_some_and(|model| strata::is_strata_path(&model.file_path))
            {
                // Strata owns its background server; it is stopped through
                // `strata launch --stop`, not through llama-server's supervisor.
                continue;
            }

            match self.supervisor.is_running(RUNTIME_LABEL).await {
                Ok(true) => {}
                Ok(false) => {
                    *self.runtime_state.write().await = RuntimeState::Failed;
                    *self.active_model.write().await = None;
                    *self.runtime_backend.write().await = None;
                    *self.compute_device.write().await = None;
                    *self.runtime_warning.write().await = None;
                    *self.runtime_effective_context_tokens.write().await = None;
                    *self.runtime_effective_kv_cache.write().await = None;
                    *self.runtime_effective_load_mode.write().await = None;
                    *self.runtime_error.write().await =
                        Some("llama-server exited unexpectedly".to_string());
                }
                Err(error) => {
                    *self.runtime_state.write().await = RuntimeState::Failed;
                    *self.active_model.write().await = None;
                    *self.runtime_backend.write().await = None;
                    *self.compute_device.write().await = None;
                    *self.runtime_warning.write().await = None;
                    *self.runtime_effective_context_tokens.write().await = None;
                    *self.runtime_effective_kv_cache.write().await = None;
                    *self.runtime_effective_load_mode.write().await = None;
                    *self.runtime_error.write().await = Some(error);
                }
            }
        }
    }
}

fn scan_model_folders(folders: &[String]) -> AppResult<(Vec<ModelRecord>, Vec<PathBuf>)> {
    let mut models = Vec::new();
    let mut roots = Vec::new();

    for folder in folders {
        let root = PathBuf::from(folder)
            .canonicalize()
            .map_err(|e| format!("Cannot open model folder {folder}: {e}"))?;
        if !root.is_dir() {
            return Err(format!("Model folder is not a directory: {folder}"));
        }
        roots.push(root.clone());

        for entry in walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| {
                if !entry.file_type().is_dir() {
                    return true;
                }
                !entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".fluxaibot-")
            })
        {
            let entry = entry.map_err(|e| format!("Failed while scanning {folder}: {e}"))?;
            if !entry.file_type().is_file() {
                continue;
            }
            let is_gguf = entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"));
            let is_strata = entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("strata"));
            if !is_gguf && !is_strata {
                continue;
            }
            if is_strata && strata::is_strata_sidecar(entry.path()) {
                continue;
            }
            if is_gguf && is_per_layer_embedding_sidecar(entry.path()) {
                continue;
            }

            let path = entry
                .path()
                .canonicalize()
                .map_err(|e| format!("Cannot resolve model path: {e}"))?;
            if is_gguf && parse_gguf_shard(&path).is_some_and(|shard| shard.index > 1) {
                continue;
            }
            if !path.starts_with(&root) {
                return Err("Model path escaped the selected folder".to_string());
            }
            let metadata = entry
                .metadata()
                .map_err(|e| format!("Cannot read model metadata: {e}"))?;
            let modified_unix_nanos = modified_unix_nanos(&metadata)?;
            let display_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| "Model file name is not valid Unicode".to_string())?
                .to_string();
            let header = if is_gguf {
                read_gguf_header_summary(&path).ok()
            } else {
                None
            };
            if header
                .as_ref()
                .and_then(|header| header.general_type.as_deref())
                .is_some_and(|kind| kind.eq_ignore_ascii_case("adapter"))
            {
                // LoRA adapters are attached to their base model at launch instead
                // of being offered as standalone models.
                continue;
            }
            let path_hash = Sha256::digest(path.to_string_lossy().as_bytes());
            let id = format!("local-{}", &format!("{path_hash:x}")[..16]);
            models.push(ModelRecord {
                id,
                display_name,
                file_path: path,
                size_bytes: metadata.len(),
                modified_unix_nanos,
                architecture: header.as_ref().and_then(|header| header.architecture.clone()),
                quantization: None,
                context_metadata: header.as_ref().and_then(|header| header.context_length),
                supports_chat: false,
                supports_streaming: false,
                supports_tools: false,
                supports_vision: false,
                supports_embeddings: false,
                notes: Some(if is_strata {
                    "Strata pack; started through the Strata engine with the FluxAiBot runtime port"
                        .to_string()
                } else {
                    "GGUF architecture and context were read; tool and vision support is verified by the runtime"
                        .to_string()
                }),
                last_verified: None,
            });
        }
    }

    models.sort_by(|left, right| left.display_name.cmp(&right.display_name));
    Ok((models, roots))
}

fn runtime_start_is_idempotent(
    state: RuntimeState,
    active_model_id: Option<&str>,
    requested_model_id: &str,
) -> AppResult<bool> {
    match state {
        RuntimeState::Ready if active_model_id == Some(requested_model_id) => Ok(true),
        RuntimeState::Ready => Err(
            "A different model is already running. Stop it before starting another model."
                .to_string(),
        ),
        RuntimeState::Stopped | RuntimeState::Failed => Ok(false),
        _ => Err(format!(
            "Cannot start runtime while it is {}",
            state.as_str()
        )),
    }
}

fn validate_runtime_context_tokens(tokens: u32) -> AppResult<()> {
    if RUNTIME_CONTEXT_OPTIONS.contains(&tokens) {
        Ok(())
    } else {
        Err("Choose a supported context preset: 8192, 32768, 65536, 131072, 200000, 262144, or 1000000 tokens.".to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RuntimeLaunchAttempt {
    context_tokens: u32,
    kv_cache: KvCacheMode,
    load_mode: LoadMode,
}

const LOAD_MODE_NONE_BUDGET_PERCENT: u64 = 80;
const LOAD_MODE_MMAP_HEADROOM_PERCENT: u64 = 50;
const LOAD_MODE_DIRECT_CONTEXT_THRESHOLD: u32 = 131_072;

#[derive(Debug, Clone, PartialEq, Eq)]
struct GgufShardInfo {
    prefix: String,
    index: u32,
    total: u32,
    index_width: usize,
    total_width: usize,
}

fn parse_gguf_shard(path: &Path) -> Option<GgufShardInfo> {
    let file_name = path.file_name()?.to_str()?;
    let stem = file_name
        .strip_suffix(".gguf")
        .or_else(|| file_name.strip_suffix(".GGUF"))?;
    let (before_total, total_text) = stem.rsplit_once("-of-")?;
    let (prefix, index_text) = before_total.rsplit_once('-')?;
    let total = total_text.parse::<u32>().ok()?;
    let index = index_text.parse::<u32>().ok()?;
    if index == 0 || total <= 1 || index > total || prefix.is_empty() {
        return None;
    }
    Some(GgufShardInfo {
        prefix: prefix.to_string(),
        index,
        total,
        index_width: index_text.len(),
        total_width: total_text.len(),
    })
}

fn missing_shard_parts(path: &Path) -> Vec<String> {
    let Some(shard) = parse_gguf_shard(path) else {
        return Vec::new();
    };
    let directory = path.parent().unwrap_or(Path::new("."));
    (1..=shard.total)
        .filter_map(|index| {
            let file_name = format!(
                "{}-{:0index_width$}-of-{:0total_width$}.gguf",
                shard.prefix,
                index,
                shard.total,
                index_width = shard.index_width,
                total_width = shard.total_width,
            );
            (!directory.join(&file_name).is_file()).then_some(file_name)
        })
        .collect()
}

fn model_exceeds_memory_budget(model_size_bytes: u64, available_memory_bytes: u64) -> bool {
    available_memory_bytes == 0
        || model_size_bytes.saturating_mul(100)
            > available_memory_bytes.saturating_mul(LOAD_MODE_NONE_BUDGET_PERCENT)
}

/// Pick a load mode that does not make Windows read the model from the SSD
/// during inference whenever that is practical.
///
/// - With less than 50% free memory the model is loaded directly (`none`), so
///   the OS cannot evict weights under KV-cache pressure.
/// - Long contexts (128k and more) also use direct loading: their KV cache
///   makes page-cache eviction likely, and direct loading measured faster.
/// - Small models with plenty of headroom keep `mmap`; it was faster in
///   measurements because Windows can reuse the file cache.
/// - When the model exceeds 80% of available memory, `mmap` is the only mode
///   that can still start it; a warning tells the user about SSD pressure.
fn choose_load_mode(
    model_size_bytes: u64,
    available_memory_bytes: u64,
    context_tokens: u32,
) -> LoadMode {
    if available_memory_bytes == 0 {
        return LoadMode::Mmap;
    }
    let model_percent = model_size_bytes
        .saturating_mul(100)
        .checked_div(available_memory_bytes)
        .unwrap_or(u64::MAX);
    if model_percent > LOAD_MODE_NONE_BUDGET_PERCENT {
        LoadMode::Mmap
    } else if context_tokens >= LOAD_MODE_DIRECT_CONTEXT_THRESHOLD
        || model_percent > LOAD_MODE_MMAP_HEADROOM_PERCENT
    {
        LoadMode::None
    } else {
        LoadMode::Mmap
    }
}

fn resolve_kv_cache(requested: KvCacheMode, context_tokens: u32) -> KvCacheMode {
    match requested {
        KvCacheMode::Auto => {
            if context_tokens >= 1_000_000 {
                KvCacheMode::Q4_0
            } else if context_tokens >= 65_536 {
                KvCacheMode::Q8_0
            } else {
                KvCacheMode::F16
            }
        }
        mode => mode,
    }
}

/// Ordered fallback ladder: keep the requested context first, then trade KV
/// precision for memory, then reduce the context. Every attempt is a real
/// runtime launch; no attempt is reported as successful until `/props` answers.
fn runtime_launch_attempts(
    requested_tokens: u32,
    requested_kv_cache: KvCacheMode,
    load_mode: LoadMode,
) -> Vec<RuntimeLaunchAttempt> {
    let initial = resolve_kv_cache(requested_kv_cache, requested_tokens);
    let mut attempts = Vec::new();

    push_launch_attempt(&mut attempts, requested_tokens, initial, load_mode);
    match initial {
        KvCacheMode::F16 => push_launch_attempt(
            &mut attempts,
            requested_tokens,
            KvCacheMode::Q8_0,
            load_mode,
        ),
        KvCacheMode::Q8_0 => push_launch_attempt(
            &mut attempts,
            requested_tokens,
            KvCacheMode::Q4_0,
            load_mode,
        ),
        KvCacheMode::Q4_0 | KvCacheMode::Auto => {}
    }
    for context_tokens in runtime_context_attempts(requested_tokens) {
        if context_tokens == requested_tokens {
            continue;
        }
        push_launch_attempt(&mut attempts, context_tokens, initial, load_mode);
        if attempts.len() >= MAX_RUNTIME_LAUNCH_ATTEMPTS {
            break;
        }
    }
    attempts
}

fn push_launch_attempt(
    attempts: &mut Vec<RuntimeLaunchAttempt>,
    context_tokens: u32,
    kv_cache: KvCacheMode,
    load_mode: LoadMode,
) {
    let attempt = RuntimeLaunchAttempt {
        context_tokens,
        kv_cache,
        load_mode,
    };
    if !attempts.contains(&attempt) {
        attempts.push(attempt);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_runtime_args(
    model_path: &Path,
    model_id: &str,
    port: u16,
    context_tokens: u32,
    kv_cache: KvCacheMode,
    load_mode: LoadMode,
    backend: RuntimeBackend,
    api_key: &str,
    architecture: Option<&str>,
    lora_adapters: &[PathBuf],
) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-m"),
        model_path.as_os_str().to_os_string(),
        OsString::from("--alias"),
        OsString::from(model_id),
        OsString::from("--host"),
        OsString::from("127.0.0.1"),
        OsString::from("--port"),
        OsString::from(port.to_string()),
        OsString::from("--ctx-size"),
        OsString::from(context_tokens.to_string()),
        OsString::from("--load-mode"),
        OsString::from(load_mode.as_str()),
        OsString::from("--no-webui"),
        OsString::from("--no-slots"),
        OsString::from("--api-key"),
        OsString::from(api_key),
    ];
    if load_mode == LoadMode::Mmap {
        args.extend([OsString::from("--lazy-mode"), OsString::from("on")]);
    }
    if let Some(cache_type) = kv_cache.cache_type() {
        args.extend([
            OsString::from("--flash-attn"),
            OsString::from("on"),
            OsString::from("--cache-type-k"),
            OsString::from(cache_type),
            OsString::from("--cache-type-v"),
            OsString::from(cache_type),
        ]);
    }
    if backend == RuntimeBackend::Cpu {
        args.push(OsString::from("--no-repack"));
    } else {
        args.extend([
            OsString::from("--gpu-layers"),
            OsString::from("auto"),
            OsString::from("--fit"),
            OsString::from("on"),
        ]);
    }
    if architecture.is_some_and(is_qwen4_architecture) {
        // Qwen4 ships its MTP head inside the GGUF; `draft-mtp` uses it for
        // self-speculative decoding. The Swift Qwen4 comparison in the local
        // guide used low reasoning effort, and its model card recommends these
        // sampling defaults.
        args.extend([
            OsString::from("--spec-type"),
            OsString::from("draft-mtp"),
            OsString::from("--spec-draft-n-max"),
            OsString::from("2"),
            OsString::from("--reasoning-effort"),
            OsString::from("low"),
            OsString::from("--temp"),
            OsString::from("1.0"),
            OsString::from("--top-p"),
            OsString::from("0.95"),
            OsString::from("--top-k"),
            OsString::from("20"),
            OsString::from("--min-p"),
            OsString::from("0.0"),
        ]);
    }
    if !lora_adapters.is_empty() {
        let joined = lora_adapters
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",");
        args.extend([OsString::from("--lora"), OsString::from(joined)]);
    }
    args
}

fn validate_model_context(path: &Path, requested_tokens: u32) -> AppResult<Option<String>> {
    let model_context = match read_gguf_context_length(path) {
        Ok(context) => context,
        Err(error) => {
            if requested_tokens == 1_000_000 {
                return Err(format!(
                    "Контекст 1 000 000 токенов не подтверждён метаданными этой GGUF-модели: {error}"
                ));
            }
            return Ok(Some(format!(
                "Не удалось прочитать метаданные GGUF перед запуском: {error}"
            )));
        }
    };
    let Some(model_context) = model_context else {
        if requested_tokens == 1_000_000 {
            return Err(
                "Контекст 1 000 000 токенов не подтверждён метаданными этой GGUF-модели."
                    .to_string(),
            );
        }
        return Ok(None);
    };
    if requested_tokens == 1_000_000 && model_context < u64::from(requested_tokens) {
        return Err(format!(
            "Эта модель заявляет контекст до {model_context} токенов; запуск с 1 000 000 не разрешён."
        ));
    }
    if u64::from(requested_tokens) > model_context {
        return Ok(Some(format!(
            "Модель заявляет контекст до {model_context} токенов; запрошено {requested_tokens}. \
             llama.cpp может расширить контекст, но качество на длинных промптах не гарантировано."
        )));
    }
    Ok(None)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct GgufHeaderSummary {
    architecture: Option<String>,
    context_length: Option<u64>,
    /// `general.type` as written by llama.cpp. LoRA adapters use `adapter`.
    general_type: Option<String>,
}

fn read_gguf_context_length(path: &Path) -> AppResult<Option<u64>> {
    Ok(read_gguf_header_summary(path)?.context_length)
}

/// Adaptors stored next to a model are applied when the model starts. Only a
/// GGUF with `general.type = adapter` and the same architecture as the base
/// model is attached, so other models in the same folder never receive it.
fn find_companion_lora_adapters(
    model_path: &Path,
    model_architecture: Option<&str>,
) -> Vec<PathBuf> {
    let Some(architecture) = model_architecture else {
        return Vec::new();
    };
    let Some(directory) = model_path.parent() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut adapters = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path == model_path {
            continue;
        }
        let is_gguf = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"));
        if !is_gguf {
            continue;
        }
        let Ok(header) = read_gguf_header_summary(&path) else {
            continue;
        };
        let is_adapter = header
            .general_type
            .as_deref()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("adapter"));
        let same_architecture = header
            .architecture
            .as_deref()
            .is_some_and(|candidate| candidate.eq_ignore_ascii_case(architecture));
        if is_adapter && same_architecture {
            adapters.push(path);
        }
    }
    adapters.sort();
    adapters
}

fn is_qwen4_architecture(architecture: &str) -> bool {
    architecture.eq_ignore_ascii_case("qwen4") || architecture.eq_ignore_ascii_case("qwen4exp")
}

fn read_gguf_header_summary(path: &Path) -> AppResult<GgufHeaderSummary> {
    let mut file =
        std::fs::File::open(path).map_err(|error| format!("Cannot read GGUF metadata: {error}"))?;
    let mut magic = [0; 4];
    file.read_exact(&mut magic)
        .map_err(|error| format!("Cannot read GGUF header: {error}"))?;
    if &magic != b"GGUF" {
        return Err("The selected model does not have a valid GGUF header".to_string());
    }

    let version = read_gguf_u32(&mut file)?;
    if !(2..=3).contains(&version) {
        return Err(format!("Unsupported GGUF metadata version: {version}"));
    }
    read_gguf_u64(&mut file)?; // Tensor count.
    let metadata_count = read_gguf_u64(&mut file)?;
    if metadata_count > MAX_GGUF_METADATA_ENTRIES {
        return Err("GGUF metadata contains an unreasonable number of entries".to_string());
    }

    let mut summary = GgufHeaderSummary::default();
    for _ in 0..metadata_count {
        let key = read_gguf_string(&mut file, MAX_GGUF_METADATA_KEY_BYTES)?;
        let value_type = read_gguf_u32(&mut file)?;
        if key == "general.architecture" && value_type == 8 {
            let architecture = read_gguf_string(&mut file, 1024)?;
            if !architecture.trim().is_empty() {
                summary.architecture = Some(architecture);
            }
        } else if key == "general.type" && value_type == 8 {
            let general_type = read_gguf_string(&mut file, 1024)?;
            if !general_type.trim().is_empty() {
                summary.general_type = Some(general_type);
            }
        } else if key == "context_length" || key.ends_with(".context_length") {
            if let Some(value) = read_gguf_integer(&mut file, value_type)? {
                summary.context_length = Some(value);
            }
        } else {
            skip_gguf_value(&mut file, value_type)?;
        }
        if summary.architecture.is_some()
            && summary.context_length.is_some()
            && summary.general_type.is_some()
        {
            break;
        }
    }

    Ok(summary)
}

fn read_gguf_u32(reader: &mut impl Read) -> AppResult<u32> {
    let mut bytes = [0; 4];
    reader
        .read_exact(&mut bytes)
        .map_err(|error| format!("Invalid GGUF metadata: {error}"))?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_gguf_u64(reader: &mut impl Read) -> AppResult<u64> {
    let mut bytes = [0; 8];
    reader
        .read_exact(&mut bytes)
        .map_err(|error| format!("Invalid GGUF metadata: {error}"))?;
    Ok(u64::from_le_bytes(bytes))
}

fn read_gguf_string(reader: &mut impl Read, max_bytes: u64) -> AppResult<String> {
    let length = read_gguf_u64(reader)?;
    if length > max_bytes {
        return Err("GGUF metadata key exceeds the supported size".to_string());
    }
    let length = usize::try_from(length)
        .map_err(|_| "GGUF metadata key exceeds the supported size".to_string())?;
    let mut bytes = vec![0; length];
    reader
        .read_exact(&mut bytes)
        .map_err(|error| format!("Invalid GGUF metadata key: {error}"))?;
    String::from_utf8(bytes).map_err(|error| format!("GGUF metadata key is not UTF-8: {error}"))
}

fn read_gguf_integer(
    reader: &mut (impl Read + std::io::Seek),
    value_type: u32,
) -> AppResult<Option<u64>> {
    let value = match value_type {
        0 => {
            let mut value = [0; 1];
            reader
                .read_exact(&mut value)
                .map_err(|error| error.to_string())?;
            Some(u64::from(value[0]))
        }
        1 => {
            let mut value = [0; 1];
            reader
                .read_exact(&mut value)
                .map_err(|error| error.to_string())?;
            i8::from_le_bytes(value).try_into().ok()
        }
        2 => {
            let mut value = [0; 2];
            reader
                .read_exact(&mut value)
                .map_err(|error| error.to_string())?;
            Some(u64::from(u16::from_le_bytes(value)))
        }
        3 => {
            let mut value = [0; 2];
            reader
                .read_exact(&mut value)
                .map_err(|error| error.to_string())?;
            i16::from_le_bytes(value).try_into().ok()
        }
        4 => Some(u64::from(read_gguf_u32(reader)?)),
        5 => i32::from_le_bytes(read_gguf_u32(reader)?.to_le_bytes())
            .try_into()
            .ok(),
        10 => Some(read_gguf_u64(reader)?),
        11 => i64::from_le_bytes(read_gguf_u64(reader)?.to_le_bytes())
            .try_into()
            .ok(),
        _ => {
            skip_gguf_value(reader, value_type)?;
            None
        }
    };
    Ok(value)
}

fn skip_gguf_value(reader: &mut (impl Read + std::io::Seek), value_type: u32) -> AppResult<()> {
    use std::io::SeekFrom;

    let length = match value_type {
        0 | 1 | 7 => 1,
        2 | 3 => 2,
        4..=6 => 4,
        10..=12 => 8,
        8 => {
            let string_length = read_gguf_u64(reader)?;
            i64::try_from(string_length)
                .map_err(|_| "GGUF metadata string is too large".to_string())?
        }
        9 => {
            let element_type = read_gguf_u32(reader)?;
            let count = read_gguf_u64(reader)?;
            if element_type == 8 {
                if count > MAX_GGUF_METADATA_ENTRIES {
                    return Err("GGUF metadata array is too large".to_string());
                }
                for _ in 0..count {
                    let string_length = read_gguf_u64(reader)?;
                    let string_length = i64::try_from(string_length)
                        .map_err(|_| "GGUF metadata string is too large".to_string())?;
                    reader
                        .seek(SeekFrom::Current(string_length))
                        .map_err(|error| format!("Invalid GGUF metadata array: {error}"))?;
                }
                return Ok(());
            }
            let element_size = gguf_scalar_size(element_type)
                .ok_or_else(|| "Unsupported GGUF metadata array element type".to_string())?;
            let byte_length = count
                .checked_mul(element_size)
                .ok_or_else(|| "GGUF metadata array size overflow".to_string())?;
            i64::try_from(byte_length)
                .map_err(|_| "GGUF metadata array is too large".to_string())?
        }
        _ => return Err(format!("Unsupported GGUF metadata type: {value_type}")),
    };
    reader
        .seek(SeekFrom::Current(length))
        .map_err(|error| format!("Invalid GGUF metadata value: {error}"))?;
    Ok(())
}

fn gguf_scalar_size(value_type: u32) -> Option<u64> {
    match value_type {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn has_unsupported_gguf_tensor_dimensions(diagnostics: &[String]) -> bool {
    diagnostics.iter().any(|line| {
        let line = line.to_ascii_lowercase();
        line.contains("invalid number of dimensions")
            && (line.contains("tensor") || line.contains("gguf_init_from_reader"))
    })
}

fn runtime_context_attempts(requested_tokens: u32) -> Vec<u32> {
    let mut contexts = vec![requested_tokens];
    contexts.extend(
        RUNTIME_CONTEXT_OPTIONS
            .iter()
            .rev()
            .chain(RUNTIME_MEMORY_FALLBACK_CONTEXT_OPTIONS.iter().rev())
            .copied()
            .filter(|tokens| *tokens < requested_tokens),
    );
    contexts
}

fn has_memory_allocation_failure(error: &str, diagnostics: &[String]) -> bool {
    let diagnostics = std::iter::once(error).chain(diagnostics.iter().map(String::as_str));
    diagnostics.into_iter().any(|line| {
        let line = line.to_ascii_lowercase();
        [
            "failed to allocate",
            "unable to allocate",
            "allocation failed",
            "out of memory",
            "erroroutofdevicememory",
            "failed to fit model into system memory",
            "not enough memory",
        ]
        .iter()
        .any(|marker| line.contains(marker))
    })
}

fn has_unsupported_model_architecture(error: &str, diagnostics: &[String]) -> bool {
    let diagnostics = std::iter::once(error).chain(diagnostics.iter().map(String::as_str));
    diagnostics.into_iter().any(|line| {
        let line = line.to_ascii_lowercase();
        (line.contains("unknown model architecture")
            || line.contains("unsupported model architecture"))
            && !line.contains("flash attention")
    })
}

fn has_flash_attention_failure(error: &str, diagnostics: &[String]) -> bool {
    let diagnostics = std::iter::once(error).chain(diagnostics.iter().map(String::as_str));
    diagnostics.into_iter().any(|line| {
        let line = line.to_ascii_lowercase();
        [
            "flash attention",
            "flash_attn",
            "quantized v cache",
            "cache type v",
            "unsupported cache type",
        ]
        .iter()
        .any(|marker| line.contains(marker))
    })
}

#[cfg(windows)]
fn nvidia_driver_present() -> bool {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .map(|root| root.join("System32").join("nvapi64.dll").is_file())
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn nvidia_driver_present() -> bool {
    false
}

fn available_model_memory_bytes(devices: &[ComputeDevice]) -> u64 {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    combined_available_model_memory(system.available_memory(), devices)
}

fn combined_available_model_memory(available_ram: u64, devices: &[ComputeDevice]) -> u64 {
    let available_vram = devices
        .iter()
        .filter_map(|device| device.free_memory_bytes)
        .max()
        .unwrap_or_default();
    available_ram.saturating_add(available_vram)
}

fn format_runtime_startup_failure(error: &str, diagnostics: &[String]) -> String {
    let detail = if diagnostics.is_empty() {
        error.to_string()
    } else {
        format!(
            "{error}\nRuntime startup diagnostics:\n{}",
            diagnostics.join("\n")
        )
    };

    if has_unsupported_model_architecture(error, diagnostics) {
        format!(
            "Архитектура модели не поддерживается этим backend-ом встроенного llama.cpp. \
             FluxAiBot попробует остальные backend-ы; если ошибка повторяется на всех, нужна другая GGUF-модель \
             или runtime новее текущей версии.\n\n{detail}"
        )
    } else if has_unsupported_gguf_tensor_dimensions(diagnostics) {
        format!(
            "Файл модели содержит тензор с числом измерений, которое не поддерживается встроенным llama.cpp. \
             Ошибка формата не зависит от Vulkan или CPU: повторный запуск на другом backend не поможет. \
             Проверьте файл в исходном репозитории и скачайте совместимый GGUF-вариант модели.\n\n{detail}"
        )
    } else if has_memory_allocation_failure(error, diagnostics) {
        format!(
            "Недостаточно свободной памяти для загрузки этой модели или её KV-кэша. \
             FluxAiBot автоматически попробует меньший контекст и доступные backend-ы. \
             Если запуск не удастся, закройте другие программы и выберите меньшую/сильнее квантованную модель.\n\n{detail}"
        )
    } else {
        detail
    }
}

fn modified_unix_nanos(metadata: &std::fs::Metadata) -> AppResult<u128> {
    metadata
        .modified()
        .map_err(|e| format!("Cannot read model modification time: {e}"))?
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .map_err(|e| format!("Model modification time predates the Unix epoch: {e}"))
}

fn is_multimodal_projector(path: &Path) -> bool {
    path.file_name()
        .map(|name| {
            name.to_string_lossy()
                .to_ascii_lowercase()
                .contains("mmproj")
        })
        .unwrap_or(false)
}

/// Qwen4's per-layer embedding (PLE) table is a companion of a Strata/GGUF
/// model, not a language model that can run on its own.
fn is_per_layer_embedding_sidecar(path: &Path) -> bool {
    path.file_name()
        .map(|name| {
            let upper = name.to_string_lossy().to_ascii_uppercase();
            upper.contains("-PLE-") || upper.contains("_PLE_")
        })
        .unwrap_or(false)
}

fn extract_runtime_binary(
    data_dir: &Path,
    backend: RuntimeBackend,
    version: &str,
    binary: &[u8],
    expected_sha256: &str,
) -> AppResult<PathBuf> {
    let runtime_dir = data_dir.join("runtime");
    #[cfg(windows)]
    let executable_extension = ".exe";
    #[cfg(not(windows))]
    let executable_extension = "";
    let filename = if backend == RuntimeBackend::Cpu {
        format!("llama-server-{version}-{expected_sha256}{executable_extension}")
    } else {
        format!(
            "llama-server-{}-{version}-{expected_sha256}{executable_extension}",
            backend.as_str(),
        )
    };
    let path = runtime_dir.join(filename);
    extract_verified_file(
        &runtime_dir,
        path.file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "Invalid embedded runtime file name".to_string())?,
        binary,
        expected_sha256,
    )?;
    Ok(path)
}

fn extract_runtime_dependency(
    data_dir: &Path,
    filename: &str,
    binary: &[u8],
    expected_sha256: &str,
) -> AppResult<PathBuf> {
    let runtime_dir = data_dir.join("runtime");
    extract_verified_file(&runtime_dir, filename, binary, expected_sha256)?;
    Ok(runtime_dir.join(filename))
}

fn embedded_cuda_dependency(filename: &str) -> AppResult<&'static [u8]> {
    let resource_id = match filename {
        "cublas64_13.dll" => 104,
        "cublasLt64_13.dll" => 105,
        "cudart64_13.dll" => 106,
        "msvcp140.dll" => 107,
        "vcruntime140.dll" => 108,
        "vcruntime140_1.dll" => 109,
        _ => {
            return Err(format!(
                "Unsupported CUDA runtime dependency in manifest: {filename}"
            ))
        }
    };
    embedded_runtime_resource(resource_id)
}

#[cfg(windows)]
fn embedded_runtime_resource(resource_id: u16) -> AppResult<&'static [u8]> {
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    if module.is_null() {
        return Err("Cannot locate the FluxAiBot executable module".to_string());
    }

    let name = resource_id as usize as *const u16;
    let resource_type = 10usize as *const u16;
    let resource = unsafe { FindResourceW(module, name, resource_type) };
    if resource.is_null() {
        return Err(format!(
            "Embedded runtime resource {resource_id} was not found"
        ));
    }
    let size = unsafe { SizeofResource(module, resource) };
    if size == 0 {
        return Err(format!("Embedded runtime resource {resource_id} is empty"));
    }
    let loaded = unsafe { LoadResource(module, resource) };
    if loaded.is_null() {
        return Err(format!(
            "Cannot load embedded runtime resource {resource_id}"
        ));
    }
    let data = unsafe { LockResource(loaded) };
    if data.is_null() {
        return Err(format!(
            "Cannot access embedded runtime resource {resource_id}"
        ));
    }
    Ok(unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size as usize) })
}

#[cfg(target_os = "linux")]
fn embedded_runtime_resource(resource_id: u16) -> AppResult<&'static [u8]> {
    match resource_id {
        EMBEDDED_CPU_RUNTIME_ID => Ok(include_bytes!("../resources/linux/llama-server-cpu")),
        EMBEDDED_VULKAN_RUNTIME_ID => Ok(include_bytes!("../resources/linux/llama-server-vulkan")),
        _ => Err(format!(
            "Embedded runtime resource {resource_id} is not available in the Linux build"
        )),
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn embedded_runtime_resource(_resource_id: u16) -> AppResult<&'static [u8]> {
    Err("Bundled runtime resources are available only on Windows".to_string())
}

#[cfg(unix)]
fn make_runtime_executable(path: &Path) -> AppResult<()> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("Cannot make the embedded runtime executable: {error}"))
}

#[cfg(not(unix))]
fn make_runtime_executable(_path: &Path) -> AppResult<()> {
    Ok(())
}

fn extract_verified_file(
    directory: &Path,
    filename: &str,
    binary: &[u8],
    expected_sha256: &str,
) -> AppResult<()> {
    let actual_sha256 = format!("{:x}", Sha256::digest(binary));
    if !actual_sha256.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "Embedded {filename} failed its SHA-256 integrity check"
        ));
    }
    std::fs::create_dir_all(directory)
        .map_err(|e| format!("Cannot create runtime directory: {e}"))?;
    let path = directory.join(filename);
    if path.is_file() && hash_file(&path)?.eq_ignore_ascii_case(expected_sha256) {
        make_runtime_executable(&path)?;
        return Ok(());
    }
    if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|e| format!("Cannot replace invalid embedded {filename}: {e}"))?;
    }

    let temporary_path = directory.join(format!(".runtime-{}.tmp", uuid::Uuid::new_v4()));
    let write_result = (|| -> AppResult<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)
            .map_err(|e| format!("Cannot create temporary {filename}: {e}"))?;
        file.write_all(binary)
            .map_err(|e| format!("Cannot write embedded {filename}: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("Cannot flush embedded {filename}: {e}"))?;
        Ok(())
    })();
    if let Err(error) = write_result {
        if temporary_path.exists() {
            std::fs::remove_file(&temporary_path).map_err(|cleanup_error| {
                format!("{error}; failed to remove temporary runtime: {cleanup_error}")
            })?;
        }
        return Err(error);
    }
    std::fs::rename(&temporary_path, &path).map_err(|e| {
        let cleanup = std::fs::remove_file(&temporary_path);
        match cleanup {
            Ok(()) => format!("Cannot install embedded {filename}: {e}"),
            Err(cleanup_error) => {
                format!("Cannot install embedded {filename}: {e}; cleanup failed: {cleanup_error}")
            }
        }
    })?;
    make_runtime_executable(&path)?;
    Ok(())
}

fn hash_file(path: &Path) -> AppResult<String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("Cannot read model file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 1024 * 1024];
    loop {
        let bytes_read = file
            .read(&mut buffer)
            .map_err(|e| format!("Failed to hash model file: {e}"))?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_gguf_string(output: &mut Vec<u8>, value: &str) {
        output.extend((value.len() as u64).to_le_bytes());
        output.extend(value.as_bytes());
    }

    fn write_gguf_header(metadata_count: u64) -> Vec<u8> {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3_u32.to_le_bytes());
        bytes.extend(0_u64.to_le_bytes());
        bytes.extend(metadata_count.to_le_bytes());
        bytes
    }

    #[test]
    fn reads_context_length_from_gguf_metadata_after_string_arrays() {
        let mut bytes = write_gguf_header(3);
        write_gguf_string(&mut bytes, "general.architecture");
        bytes.extend(8_u32.to_le_bytes());
        write_gguf_string(&mut bytes, "qwen3");
        write_gguf_string(&mut bytes, "tokenizer.ggml.tokens");
        bytes.extend(9_u32.to_le_bytes());
        bytes.extend(8_u32.to_le_bytes());
        bytes.extend(2_u64.to_le_bytes());
        write_gguf_string(&mut bytes, "one");
        write_gguf_string(&mut bytes, "two");
        write_gguf_string(&mut bytes, "qwen3.context_length");
        bytes.extend(4_u32.to_le_bytes());
        bytes.extend(1_000_000_u32.to_le_bytes());

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("model.gguf");
        std::fs::write(&path, bytes).unwrap();

        assert_eq!(read_gguf_context_length(&path).unwrap(), Some(1_000_000));
        assert!(validate_model_context(&path, 1_000_000).is_ok());
    }

    #[test]
    fn warns_when_requested_context_exceeds_declared_model_context() {
        let mut bytes = write_gguf_header(2);
        write_gguf_string(&mut bytes, "general.architecture");
        bytes.extend(8_u32.to_le_bytes());
        write_gguf_string(&mut bytes, "qwen3");
        write_gguf_string(&mut bytes, "qwen3.context_length");
        bytes.extend(4_u32.to_le_bytes());
        bytes.extend(4096_u32.to_le_bytes());

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("short-context.gguf");
        std::fs::write(&path, bytes).unwrap();

        let warning = validate_model_context(&path, 8192)
            .unwrap()
            .expect("a context larger than the model declaration must warn");
        assert!(warning.contains("4096"));
        assert!(warning.contains("8192"));
        assert!(validate_model_context(&path, 4096).unwrap().is_none());
    }

    #[test]
    fn parses_gguf_shards_and_reports_missing_parts() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("model-00001-of-00002.gguf");
        std::fs::write(&first, b"first").unwrap();
        let info = parse_gguf_shard(&first).unwrap();
        assert_eq!(info.prefix, "model");
        assert_eq!(info.index, 1);
        assert_eq!(info.total, 2);
        assert_eq!(
            missing_shard_parts(&first),
            vec!["model-00002-of-00002.gguf".to_string()]
        );

        let second = directory.path().join("model-00002-of-00002.gguf");
        std::fs::write(&second, b"second").unwrap();
        assert!(missing_shard_parts(&first).is_empty());
        assert!(parse_gguf_shard(Path::new("model.gguf")).is_none());
    }

    #[test]
    fn reads_architecture_and_context_from_gguf_header() {
        let mut bytes = write_gguf_header(2);
        write_gguf_string(&mut bytes, "general.architecture");
        bytes.extend(8_u32.to_le_bytes());
        write_gguf_string(&mut bytes, "inkling2_loop");
        write_gguf_string(&mut bytes, "inkling2_loop.context_length");
        bytes.extend(4_u32.to_le_bytes());
        bytes.extend(1_048_576_u32.to_le_bytes());

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("model.gguf");
        std::fs::write(&path, bytes).unwrap();

        let summary = read_gguf_header_summary(&path).unwrap();
        assert_eq!(summary.architecture.as_deref(), Some("inkling2_loop"));
        assert_eq!(summary.context_length, Some(1_048_576));
    }

    #[test]
    fn reads_general_type_for_lora_adapters() {
        let mut bytes = write_gguf_header(3);
        write_gguf_string(&mut bytes, "general.architecture");
        bytes.extend(8_u32.to_le_bytes());
        write_gguf_string(&mut bytes, "qwen4exp");
        write_gguf_string(&mut bytes, "general.type");
        bytes.extend(8_u32.to_le_bytes());
        write_gguf_string(&mut bytes, "adapter");
        write_gguf_string(&mut bytes, "qwen4exp.context_length");
        bytes.extend(4_u32.to_le_bytes());
        bytes.extend(262_144_u32.to_le_bytes());

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("adapter.gguf");
        std::fs::write(&path, bytes).unwrap();

        let summary = read_gguf_header_summary(&path).unwrap();
        assert_eq!(summary.general_type.as_deref(), Some("adapter"));
    }

    #[test]
    fn scan_hides_adapters_and_attaches_matching_companion() {
        fn gguf_header(architecture: &str, kind: Option<&str>, context: Option<u32>) -> Vec<u8> {
            let count = 1 + u64::from(kind.is_some()) + u64::from(context.is_some());
            let mut bytes = write_gguf_header(count);
            write_gguf_string(&mut bytes, "general.architecture");
            bytes.extend(8_u32.to_le_bytes());
            write_gguf_string(&mut bytes, architecture);
            if let Some(kind) = kind {
                write_gguf_string(&mut bytes, "general.type");
                bytes.extend(8_u32.to_le_bytes());
                write_gguf_string(&mut bytes, kind);
            }
            if let Some(context) = context {
                write_gguf_string(&mut bytes, &format!("{architecture}.context_length"));
                bytes.extend(4_u32.to_le_bytes());
                bytes.extend(context.to_le_bytes());
            }
            bytes
        }

        let directory = tempfile::tempdir().unwrap();
        let base = directory.path().join("base.gguf");
        let adapter = directory.path().join("fix.gguf");
        let foreign = directory.path().join("other.gguf");
        std::fs::write(&base, gguf_header("qwen4exp", Some("model"), Some(262_144))).unwrap();
        std::fs::write(&adapter, gguf_header("qwen4exp", Some("adapter"), None)).unwrap();
        std::fs::write(&foreign, gguf_header("qwen3", Some("adapter"), None)).unwrap();

        let (models, _) = scan_model_folders(&[directory.path().to_string_lossy().to_string()])
            .expect("scan should succeed");
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].file_path, base.canonicalize().unwrap());
        assert_eq!(
            find_companion_lora_adapters(&base, Some("qwen4exp")),
            vec![adapter]
        );
    }

    #[test]
    fn rejects_invalid_gguf_and_does_not_infer_missing_context_support() {
        let directory = tempfile::tempdir().unwrap();
        let invalid_path = directory.path().join("invalid.gguf");
        std::fs::write(&invalid_path, b"not gguf").unwrap();
        assert!(read_gguf_context_length(&invalid_path).is_err());

        let mut bytes = write_gguf_header(1);
        write_gguf_string(&mut bytes, "general.architecture");
        bytes.extend(8_u32.to_le_bytes());
        write_gguf_string(&mut bytes, "qwen3");
        let path = directory.path().join("without-context.gguf");
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(read_gguf_context_length(&path).unwrap(), None);
        assert!(validate_model_context(&path, 1_000_000)
            .unwrap_err()
            .contains("не подтверждён"));
    }

    #[test]
    fn runtime_context_size_accepts_only_supported_presets() {
        for tokens in RUNTIME_CONTEXT_OPTIONS {
            assert!(validate_runtime_context_tokens(tokens).is_ok());
        }
        assert!(validate_runtime_context_tokens(262_144).is_ok());
        assert!(validate_runtime_context_tokens(1_000_000).is_ok());
        assert!(validate_runtime_context_tokens(9506).is_err());
        assert!(validate_runtime_context_tokens(0).is_err());
    }

    #[tokio::test]
    async fn api_token_is_stable_across_app_restarts() {
        let data_dir = tempfile::tempdir().expect("create temporary data directory");
        let first_storage = Storage::new(data_dir.path().to_path_buf())
            .await
            .expect("initialize first storage");
        let first_token = load_or_create_api_token(&first_storage)
            .await
            .expect("create API token")
            .token()
            .to_string();
        first_storage.close().await;

        let second_storage = Storage::new(data_dir.path().to_path_buf())
            .await
            .expect("reopen storage");
        let second_token = load_or_create_api_token(&second_storage)
            .await
            .expect("load API token");

        assert_eq!(first_token, second_token.token());
        assert!(second_token.verify(&first_token));
    }

    #[test]
    fn identifies_multimodal_projector_files_without_hiding_main_models() {
        assert!(is_multimodal_projector(Path::new(
            "mmproj-GLM-4.6V-Flash-Q8_0.gguf"
        )));
        assert!(!is_multimodal_projector(Path::new(
            "GLM-4.6V-Flash-Q4_K_M.gguf"
        )));
    }

    #[test]
    fn extracts_embedded_runtime_dependencies_only_after_hash_validation() {
        let data_dir = tempfile::tempdir().expect("create temporary data directory");
        let bytes = b"runtime dependency";
        let hash = format!("{:x}", Sha256::digest(bytes));

        let path = extract_runtime_dependency(data_dir.path(), "sample.dll", bytes, &hash).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(
            extract_runtime_dependency(data_dir.path(), "sample.dll", bytes, &hash).unwrap(),
            path
        );
        std::fs::write(&path, b"corrupted dependency").unwrap();
        extract_runtime_dependency(data_dir.path(), "sample.dll", bytes, &hash).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(extract_runtime_dependency(data_dir.path(), "bad.dll", bytes, "invalid").is_err());
        assert!(!data_dir.path().join("runtime").join("bad.dll").exists());
    }

    #[test]
    #[cfg(windows)]
    fn bundled_cuda_manifest_matches_every_embedded_dependency() {
        let manifest: RuntimeManifest =
            serde_json::from_str(RUNTIME_MANIFEST).expect("parse bundled runtime manifest");
        assert_eq!(manifest.cuda_dependencies.len(), 6);
        for dependency in &manifest.cuda_dependencies {
            let bytes = embedded_cuda_dependency(&dependency.filename)
                .unwrap_or_else(|error| panic!("{error}"));
            let hash = format!("{:x}", Sha256::digest(bytes));
            assert_eq!(hash, dependency.sha256, "{}", dependency.filename);
        }
    }

    #[test]
    fn model_scanning_only_includes_gguf_files_and_keeps_stable_ids() {
        let directory = tempfile::tempdir().unwrap();
        let model_path = directory.path().join("model.gguf");
        let other_path = directory.path().join("weights.bin");
        std::fs::write(&model_path, b"not a valid model, only a scan fixture").unwrap();
        std::fs::write(&other_path, b"ignored").unwrap();

        let folders = vec![directory.path().to_string_lossy().to_string()];
        let (first, roots) = scan_model_folders(&folders).unwrap();
        let (second, _) = scan_model_folders(&folders).unwrap();

        assert_eq!(roots.len(), 1);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].display_name, "model.gguf");
        assert_eq!(first[0].id, second[0].id);
        assert_eq!(
            first[0].size_bytes,
            std::fs::metadata(&model_path).unwrap().len()
        );
        assert_eq!(first[0].modified_unix_nanos, second[0].modified_unix_nanos);
        assert!(!first[0].supports_chat);
        assert!(!first[0].supports_streaming);
    }

    #[test]
    fn model_scan_lists_strata_pack_and_skips_its_sidecars() {
        let directory = tempfile::tempdir().unwrap();
        let main = directory
            .path()
            .join("Swift-Qwen4-35B-A3B-Compact-v3-Multilingual-Fix.strata");
        std::fs::write(&main, b"pack fixture").unwrap();
        std::fs::write(
            directory.path().join("Qwen4-35B-A3B-MTP.strata"),
            b"draft fixture",
        )
        .unwrap();
        std::fs::write(
            directory.path().join("Qwen4-35B-A3B-Vision.strata"),
            b"vision fixture",
        )
        .unwrap();
        std::fs::write(
            directory.path().join("Qwen4-35B-A3B-PLE-Q4.gguf"),
            b"ple fixture",
        )
        .unwrap();
        std::fs::write(
            directory.path().join("Qwen4-35B-A3B-PLE-Q8_0.gguf"),
            b"ple fixture",
        )
        .unwrap();

        let folders = vec![directory.path().to_string_lossy().to_string()];
        let (models, _) = scan_model_folders(&folders).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(
            models[0].display_name,
            "Swift-Qwen4-35B-A3B-Compact-v3-Multilingual-Fix.strata"
        );
        assert!(strata::is_strata_path(&models[0].file_path));
    }

    #[test]
    fn model_scan_does_not_read_large_model_contents() {
        let directory = tempfile::tempdir().unwrap();
        let model_path = directory.path().join("large-model.gguf");
        let file = std::fs::File::create(&model_path).unwrap();
        file.set_len(1024 * 1024 * 1024).unwrap();

        let folders = vec![directory.path().to_string_lossy().to_string()];
        let (models, _) = scan_model_folders(&folders).unwrap();

        assert_eq!(models.len(), 1);
        assert_eq!(models[0].size_bytes, 1024 * 1024 * 1024);
    }

    #[test]
    fn embedded_runtime_is_extracted_and_reused_after_hash_verification() {
        let directory = tempfile::tempdir().unwrap();

        let first = AppState::extract_embedded_runtime(directory.path()).unwrap();
        let second = AppState::extract_embedded_runtime(directory.path()).unwrap();

        assert_eq!(first, second);
        std::fs::write(&first, b"corrupted runtime").unwrap();
        let repaired = AppState::extract_embedded_runtime(directory.path()).unwrap();
        assert_eq!(repaired, first);
        assert_eq!(
            hash_file(&repaired).unwrap(),
            serde_json::from_str::<RuntimeManifest>(RUNTIME_MANIFEST)
                .unwrap()
                .sha256
        );
    }

    #[test]
    fn embedded_vulkan_runtime_is_extracted_and_verified() {
        let directory = tempfile::tempdir().unwrap();
        let manifest: RuntimeManifest = serde_json::from_str(RUNTIME_MANIFEST).unwrap();
        let path = AppState::extract_embedded_runtime_for_backend(
            directory.path(),
            RuntimeBackend::Vulkan,
        )
        .unwrap();

        assert!(path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("vulkan"));
        assert_eq!(hash_file(&path).unwrap(), manifest.vulkan_sha256.unwrap());
    }

    #[tokio::test]
    #[ignore = "requires FLUXAIBOT_E2E_MODEL_DIR and a working GPU backend"]
    async fn gpu_backend_starts_a_model_and_completes_chat() {
        let model_dir = std::env::var_os("FLUXAIBOT_E2E_MODEL_DIR")
            .expect("Set FLUXAIBOT_E2E_MODEL_DIR to a folder containing a small GGUF model");
        let folder = PathBuf::from(model_dir);
        let folder_arg = folder.to_string_lossy().to_string();
        let (models, roots) = scan_model_folders(&[folder_arg]).unwrap();
        let model = models
            .first()
            .expect("The configured folder must contain a launchable GGUF model")
            .clone();
        let state = AppState::new().await.unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", RUNTIME_PORT))
            .expect("The default model runtime port must be available");
        drop(listener);
        if let Some(context_tokens) = std::env::var("FLUXAIBOT_E2E_CONTEXT")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
        {
            state
                .set_runtime_context_tokens(context_tokens)
                .await
                .expect("The configured E2E context must be supported");
        }
        *state.model_roots.write().await = roots;
        *state.discovered_models.write().await = models;

        if let Err(error) = state.start_runtime(&model.id).await {
            let cleanup = state.stop_runtime().await;
            panic!("GPU runtime failed to start: {error}; cleanup: {cleanup:?}");
        }
        let backend = *state.runtime_backend.read().await;
        let device = state.compute_device.read().await.clone();
        let status = state.get_status().await.unwrap();
        let response = async {
            let response = tokio::time::timeout(
                Duration::from_secs(120),
                state
                    .http_client
                    .post(format!(
                        "http://127.0.0.1:{}/v1/chat/completions",
                        state.runtime_port
                    ))
                    .bearer_auth(state.token.token())
                    .json(&json!({
                        "model": model.id,
                        "messages": [{"role": "user", "content": "Reply exactly GPU_E2E_OK"}],
                        "max_tokens": 64,
                        "temperature": 0.0,
                        "stream": false,
                    }))
                    .send(),
            )
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
            let status = response.status();
            let body = response.text().await.map_err(|error| error.to_string())?;
            if !status.is_success() {
                return Err(format!("Runtime chat returned {status}: {body}"));
            }
            let payload: serde_json::Value =
                serde_json::from_str(&body).map_err(|error| error.to_string())?;
            let message = &payload["choices"][0]["message"];
            let content = message["content"].as_str().unwrap_or_default().trim();
            let reasoning = message["reasoning_content"]
                .as_str()
                .unwrap_or_default()
                .trim();
            (!content.is_empty() || !reasoning.is_empty())
                .then(|| content.to_string())
                .ok_or_else(|| "Runtime returned neither content nor reasoning_content".to_string())
        }
        .await;
        let stop_result = state.stop_runtime().await;
        assert!(
            stop_result.is_ok(),
            "Failed to stop GPU runtime: {stop_result:?}"
        );
        assert!(
            matches!(backend, Some(RuntimeBackend::Cuda | RuntimeBackend::Vulkan)),
            "Expected a GPU backend, got {backend:?}"
        );
        assert!(device.is_some(), "The selected GPU device was not reported");
        assert_eq!(
            status["runtime_backend"].as_str(),
            backend.map(RuntimeBackend::as_str)
        );
        assert!(
            status["runtime_effective_context_tokens"]
                .as_u64()
                .is_some_and(|tokens| tokens > 0),
            "The runtime did not report its effective context: {status}"
        );
        if std::env::var("FLUXAIBOT_E2E_CONTEXT").ok().as_deref() == Some("262144") {
            assert_eq!(status["runtime_effective_kv_cache"], "q8_0");
            assert_eq!(status["runtime_load_mode"], "none");
        }
        assert!(response.is_ok(), "GPU chat inference failed: {response:?}");
    }

    #[test]
    fn starting_the_active_model_again_is_idempotent() {
        assert!(
            runtime_start_is_idempotent(RuntimeState::Ready, Some("model-a"), "model-a").unwrap()
        );
    }

    #[test]
    fn starting_another_model_while_runtime_is_ready_returns_actionable_error() {
        let error = runtime_start_is_idempotent(RuntimeState::Ready, Some("model-a"), "model-b")
            .unwrap_err();
        assert!(error.contains("Stop it before starting another model"));
    }

    #[test]
    fn unsupported_gguf_tensor_dimensions_are_backend_independent() {
        let diagnostics = vec![
            "gguf_init_from_reader: tensor 'model.visual.patch_embed.proj.weight' has invalid number of dimensions: 5 > 4"
                .to_string(),
        ];
        assert!(has_unsupported_gguf_tensor_dimensions(&diagnostics));

        let error =
            format_runtime_startup_failure("llama-server exited before readiness", &diagnostics);
        assert!(error.contains("не поддерживается встроенным llama.cpp"));
        assert!(error.contains("5 > 4"));
    }

    #[test]
    fn memory_pressure_retries_with_smaller_context_without_changing_user_preference() {
        assert_eq!(
            runtime_context_attempts(200000),
            vec![200000, 131072, 65536, 32768, 8192, 4096, 2048]
        );
        assert_eq!(
            runtime_context_attempts(262_144),
            vec![262_144, 200000, 131072, 65536, 32768, 8192, 4096, 2048]
        );
        assert_eq!(runtime_context_attempts(8192), vec![8192, 4096, 2048]);
        assert_eq!(runtime_context_attempts(4096), vec![4096, 2048]);
    }

    #[test]
    fn automatic_kv_cache_uses_quantization_only_for_long_contexts() {
        assert_eq!(resolve_kv_cache(KvCacheMode::Auto, 8192), KvCacheMode::F16);
        assert_eq!(
            resolve_kv_cache(KvCacheMode::Auto, 65_536),
            KvCacheMode::Q8_0
        );
        assert_eq!(
            resolve_kv_cache(KvCacheMode::Auto, 262_144),
            KvCacheMode::Q8_0
        );
        assert_eq!(
            resolve_kv_cache(KvCacheMode::Auto, 1_000_000),
            KvCacheMode::Q4_0
        );
        assert_eq!(
            resolve_kv_cache(KvCacheMode::F16, 262_144),
            KvCacheMode::F16
        );
        assert_eq!(resolve_kv_cache(KvCacheMode::Q4_0, 8192), KvCacheMode::Q4_0);
    }

    #[test]
    fn launch_attempts_trade_kv_precision_before_shrinking_the_context() {
        let attempts = runtime_launch_attempts(262_144, KvCacheMode::Auto, LoadMode::None);
        assert_eq!(
            attempts,
            vec![
                RuntimeLaunchAttempt {
                    context_tokens: 262_144,
                    kv_cache: KvCacheMode::Q8_0,
                    load_mode: LoadMode::None,
                },
                RuntimeLaunchAttempt {
                    context_tokens: 262_144,
                    kv_cache: KvCacheMode::Q4_0,
                    load_mode: LoadMode::None,
                },
                RuntimeLaunchAttempt {
                    context_tokens: 200_000,
                    kv_cache: KvCacheMode::Q8_0,
                    load_mode: LoadMode::None,
                },
                RuntimeLaunchAttempt {
                    context_tokens: 131_072,
                    kv_cache: KvCacheMode::Q8_0,
                    load_mode: LoadMode::None,
                },
                RuntimeLaunchAttempt {
                    context_tokens: 65_536,
                    kv_cache: KvCacheMode::Q8_0,
                    load_mode: LoadMode::None,
                },
                RuntimeLaunchAttempt {
                    context_tokens: 32_768,
                    kv_cache: KvCacheMode::Q8_0,
                    load_mode: LoadMode::None,
                },
            ]
        );
        assert_eq!(
            runtime_launch_attempts(8192, KvCacheMode::F16, LoadMode::None),
            vec![
                RuntimeLaunchAttempt {
                    context_tokens: 8192,
                    kv_cache: KvCacheMode::F16,
                    load_mode: LoadMode::None,
                },
                RuntimeLaunchAttempt {
                    context_tokens: 8192,
                    kv_cache: KvCacheMode::Q8_0,
                    load_mode: LoadMode::None,
                },
                RuntimeLaunchAttempt {
                    context_tokens: 4096,
                    kv_cache: KvCacheMode::F16,
                    load_mode: LoadMode::None,
                },
                RuntimeLaunchAttempt {
                    context_tokens: 2048,
                    kv_cache: KvCacheMode::F16,
                    load_mode: LoadMode::None,
                },
            ]
        );
    }

    #[test]
    fn load_mode_avoids_ssd_pressure_without_sacrificing_short_context_speed() {
        let gib = 1024 * 1024 * 1024;
        // A small model with plenty of headroom and a short context keeps mmap,
        // which measured faster and does not need disk reads after the load.
        assert_eq!(choose_load_mode(8 * gib, 32 * gib, 8192), LoadMode::Mmap);
        // Long contexts use direct loading to avoid page-cache eviction.
        assert_eq!(choose_load_mode(8 * gib, 32 * gib, 262_144), LoadMode::None);
        // A tight 64k run also avoids mmap so the KV cache cannot evict weights.
        assert_eq!(choose_load_mode(24 * gib, 32 * gib, 65_536), LoadMode::None);
        // A model that cannot fit comfortably can only be attempted with mmap.
        assert_eq!(choose_load_mode(29 * gib, 32 * gib, 8192), LoadMode::Mmap);
        assert_eq!(choose_load_mode(1, 0, 8192), LoadMode::Mmap);
        assert!(!model_exceeds_memory_budget(8 * gib, 32 * gib));
        assert!(model_exceeds_memory_budget(29 * gib, 32 * gib));
        assert!(model_exceeds_memory_budget(1, 0));
    }

    #[test]
    fn model_memory_estimate_is_conservative_and_uses_largest_single_gpu() {
        let devices = vec![
            ComputeDevice {
                backend: RuntimeBackend::Cuda,
                name: "GPU A".to_string(),
                total_memory_bytes: Some(12),
                free_memory_bytes: Some(8),
            },
            ComputeDevice {
                backend: RuntimeBackend::Vulkan,
                name: "GPU B".to_string(),
                total_memory_bytes: Some(16),
                free_memory_bytes: Some(10),
            },
        ];
        assert_eq!(combined_available_model_memory(100, &devices), 110);
    }

    #[test]
    fn detects_cpu_and_gpu_memory_allocation_failures() {
        let cpu_diagnostics = vec![
            "ggml_backend_cpu_buffer_type_alloc_buffer: failed to allocate buffer of size 26239565824"
                .to_string(),
            "llama_init_from_model: failed to allocate buffer for kv cache".to_string(),
        ];
        assert!(has_memory_allocation_failure("", &cpu_diagnostics));

        let gpu_diagnostics = vec![
            "ggml_vulkan: Device memory allocation failed.".to_string(),
            "ggml_vulkan: vk::Device::allocateMemory: ErrorOutOfDeviceMemory".to_string(),
        ];
        assert!(has_memory_allocation_failure("", &gpu_diagnostics));
        assert!(!has_memory_allocation_failure(
            "llama-server exited before readiness",
            &["error loading Vulkan backend".to_string()]
        ));
    }

    #[test]
    fn unrelated_startup_errors_remain_eligible_for_backend_fallback() {
        let diagnostics = vec!["error loading Vulkan backend".to_string()];
        assert!(!has_unsupported_gguf_tensor_dimensions(&diagnostics));
        assert_eq!(
            format_runtime_startup_failure("llama-server exited before readiness", &diagnostics),
            "llama-server exited before readiness\nRuntime startup diagnostics:\nerror loading Vulkan backend"
        );
    }

    #[test]
    fn runtime_args_include_context_kv_security_and_gpu_flags() {
        let args = build_runtime_args(
            Path::new("model.gguf"),
            "local-test",
            12346,
            262_144,
            KvCacheMode::Q8_0,
            LoadMode::None,
            RuntimeBackend::Vulkan,
            "secret-token",
            None,
            &[],
        )
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
        let joined = args.join(" ");

        assert!(joined.contains("--ctx-size 262144"));
        assert!(joined.contains("--cache-type-k q8_0"));
        assert!(joined.contains("--cache-type-v q8_0"));
        assert!(joined.contains("--flash-attn on"));
        assert!(joined.contains("--api-key secret-token"));
        assert!(joined.contains("--no-webui"));
        assert!(joined.contains("--no-slots"));
        assert!(joined.contains("--gpu-layers auto"));
        assert!(joined.contains("--fit on"));
        assert!(joined.contains("--load-mode none"));
        assert!(!joined.contains("--lazy-mode"));
        assert!(!joined.contains("--no-repack"));

        let cpu_args = build_runtime_args(
            Path::new("model.gguf"),
            "local-test",
            12346,
            8192,
            KvCacheMode::F16,
            LoadMode::None,
            RuntimeBackend::Cpu,
            "secret-token",
            None,
            &[],
        )
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
        assert!(cpu_args.contains("--no-repack"));
        assert!(!cpu_args.contains("--cache-type-k"));
        assert!(!cpu_args.contains("--gpu-layers"));

        let mmap_args = build_runtime_args(
            Path::new("model.gguf"),
            "local-test",
            12346,
            65536,
            KvCacheMode::Q8_0,
            LoadMode::Mmap,
            RuntimeBackend::Vulkan,
            "secret-token",
            None,
            &[],
        )
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
        assert!(mmap_args.contains("--load-mode mmap"));
        assert!(mmap_args.contains("--lazy-mode on"));
    }

    #[test]
    fn qwen4_runtime_args_enable_mtp_lora_and_recommended_sampling() {
        let adapter = PathBuf::from("adapter.gguf");
        let args = build_runtime_args(
            Path::new("model.gguf"),
            "local-test",
            12346,
            65_536,
            KvCacheMode::Q8_0,
            LoadMode::Mmap,
            RuntimeBackend::Vulkan,
            "secret-token",
            Some("qwen4exp"),
            std::slice::from_ref(&adapter),
        )
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");

        assert!(args.contains("--spec-type draft-mtp"));
        assert!(args.contains("--spec-draft-n-max 2"));
        assert!(args.contains("--reasoning-effort low"));
        assert!(args.contains("--lora adapter.gguf"));
        assert!(args.contains("--temp 1.0"));
        assert!(args.contains("--top-p 0.95"));
        assert!(args.contains("--top-k 20"));
        assert!(args.contains("--min-p 0.0"));

        let plain = build_runtime_args(
            Path::new("model.gguf"),
            "local-test",
            12346,
            8192,
            KvCacheMode::F16,
            LoadMode::None,
            RuntimeBackend::Vulkan,
            "secret-token",
            Some("qwen3"),
            &[],
        )
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
        assert!(!plain.contains("--spec-type"));
        assert!(!plain.contains("--reasoning-effort"));
        assert!(!plain.contains("--lora"));
    }

    #[test]
    fn detects_unsupported_model_architectures() {
        assert!(has_unsupported_model_architecture(
            "llama-server exited before readiness",
            &["llama_model_load: error loading model: unknown model architecture: 'inkling2_loop'".to_string()]
        ));
        let formatted = format_runtime_startup_failure(
            "llama-server exited before readiness",
            &["unknown model architecture: 'inkling2_loop'".to_string()],
        );
        assert!(formatted.contains("Архитектура модели не поддерживается"));
        assert!(formatted.contains("попробует остальные backend-ы"));
    }

    #[test]
    fn detects_flash_attention_failures_for_kv_cache_fallback() {
        assert!(has_flash_attention_failure(
            "llama-server exited before readiness",
            &["failed to initialize Flash Attention: unsupported cache type".to_string()]
        ));
        assert!(!has_flash_attention_failure(
            "failed to allocate buffer for kv cache",
            &["llama_init_from_model: failed to allocate buffer for kv cache".to_string()]
        ));
    }

    #[test]
    fn model_scan_returns_errors_for_invalid_roots() {
        let folders = vec![r"Z:\missing-model-folder".to_string()];
        assert!(scan_model_folders(&folders).is_err());
    }
}
