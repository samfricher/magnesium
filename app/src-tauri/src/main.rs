#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use mg_core::agent::AgentEvent;
use mg_core::claude::ClaudeCode;
use mg_core::commands::{self, named, Out};
use mg_core::direct::DirectTutor;
use mg_core::{Manager, Store};
use serde::Serialize;
use serde_json::Value;
use tauri::ipc::{Invoke, InvokeBody, InvokeResponseBody};
use tauri::{Emitter, Manager as _, State, WindowEvent};

mod camera;
mod first;
mod glass;
mod harness;
mod menu;
mod occlusion;
mod pacing;
mod reveal;
mod share;
mod still;
mod visual;

const SELFTEST_ENV: &str = "MAGNESIUM_APP_SELFTEST";
const FOLDER_ENV: &str = "MAGNESIUM_APP_FOLDER";

pub(crate) struct Shell {
    manager: Manager,
}

type Reply<T> = Result<T, String>;

fn plain<T, E: std::fmt::Display>(result: Result<T, E>) -> Reply<T> {
    result.map_err(|error| error.to_string())
}

#[tauri::command(async)]
fn initial_folder() -> Option<String> {
    std::env::args()
        .skip(1)
        .chain(std::env::var(FOLDER_ENV).ok())
        .find(|arg| !arg.starts_with('-') && Path::new(arg).is_dir())
}

#[tauri::command]
fn close_window(window: tauri::Window) {
    let _ = window.close();
}

#[tauri::command(async)]
fn set_menu(app: tauri::AppHandle, spec: menu::Spec) -> Reply<()> {
    let bar = app.state::<menu::MenuBar>();
    if bar.spec() == spec {
        return Ok(());
    }
    plain(bar.apply(&app, spec))
}

#[derive(Serialize)]
struct About {
    version: String,
    commit: Option<String>,
}

#[tauri::command]
fn about(app: tauri::AppHandle) -> About {
    About {
        version: app.package_info().version.to_string(),
        commit: option_env!("MAGNESIUM_BUILD_COMMIT")
            .map(str::trim)
            .filter(|commit| !commit.is_empty())
            .map(str::to_owned),
    }
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
fn share_file(
    app: tauri::AppHandle,
    shell: State<'_, Shell>,
    folder: Option<String>,
    path: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Reply<()> {
    let file = plain(shell.manager.shareable_at(named(&folder), &path))?;
    let window = app
        .get_webview_window("main")
        .ok_or("The window is not open.")?;
    share::show(
        &window,
        file,
        share::Anchor {
            x,
            y,
            width,
            height,
        },
    )
}

#[tauri::command(async)]
fn open_url(url: String) -> Reply<()> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err("Only web links can be opened.".into());
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(opener)
        .arg(&url)
        .spawn()
        .map_err(|error| error.to_string())?;
    if cfg!(target_os = "macos") {
        let _ = child.wait();
    } else {
        std::thread::spawn(move || child.wait());
    }
    Ok(())
}

#[tauri::command]
fn selftest() -> bool {
    std::env::var_os(SELFTEST_ENV).is_some_and(|path| !path.is_empty())
}

#[tauri::command(async)]
fn selftest_report(app: tauri::AppHandle, report: Value) {
    if let Some(path) = std::env::var_os(SELFTEST_ENV) {
        let text = serde_json::to_string_pretty(&report).unwrap_or_default();
        let _ = std::fs::write(path, text);
    }
    app.exit(0);
}

fn native() -> impl Fn(Invoke) -> bool {
    tauri::generate_handler![
        initial_folder,
        share_file,
        close_window,
        set_menu,
        about,
        reveal::show_window,
        visual::visual_memory,
        first::first_frame,
        camera::camera_devices,
        camera::take_photo,
        open_url,
        selftest,
        selftest_report,
        glass::glass_state,
        glass::set_glass,
        harness::harness_config,
        harness::harness_quit,
        harness::harness_menu,
        harness::harness_menu_replaced,
        harness::harness_menu_native,
        harness::harness_menu_click,
        harness::harness_press,
        harness::harness_frame,
        camera::harness_camera,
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
        let args = match message.payload() {
            InvokeBody::Json(args) => args,
            InvokeBody::Raw(_) => &Value::Null,
        };
        let shell = message.webview_ref().state::<Shell>();
        match handler(&shell.manager, args)? {
            Out::Json(text) => Ok(InvokeResponseBody::Json(text)),
            Out::Bytes(bytes) => Ok(InvokeResponseBody::Raw(bytes)),
        }
    });
    true
}

fn main() {
    harness::mark_start();
    still::start_reading();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(
            first::SCHEME,
            |_context, _request, responder| first::hold(responder),
        )
        .register_uri_scheme_protocol(visual::SCHEME, |_context, request| visual::serve(&request));
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        let _ = webview.reload();
    });
    builder
        .setup(|app| {
            harness::keep_in_view(app);
            harness::note("setup start");
            mg_core::paths::warm_up();
            let handle = app.handle().clone();
            let store = Arc::new(Store::open());
            let manager = Manager::new(
                Arc::clone(&store),
                Arc::new(ClaudeCode::new()),
                Arc::new(move |event: AgentEvent| {
                    let _ = handle.emit("agent", event);
                }),
            )
            .with_direct(Arc::new(DirectTutor::new()));
            app.manage(Shell { manager });
            let asker = app.handle().clone();
            std::thread::spawn(move || {
                asker.state::<Shell>().manager.ask_models();
            });
            let bar = menu::MenuBar::default();
            bar.apply(app.handle(), menu::Spec::default())?;
            app.manage(bar);
            app.on_menu_event(|app, event| {
                app.state::<menu::MenuBar>()
                    .chosen(app, event.id().as_ref());
            });
            harness::note("setup done");
            reveal::hold(app);
            if let Some(path) = std::env::var_os(SELFTEST_ENV).filter(|p| !p.is_empty()) {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(240));
                    let _ =
                        std::fs::write(&path, r#"{"ok":false,"error":"the page never reported"}"#);
                    handle.exit(1);
                });
            }
            Ok(())
        })
        .on_page_load(|_webview, payload| {
            harness::note(match payload.event() {
                tauri::webview::PageLoadEvent::Started => "page load started",
                tauri::webview::PageLoadEvent::Finished => "page load finished",
            });
        })
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::Destroyed) {
                window.state::<Shell>().manager.shut_down();
            }
        })
        .invoke_handler(answer)
        .build(tauri::generate_context!())
        .expect("the window could not start")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                reveal::show(_app, "window shown, Dock");
            }
        });
}
