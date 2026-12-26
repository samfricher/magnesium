#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::sync::Arc;

use mg_core::agent::AgentEvent;
use mg_core::claude::ClaudeCode;
use mg_core::commands::{self, Out};
use mg_core::{files, Manager, Store};
use serde::Serialize;
use tauri::ipc::{Invoke, InvokeBody, InvokeResponseBody};
use tauri::{Emitter, Manager as _, WindowEvent};

mod menu;
mod visual;
mod webkit;
mod window;

#[cfg(target_os = "macos")]
mod drive;
#[cfg(target_os = "macos")]
mod share;
#[cfg(target_os = "macos")]
mod still;

#[cfg(not(target_os = "macos"))]
mod share {
    #[tauri::command]
    pub fn share_file() -> Result<(), &'static str> {
        Err("Sharing is on the Mac only.")
    }
}

fn plain<T, E: std::fmt::Display>(result: Result<T, E>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn initial_folder() -> Option<String> {
    std::env::args()
        .skip(1)
        .find(|arg| !arg.starts_with('-') && Path::new(arg).is_dir())
}

#[tauri::command]
fn close_window(window: tauri::Window) {
    let _ = window.close();
}

#[derive(Serialize)]
struct About {
    version: String,
    commit: Option<&'static str>,
}

#[tauri::command]
fn about(app: tauri::AppHandle) -> About {
    About {
        version: app.package_info().version.to_string(),
        commit: option_env!("MAGNESIUM_BUILD_COMMIT"),
    }
}

#[tauri::command(async)]
fn open_url(url: String) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err("Only web links can be opened.".into());
    }
    files::hand_to_system(url.as_ref())
}

fn native() -> impl Fn(Invoke) -> bool {
    tauri::generate_handler![
        initial_folder,
        close_window,
        about,
        open_url,
        menu::set_menu,
        window::first_frame,
        window::show_window,
        webkit::visual_memory,
        share::share_file,
    ]
}

fn answer(invoke: Invoke) -> bool {
    let Some(handler) = commands::find(invoke.message.command()) else {
        return native()(invoke);
    };
    let Invoke {
        message, resolver, ..
    } = invoke;
    resolver.respond_async_serialized(async move {
        let manager = message.webview_ref().state::<Manager>();
        let said = match message.payload() {
            InvokeBody::Json(args) => handler(&manager, args),
            InvokeBody::Raw(sent) => commands::attach_bytes(&manager, sent),
        };
        match said? {
            Out::Json(text) => Ok(InvokeResponseBody::Json(text)),
            Out::Bytes(bytes) => Ok(InvokeResponseBody::Raw(bytes)),
        }
    });
    true
}

fn main() {
    #[cfg(target_os = "macos")]
    let picture = still::start_reading();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("firstframe", |_context, _request, script| {
            window::hold_first_frame(script)
        })
        .register_uri_scheme_protocol("visual", |_context, request| visual::serve(&request));
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        let _ = webview.reload();
    });
    builder
        .setup(|app| {
            #[cfg(target_os = "macos")]
            drive::start(app);
            mg_core::paths::warm_up();
            let handle = app.handle().clone();
            let manager = Manager::new(
                Arc::new(Store::open()),
                Arc::new(ClaudeCode::default()),
                Arc::new(move |event: AgentEvent| {
                    let _ = handle.emit("agent", event);
                }),
            );
            app.manage(manager);
            let asker = app.handle().clone();
            std::thread::spawn(move || asker.state::<Manager>().ask_models());
            app.manage(menu::MenuBar::new(app.handle())?);
            app.on_menu_event(|app, event| {
                app.state::<menu::MenuBar>()
                    .chosen(app, event.id().as_ref());
            });
            #[cfg(target_os = "macos")]
            window::open(app, picture);
            #[cfg(not(target_os = "macos"))]
            window::open(app);
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::Destroyed) {
                window.state::<Manager>().shut_down();
            }
        })
        .invoke_handler(answer)
        .run(tauri::generate_context!())
        .expect("the window could not start");
}
