use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu};
use objc2_foundation::NSString;
use serde_json::{json, Value};
use tauri::{App, AppHandle, WebviewWindow};

use crate::{webkit, window};

const LOOK_EVERY: Duration = Duration::from_millis(20);
const RUN_AT_MOST: Duration = Duration::from_secs(60);

pub fn folder() -> Option<PathBuf> {
    std::env::var_os("MAGNESIUM_APP_DRIVE")
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
}

pub fn start(app: &App) {
    let (Some(folder), Some(window)) = (folder(), window::main(app.handle())) else {
        return;
    };
    let _ = window.set_always_on_top(true);
    let _ = window.set_visible_on_all_workspaces(true);
    let app = app.handle().clone();
    std::thread::spawn(move || answer_all(&app, &window, &folder));
}

fn answer_all(app: &AppHandle, window: &WebviewWindow, folder: &Path) {
    let _ = std::fs::create_dir_all(folder.join("in"));
    let _ = std::fs::create_dir_all(folder.join("out"));
    for n in 1.. {
        let answer = folder.join(format!("out/{n}.json"));
        if answer.exists() {
            continue;
        }
        let asked = folder.join(format!("in/{n}.json"));
        let ask: Value = loop {
            match std::fs::read(&asked).map(|text| serde_json::from_slice(&text)) {
                Ok(Ok(ask)) => break ask,
                _ => std::thread::sleep(LOOK_EVERY),
            }
        };
        let said = obey(window, &ask)
            .unwrap_or_else(|| json!({"ok": false, "error": format!("could not do {ask}")}));
        let partial = answer.with_extension("partial");
        let _ = std::fs::write(&partial, said.to_string());
        let _ = std::fs::rename(partial, answer);
        if ask["op"] == "quit" {
            let quitting = app.clone();
            let _ = app.run_on_main_thread(move || window::quit(&quitting));
        }
    }
}

fn obey(window: &WebviewWindow, ask: &Value) -> Option<Value> {
    match ask["op"].as_str()? {
        "eval" => run(window, ask["js"].as_str()?),
        "menu" => on_menu(window, |menu| Some(items(&menu))),
        "menu_click" => {
            let path: Vec<String> = serde_json::from_value(ask["path"].clone()).ok()?;
            on_menu(window, move |menu| choose(menu, &path))
        }
        "quit" => Some(json!({"ok": true})),
        _ => None,
    }
}

fn run(window: &WebviewWindow, js: &str) -> Option<Value> {
    let body = format!(
        "try {{ return JSON.stringify({{ ok: true, value: await ({js}) }}) }} \
         catch (error) {{ return JSON.stringify({{ ok: false, error: String(error) }}) }}"
    );
    let (tell, told) = mpsc::channel();
    webkit::on_view(window, move |view, _| {
        let done = RcBlock::new(move |said: *mut NSString, _error: *mut AnyObject| {
            let _ = tell.send(unsafe { said.as_ref() }.map(NSString::to_string));
        });
        let body = NSString::from_str(&body);
        let none: Option<&AnyObject> = None;
        unsafe {
            let world: Retained<AnyObject> = msg_send![class!(WKContentWorld), pageWorld];
            let _: () = msg_send![
                view,
                callAsyncJavaScript: &*body,
                arguments: none,
                inFrame: none,
                inContentWorld: &*world,
                completionHandler: &*done
            ];
        }
    })
    .ok()?;
    serde_json::from_str(&told.recv_timeout(RUN_AT_MOST).ok()??).ok()
}

fn on_menu(
    window: &WebviewWindow,
    work: impl FnOnce(Retained<NSMenu>) -> Option<Value> + Send + 'static,
) -> Option<Value> {
    let answer = webkit::ask_view(window, |view| {
        work(NSApplication::sharedApplication(view.mtm()).mainMenu()?)
    });
    Some(json!({"ok": true, "value": answer.ok()??}))
}

fn items(menu: &NSMenu) -> Value {
    let shown = menu.itemArray();
    let shown = shown.iter().filter(|item| !item.isHidden());
    let described = shown.map(|item| {
        let held = item.keyEquivalentModifierMask();
        json!({
            "title": item.title().to_string(),
            "key": item.keyEquivalent().to_string(),
            "command": held.contains(NSEventModifierFlags::Command),
            "shift": held.contains(NSEventModifierFlags::Shift),
            "option": held.contains(NSEventModifierFlags::Option),
            "control": held.contains(NSEventModifierFlags::Control),
            "enabled": item.isEnabled(),
            "items": item.submenu().map(|menu| items(&menu)),
        })
    });
    described.collect()
}

fn choose(menu: Retained<NSMenu>, path: &[String]) -> Option<Value> {
    let (title, rest) = path.split_first()?;
    let item = menu.itemWithTitle(&NSString::from_str(title))?;
    if !item.isEnabled() {
        return None;
    }
    if let Some(inner) = item.submenu() {
        return choose(inner, rest);
    }
    menu.performActionForItemAtIndex(menu.indexOfItem(&item));
    Some(item.title().to_string().into())
}
