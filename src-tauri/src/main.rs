#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! FluxAiBot — main entry point for the Tauri desktop shell.

use std::sync::Arc;
use std::time::Duration;
use tauri::{
    menu::{Menu, MenuItem},
    Manager, WebviewUrl, WebviewWindowBuilder,
};

#[tauri::command]
async fn get_status(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<serde_json::Value, String> {
    state.get_status().await
}

#[tauri::command]
async fn get_api_token(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<String, String> {
    Ok(state.api_token().to_string())
}

#[tauri::command]
async fn get_gateway_models(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<serde_json::Value, String> {
    let gateway = local_ai_hub_lib::gateway::GatewayState::from_app(state.inner());
    let models = local_ai_hub_lib::gateway::model_catalog(&gateway).await?;
    Ok(serde_json::json!({"data": models}))
}

#[tauri::command]
async fn discover_integrations(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<serde_json::Value, String> {
    state.discover_integrations().await
}

#[tauri::command]
async fn get_lm_studio_status(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<serde_json::Value, String> {
    state.get_lm_studio_status().await
}

#[tauri::command]
async fn load_lm_studio_model(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    model_key: String,
) -> Result<serde_json::Value, String> {
    state.load_lm_studio_model(&model_key).await
}

#[tauri::command]
async fn unload_lm_studio_model(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    model_key: String,
) -> Result<(), String> {
    state.unload_lm_studio_model(&model_key).await
}

#[tauri::command]
async fn get_capabilities(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<serde_json::Value, String> {
    state.get_capabilities().await
}

#[tauri::command]
async fn start_runtime(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    model_id: String,
) -> Result<serde_json::Value, String> {
    state.start_runtime(&model_id).await
}

#[tauri::command]
async fn set_runtime_context_tokens(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    tokens: u32,
) -> Result<(), String> {
    state.set_runtime_context_tokens(tokens).await
}

#[tauri::command]
async fn set_runtime_kv_cache(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    mode: String,
) -> Result<(), String> {
    let mode = local_ai_hub_lib::runtime::KvCacheMode::parse(&mode)
        .ok_or_else(|| format!("Unsupported KV-cache mode: {mode}"))?;
    state.set_runtime_kv_cache(mode).await
}

#[tauri::command]
async fn stop_runtime(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<serde_json::Value, String> {
    state.stop_runtime().await
}

#[tauri::command]
async fn get_media_status(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<serde_json::Value, String> {
    let running = state.media_server_running().await?;
    Ok(serde_json::json!({
        "running": running,
        "url": "http://127.0.0.1:12347",
        "error": state.media_error.read().await.clone(),
    }))
}

#[tauri::command]
async fn open_media_studio(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    locale: Option<String>,
) -> Result<String, String> {
    let base_url = state.ensure_media_server().await?;
    let locale = locale
        .filter(|value| {
            matches!(
                value.as_str(),
                "en" | "ru" | "uk" | "es" | "zh" | "de" | "fr" | "pt" | "ja" | "ar"
            )
        })
        .unwrap_or_else(|| "en".to_string());
    let url = format!("{base_url}/?lang={locale}");
    if let Some(window) = app.get_webview_window("media") {
        window.show().map_err(|error| error.to_string())?;
        window.set_focus().map_err(|error| error.to_string())?;
        return Ok(url);
    }
    let parsed: url::Url = url
        .parse()
        .map_err(|error| format!("Invalid media server URL: {error}"))?;
    WebviewWindowBuilder::new(&app, "media", WebviewUrl::External(parsed))
        .title("FluxAiBot Video Studio")
        .inner_size(1280.0, 860.0)
        .min_inner_size(900.0, 600.0)
        .build()
        .map_err(|error| format!("Could not open the Video Studio window: {error}"))?;
    Ok(url)
}

#[tauri::command]
async fn stop_media_studio(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<(), String> {
    state.stop_media_server().await
}

#[tauri::command]
async fn scan_models(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    folders: Vec<String>,
) -> Result<serde_json::Value, String> {
    state.scan_models(&folders).await
}

#[tauri::command]
async fn search_huggingface_models(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    query: String,
    max_size_gb: Option<u64>,
) -> Result<local_ai_hub_lib::model_hub::HubSearchResult, String> {
    state.search_huggingface_models(&query, max_size_gb).await
}

#[tauri::command]
async fn start_huggingface_download(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
    repo_id: String,
    revision: String,
    files: Vec<String>,
) -> Result<(), String> {
    state
        .inner()
        .start_huggingface_download(repo_id, revision, files)
        .await
}

#[tauri::command]
async fn get_huggingface_download_progress(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<local_ai_hub_lib::model_hub::DownloadProgress, String> {
    Ok(state.get_huggingface_download_progress().await)
}

#[tauri::command]
async fn cancel_huggingface_download(
    state: tauri::State<'_, Arc<local_ai_hub_lib::app_state::AppState>>,
) -> Result<(), String> {
    state.cancel_huggingface_download().await
}

#[tauri::command]
async fn toggle_window(app_handle: tauri::AppHandle) -> Result<(), String> {
    let window = app_handle
        .get_webview_window("main")
        .ok_or_else(|| "Main window is unavailable".to_string())?;
    if window
        .is_visible()
        .map_err(|e| format!("Failed to inspect main window: {e}"))?
    {
        window
            .hide()
            .map_err(|e| format!("Failed to hide main window: {e}"))
    } else {
        window
            .show()
            .and_then(|_| window.set_focus())
            .map_err(|e| format!("Failed to show main window: {e}"))
    }
}

#[tauri::command]
async fn open_folder_dialog(app: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;

    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |folder| {
        let _ = sender.send(folder.map(|path| path.to_string()));
    });
    receiver
        .await
        .map_err(|e| format!("Folder picker did not return a result: {e}"))
}

fn main() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .setup(move |app| {
            let state = tauri::async_runtime::block_on(async {
                local_ai_hub_lib::app_state::AppState::new().await
            })
            .map_err(|e| format!("Failed to initialize app state: {e}"))?;
            app.manage(state.clone());

            let gateway_router = local_ai_hub_lib::gateway::build_router(Arc::new(
                local_ai_hub_lib::gateway::GatewayState::from_app(&state),
            ));
            match std::net::TcpListener::bind(("127.0.0.1", state.gateway_port)) {
                Ok(listener) => {
                    listener
                        .set_nonblocking(true)
                        .map_err(|e| format!("Failed to configure local API listener: {e}"))?;
                    let (ready_sender, ready_receiver) =
                        std::sync::mpsc::sync_channel::<Result<(), String>>(1);
                    let gateway_app = state.clone();
                    let spawn_result = std::thread::Builder::new()
                        .name("fluxaibot-gateway".to_string())
                        .spawn(move || {
                            let runtime = match tokio::runtime::Builder::new_multi_thread()
                                .enable_all()
                                .build()
                            {
                                Ok(runtime) => runtime,
                                Err(error) => {
                                    let _ = ready_sender.send(Err(format!(
                                        "Failed to create gateway runtime: {error}"
                                    )));
                                    return;
                                }
                            };
                            let listener = match runtime
                                .block_on(async { tokio::net::TcpListener::from_std(listener) })
                            {
                                Ok(listener) => listener,
                                Err(error) => {
                                    let _ = ready_sender.send(Err(format!(
                                        "Failed to start local API listener: {error}"
                                    )));
                                    return;
                                }
                            };
                            let _ = ready_sender.send(Ok(()));
                            runtime.block_on(async move {
                                if let Err(error) = axum::serve(listener, gateway_router).await {
                                    eprintln!("Local API gateway stopped: {error}");
                                    gateway_app
                                        .set_gateway_status(
                                            false,
                                            Some(
                                                "The local API gateway stopped unexpectedly"
                                                    .to_string(),
                                            ),
                                        )
                                        .await;
                                }
                            });
                        });

                    if let Err(error) = spawn_result {
                        tauri::async_runtime::block_on(state.set_gateway_status(
                            false,
                            Some(format!("Failed to start local API gateway: {error}")),
                        ));
                    } else {
                        match ready_receiver.recv_timeout(Duration::from_secs(5)) {
                            Ok(Ok(())) => {
                                tauri::async_runtime::block_on(state.set_gateway_status(true, None))
                            }
                            Ok(Err(error)) => tauri::async_runtime::block_on(
                                state.set_gateway_status(false, Some(error)),
                            ),
                            Err(error) => tauri::async_runtime::block_on(state.set_gateway_status(
                                false,
                                Some(format!("Local API gateway startup timed out: {error}")),
                            )),
                        }
                    }
                }
                Err(error) => {
                    tauri::async_runtime::block_on(state.set_gateway_status(
                        false,
                        Some(format!(
                            "Cannot bind the local API gateway to 127.0.0.1:{}: {error}",
                            state.gateway_port
                        )),
                    ));
                }
            }

            let tauri_url = tauri::WebviewUrl::App("index.html".into());
            let window = tauri::WebviewWindowBuilder::new(app, "main", tauri_url)
                .title("FluxAiBot")
                .inner_size(1280.0, 860.0)
                .min_inner_size(960.0, 640.0)
                .resizable(true)
                .decorations(true)
                .visible(true)
                .build()
                .map_err(|e| format!("Failed to create main window: {e}"))?;
            app.manage(window);

            let show_item = MenuItem::new(app, "show", true, Option::<&str>::None)?;
            let quit_item = MenuItem::new(app, "quit", true, Option::<&str>::None)?;
            let tray_menu = Menu::new(app.handle())?;
            tray_menu.append_items(&[&show_item, &quit_item])?;
            let icon = app
                .default_window_icon()
                .ok_or_else(|| "Default application icon is unavailable".to_string())?
                .clone();
            let _tray = tauri::tray::TrayIconBuilder::new()
                .icon(icon)
                .menu(&tray_menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            let supervisor = state.clone();
            tauri::async_runtime::spawn(async move {
                supervisor.run_supervisor().await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            get_api_token,
            get_gateway_models,
            discover_integrations,
            get_lm_studio_status,
            load_lm_studio_model,
            unload_lm_studio_model,
            get_capabilities,
            start_runtime,
            set_runtime_context_tokens,
            set_runtime_kv_cache,
            stop_runtime,
            get_media_status,
            open_media_studio,
            stop_media_studio,
            scan_models,
            search_huggingface_models,
            start_huggingface_download,
            get_huggingface_download_progress,
            cancel_huggingface_download,
            toggle_window,
            open_folder_dialog,
        ]);

    let application = builder
        .build(tauri::generate_context!())
        .unwrap_or_else(|error| {
            eprintln!("FluxAiBot failed to initialize: {error}");
            std::process::exit(1);
        });
    application.run(|app_handle, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            let state = app_handle.state::<Arc<local_ai_hub_lib::app_state::AppState>>();
            tauri::async_runtime::block_on(state.shutdown());
        }
    });
}
