use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use mg_core::Manager;
use tauri::http::Response;
use tauri::{App, AppHandle, Manager as _, UriSchemeResponder, WebviewWindow};

#[cfg(target_os = "macos")]
use crate::still;
use crate::webkit;

const HOLD_AT_MOST: Duration = Duration::from_millis(500);
#[cfg(target_os = "macos")]
const SHOW_ANYWAY: Duration = Duration::from_millis(1500);
const QUIT_ANYWAY: Duration = Duration::from_millis(600);

static HELD: Mutex<Vec<UriSchemeResponder>> = Mutex::new(Vec::new());
#[cfg(target_os = "macos")]
static SHOWN: AtomicBool = AtomicBool::new(false);
static LEFT: AtomicBool = AtomicBool::new(false);

fn after(wait: Duration, then: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        then();
    });
}

pub fn main(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

pub fn hold_first_frame(script: UriSchemeResponder) {
    HELD.lock().unwrap().push(script);
    after(HOLD_AT_MOST, first_frame);
}

#[tauri::command]
pub fn first_frame() {
    let held = std::mem::take(&mut *HELD.lock().unwrap());
    for script in held {
        let empty = Response::builder()
            .header("Content-Type", "text/javascript")
            .header("Access-Control-Allow-Origin", "*")
            .body(Vec::new());
        script.respond(empty.unwrap_or_default());
    }
}

#[cfg(target_os = "macos")]
fn see_through(window: &WebviewWindow, unseen: bool) {
    let _ = webkit::on_view(window, move |_, window| {
        window.setAlphaValue(if unseen { 0.0 } else { 1.0 });
        window.setIgnoresMouseEvents(unseen);
    });
}

#[cfg(target_os = "macos")]
pub fn open(app: &App, picture: still::Reading) {
    let Some(window) = main(app.handle()) else {
        return;
    };
    see_through(&window, true);
    webkit::prepare(&window);
    let _ = window.show();
    let _ = window.set_focus();
    if still::cover(&window, picture).is_some() {
        see_through(&window, false);
    }
    let app = app.handle().clone();
    after(SHOW_ANYWAY, move || {
        let main = app.clone();
        let _ = app.run_on_main_thread(move || show_window(main));
    });
}

#[cfg(not(target_os = "macos"))]
pub fn open(app: &App) {
    if let Some(window) = main(app.handle()) {
        webkit::prepare(&window);
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub fn show_window(app: AppHandle) {
    if SHOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    still::uncover();
    if let Some(window) = main(&app) {
        see_through(&window, false);
        if crate::drive::folder().is_none() {
            let _ = webkit::on_view(&window, |view, _| webkit::draw_unseen(view, false));
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub fn show_window() {}

fn leave(app: &AppHandle) {
    if !LEFT.swap(true, Ordering::SeqCst) {
        app.state::<Manager>().shut_down();
        app.exit(0);
    }
}

pub fn quit(app: &AppHandle) {
    let late = app.clone();
    after(QUIT_ANYWAY, move || leave(&late));
    #[cfg(target_os = "macos")]
    if SHOWN.load(Ordering::SeqCst) && still::keep(app, leave).is_some() {
        return;
    }
    leave(app);
}
