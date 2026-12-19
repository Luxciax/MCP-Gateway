use gateway_api::{IpcRequest, IpcResponse, NAMED_PIPE_PATH, pipe};
use gateway_core::new_prefixed_id;
use serde::Serialize;
use serde_json::Value;
use tauri::{
    Manager, State, WindowEvent,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tokio::sync::RwLock;

struct DesktopState {
    pipe_name: RwLock<String>,
}

#[derive(Debug, Clone, Serialize)]
struct DesktopMeta {
    app_version: String,
    pipe_name: String,
    platform: String,
}

#[tauri::command]
async fn get_desktop_meta(state: State<'_, DesktopState>) -> Result<DesktopMeta, String> {
    let pipe_name = state.pipe_name.read().await.clone();
    Ok(DesktopMeta {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        pipe_name,
        platform: std::env::consts::OS.to_string(),
    })
}

#[tauri::command]
async fn set_pipe_name(
    state: State<'_, DesktopState>,
    pipe_name: String,
) -> Result<DesktopMeta, String> {
    pipe::local(&pipe_name).map_err(|_| "管道名称无效，必须为本机 \\\\.\\pipe\\<name> 格式".to_string())?;
    {
        let mut guard = state.pipe_name.write().await;
        *guard = pipe_name.clone();
    }
    Ok(DesktopMeta {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        pipe_name,
        platform: std::env::consts::OS.to_string(),
    })
}

#[tauri::command]
async fn gateway_rpc(
    state: State<'_, DesktopState>,
    method: String,
    params: Value,
) -> Result<IpcResponse, String> {
    let pipe_name = state.pipe_name.read().await.clone();
    let req = IpcRequest {
        jsonrpc: "2.0".to_string(),
        id: new_prefixed_id("ui"),
        method,
        params,
    };
    pipe::call(&pipe_name, &req)
        .await
        .map_err(|e| format!("PIPE_UNAVAILABLE: {e}"))
}

fn reveal_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn run() {
    let default_pipe = std::env::var("MCP_GATEWAY_PIPE").unwrap_or_else(|_| NAMED_PIPE_PATH.to_string());

    tauri::Builder::default()
        .manage(DesktopState {
            pipe_name: RwLock::new(default_pipe),
        })
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            reveal_main_window(app);
        }))
        .setup(|app| {
            let open_item = MenuItem::with_id(app, "open", "打开控制面板", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(
                app,
                "quit",
                "退出桌面界面（后台服务保持运行）",
                true,
                None::<&str>,
            )?;
            let menu = Menu::with_items(app, &[&open_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("MCP Gateway 控制中心（后台独立运行）")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => reveal_main_window(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        reveal_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            tray_builder.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Hide to system tray; never stop background gatewayd.exe.
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_desktop_meta,
            set_pipe_name,
            gateway_rpc
        ])
        .run(tauri::generate_context!())
        .expect("error while running MCP Gateway desktop application");
}
