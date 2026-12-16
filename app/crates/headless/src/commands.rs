use std::path::Path;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use mg_core::commands::{Handler, Reply, json, named};
use mg_core::{Manager, commands, drive};
use serde_json::{Value, json};

pub const SELFTEST_ENV: &str = "MAGNESIUM_APP_SELFTEST";
const FOLDER_ENV: &str = "MAGNESIUM_APP_FOLDER";
const NOTED_ENV: &str = "MAGNESIUM_HEADLESS_NOTED";
const FIRST_FRAME_AT_MOST: Duration = Duration::from_millis(500);

pub struct Host {
    pub manager: Manager,
    first: (Mutex<bool>, Condvar),
}

impl Host {
    pub fn new(manager: Manager) -> Self {
        Host {
            manager,
            first: (Mutex::new(false), Condvar::new()),
        }
    }

    pub fn release_first_frame(&self) {
        let (held, wake) = &self.first;
        *held.lock().unwrap_or_else(|p| p.into_inner()) = true;
        wake.notify_all();
    }

    pub fn hold_first_frame(&self) {
        let (held, wake) = &self.first;
        let guard = held.lock().unwrap_or_else(|p| p.into_inner());
        let _ = wake.wait_timeout_while(guard, FIRST_FRAME_AT_MOST, |released| !*released);
    }

    pub fn exit(&self, code: i32) -> ! {
        self.manager.shut_down();
        std::process::exit(code)
    }
}

fn note(what: Value) {
    if let Some(path) = std::env::var_os(NOTED_ENV).filter(|p| !p.is_empty()) {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{what}");
        }
    }
}

fn initial_folder() -> Option<String> {
    std::env::var(FOLDER_ENV)
        .ok()
        .filter(|arg| !arg.starts_with('-') && Path::new(arg).is_dir())
}

fn off() -> Reply {
    Err("the headless window has no native menu, keys or frame".into())
}

static STAND_INS: &[(&str, Handler<Host>)] = commands![host;
    initial_folder() => json(initial_folder());
    share_file(folder: Option<String>, path: String) => {
        let file = host.manager.shareable_at(named(&folder), &path);
        note(json!({"shared": file.map_err(|error| error.to_string())?}));
        json(())
    };
    close_window() => host.exit(0);
    set_menu() => json(());
    about() => json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "commit": option_env!("MAGNESIUM_BUILD_COMMIT").map(str::trim).filter(|c| !c.is_empty()),
    }));
    show_window() => json(());
    visual_memory() => json(());
    first_frame() => {
        host.release_first_frame();
        json(())
    };
    camera_devices() => json(json!([]));
    take_photo() => Err("Photos from an iPhone or iPad can be taken on a Mac only.".into());
    open_url(url: String) => {
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://")) {
            return Err("Only web links can be opened.".into());
        }
        note(json!({"opened_url": url}));
        json(())
    };
    selftest() => json(std::env::var_os(SELFTEST_ENV).is_some_and(|path| !path.is_empty()));
    selftest_report(report: Value) => {
        if let Some(path) = std::env::var_os(SELFTEST_ENV) {
            let text = serde_json::to_string_pretty(&report).unwrap_or_default();
            let _ = std::fs::write(path, text);
        }
        host.exit(0)
    };
    glass_state() => json(json!({"can": true, "liquid": false, "reduce": false}));
    set_glass() => json(());
    harness_config() => {
        let mut config = json!(drive::config());
        config["headless"] = true.into();
        json(config)
    };
    harness_quit() => match drive::dir() {
        Some(_) => host.exit(0),
        None => json(()),
    };
    harness_menu() => off();
    harness_menu_replaced() => off();
    harness_menu_native() => off();
    harness_menu_click() => off();
    harness_press() => off();
    harness_frame() => off();
    harness_camera() => Err("on the Mac only".into());
];

pub fn call(host: &Host, cmd: &str, args: &Value) -> Reply {
    if let Some(shared) = commands::find(cmd) {
        return shared(&host.manager, args);
    }
    if matches!(cmd, "plugin:dialog|open" | "plugin:dialog|save") {
        return json(());
    }
    match STAND_INS.iter().find(|(name, _)| *name == cmd) {
        Some((_, handler)) => handler(host, args),
        None => Err(format!("Command {cmd} not found")),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use mg_core::commands::SHARED;

    use super::STAND_INS;

    const WINDOW: &str = include_str!("../../../src-tauri/src/main.rs");
    const PAGES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src");

    fn native() -> BTreeSet<&'static str> {
        let (_, list) = WINDOW
            .split_once("generate_handler![")
            .expect("the window registers its native commands");
        let (list, _) = list.split_once(']').expect("the list ends");
        let names: BTreeSet<_> = list
            .split(',')
            .map(|name| name.rsplit("::").next().unwrap_or_default().trim())
            .filter(|name| !name.is_empty())
            .collect();
        assert!(
            names.len() > 15,
            "the window's list was not read: {names:?}"
        );
        names
    }

    #[test]
    fn every_command_the_window_answers_natively_has_a_stand_in_here_and_nothing_else_does() {
        let here: BTreeSet<_> = STAND_INS.iter().map(|(name, _)| *name).collect();
        let window = native();
        let missing: Vec<_> = window.difference(&here).collect();
        let extra: Vec<_> = here.difference(&window).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "no stand-in here: {missing:?}; a stand-in here for what the window does not answer natively: {extra:?}"
        );
    }

    #[test]
    fn no_shared_command_is_also_native_in_the_window_or_stood_in_for_here() {
        let shared: BTreeSet<_> = SHARED.iter().map(|(name, _)| *name).collect();
        assert_eq!(shared.len(), SHARED.len(), "a command is shared twice");
        let here: BTreeSet<_> = STAND_INS.iter().map(|(name, _)| *name).collect();
        let window = native();
        let in_window: Vec<_> = shared.intersection(&window).collect();
        let in_here: Vec<_> = shared.intersection(&here).collect();
        assert!(
            in_window.is_empty() && in_here.is_empty(),
            "shared and also native in the window: {in_window:?}; shared and also a stand-in here: {in_here:?}"
        );
    }

    #[test]
    fn every_command_the_pages_ask_for_is_shared_or_native() {
        let mut known = native();
        known.extend(SHARED.iter().map(|(name, _)| *name));
        let mut asked = BTreeSet::new();
        for page in std::fs::read_dir(PAGES).unwrap().flatten() {
            let text = std::fs::read_to_string(page.path()).unwrap_or_default();
            for call in text.split("invoke").skip(1) {
                let call = call.split_once("(\"").filter(|(kind, _)| {
                    kind.is_empty() || (kind.starts_with('<') && kind.ends_with('>'))
                });
                asked.extend(call.and_then(|(_, name)| Some(name.split_once('"')?.0.to_owned())));
            }
        }
        assert!(asked.len() > 80, "the pages were not read: {asked:?}");
        asked.retain(|name| !known.contains(name.as_str()));
        assert!(asked.is_empty(), "no host answers: {asked:?}");
    }
}
