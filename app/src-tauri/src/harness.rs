use mg_core::drive;
use serde_json::Value;
use tauri::Manager as _;

pub use mg_core::drive::{mark_start, note};

pub fn driven() -> bool {
    drive::dir().is_some()
}

pub fn keep_in_view(app: &tauri::App) {
    if !driven() {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_always_on_top(true);
        let _ = window.set_visible_on_all_workspaces(true);
        crate::occlusion::keep_drawing(&window);
    }
}

#[tauri::command]
pub fn harness_config() -> drive::Config {
    drive::config()
}

#[tauri::command(async)]
pub fn harness_menu(app: tauri::AppHandle) -> Result<Value, String> {
    if !driven() {
        return Err("the harness is off".into());
    }
    Ok(crate::menu::read(&app))
}

#[tauri::command(async)]
pub fn harness_menu_replaced(app: tauri::AppHandle) -> Result<usize, String> {
    if !driven() {
        return Err("the harness is off".into());
    }
    Ok(app.state::<crate::menu::MenuBar>().replaced())
}

#[tauri::command(async)]
pub fn harness_menu_native(app: tauri::AppHandle) -> Result<Value, String> {
    if !driven() {
        return Err("the harness is off".into());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(native_menu());
    })
    .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn native_menu() -> Value {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSMenu};

    fn items(menu: &NSMenu) -> Vec<Value> {
        menu.itemArray()
            .iter()
            .map(|item| {
                if item.isSeparatorItem() {
                    return Value::from("—");
                }
                let title = item.title().to_string();
                let key = item.keyEquivalent().to_string();
                Value::from(if key.is_empty() {
                    title
                } else {
                    format!("{title} ({key})")
                })
            })
            .collect()
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return Value::Null;
    };
    let Some(bar) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return Value::Null;
    };
    Value::from(
        bar.itemArray()
            .iter()
            .map(|top| {
                serde_json::json!({
                    "title": top.submenu().map(|menu| menu.title().to_string()).unwrap_or_default(),
                    "items": top.submenu().map(|menu| items(&menu)).unwrap_or_default(),
                })
            })
            .collect::<Vec<_>>(),
    )
}

#[cfg(not(target_os = "macos"))]
fn native_menu() -> Value {
    Value::Null
}

#[tauri::command(async)]
pub fn harness_menu_click(app: tauri::AppHandle, path: Vec<String>) -> Result<String, String> {
    if !driven() {
        return Err("the harness is off".into());
    }
    crate::menu::click(&app, &path)
}

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Held {
    #[serde(default)]
    meta: bool,
    #[serde(default)]
    shift: bool,
    #[serde(default)]
    alt: bool,
    #[serde(default)]
    ctrl: bool,
}

#[tauri::command(async)]
pub fn harness_press(app: tauri::AppHandle, key: String, held: Held) -> Result<(), String> {
    if !driven() && !crate::selftest() {
        return Err("the harness is off".into());
    }
    let window = app.get_webview_window("main").ok_or("no window")?;
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(press(&window, &key, held));
    })
    .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())?
}

#[cfg(target_os = "macos")]
fn press(window: &tauri::WebviewWindow, key: &str, held: Held) -> Result<(), String> {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSWindow};
    use objc2_foundation::{NSPoint, NSProcessInfo, NSString};

    const LETTERS: [u16; 26] = [
        0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16,
        6,
    ];
    const DIGITS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
    let (code, typed) = match key {
        "Enter" => (36, "\r".to_owned()),
        "Tab" if held.shift => (48, "\u{19}".to_owned()),
        "Tab" => (48, "\t".to_owned()),
        "Escape" => (53, "\u{1b}".to_owned()),
        "Backspace" => (51, "\u{7f}".to_owned()),
        "ArrowLeft" => (123, "\u{f702}".to_owned()),
        "ArrowRight" => (124, "\u{f703}".to_owned()),
        "ArrowDown" => (125, "\u{f701}".to_owned()),
        "ArrowUp" => (126, "\u{f700}".to_owned()),
        " " => (49, " ".to_owned()),
        _ => {
            let mut chars = key.chars();
            let (Some(char), None) = (chars.next(), chars.next()) else {
                return Err(format!("no key is named {key}"));
            };
            let low = char.to_ascii_lowercase();
            let code = match low {
                'a'..='z' => LETTERS[(low as u8 - b'a') as usize],
                '0'..='9' => DIGITS[(low as u8 - b'0') as usize],
                '=' | '+' => 24,
                '-' | '_' => 27,
                '/' | '?' => 44,
                '.' => 47,
                ',' => 43,
                '^' => 22,
                '(' => 25,
                ')' => 29,
                '*' => 28,
                '\\' => 42,
                _ => return Err(format!("no key is named {key}")),
            };
            (code, char.to_string())
        }
    };
    let mut flags = NSEventModifierFlags::empty();
    for (on, flag) in [
        (held.meta, NSEventModifierFlags::Command),
        (held.shift, NSEventModifierFlags::Shift),
        (held.alt, NSEventModifierFlags::Option),
        (held.ctrl, NSEventModifierFlags::Control),
        (
            key.starts_with("Arrow"),
            NSEventModifierFlags::Function | NSEventModifierFlags::NumericPad,
        ),
    ] {
        if on {
            flags |= flag;
        }
    }
    let pointer = window.ns_window().map_err(|e| e.to_string())? as *const NSWindow;
    let ns_window = unsafe { pointer.as_ref() }.ok_or("no window")?;
    let typed = NSString::from_str(&typed);
    for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            kind,
            NSPoint::ZERO,
            flags,
            NSProcessInfo::processInfo().systemUptime(),
            ns_window.windowNumber(),
            None,
            &typed,
            &typed,
            false,
            code,
        )
        .ok_or("no key event")?;
        ns_window.sendEvent(&event);
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn press(_window: &tauri::WebviewWindow, _key: &str, _held: Held) -> Result<(), String> {
    Err("real keys are pressed on a Mac only".into())
}

#[tauri::command(async)]
pub fn harness_frame(
    app: tauri::AppHandle,
    width: Option<f64>,
    height: Option<f64>,
    x: Option<f64>,
    y: Option<f64>,
    on_top: Option<bool>,
) -> Result<Value, String> {
    if !driven() {
        return Err("the harness is off".into());
    }
    let window = app.get_webview_window("main").ok_or("no window")?;
    if let Some(on_top) = on_top {
        window
            .set_always_on_top(on_top)
            .map_err(|e| e.to_string())?;
    }
    if let (Some(width), Some(height)) = (width, height) {
        window
            .set_size(tauri::LogicalSize::new(width, height))
            .map_err(|e| e.to_string())?;
    }
    if let (Some(x), Some(y)) = (x, y) {
        window
            .set_position(tauri::LogicalPosition::new(x, y))
            .map_err(|e| e.to_string())?;
    }
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let size = window
        .inner_size()
        .map_err(|e| e.to_string())?
        .to_logical::<f64>(scale);
    let place = window
        .outer_position()
        .map_err(|e| e.to_string())?
        .to_logical::<f64>(scale);
    Ok(serde_json::json!({"width": size.width, "height": size.height, "x": place.x, "y": place.y}))
}

#[tauri::command(async)]
pub fn harness_quit(app: tauri::AppHandle) {
    if !driven() {
        return;
    }
    let quitting = app.clone();
    let _ = app.run_on_main_thread(move || crate::still::quit(&quitting));
}
