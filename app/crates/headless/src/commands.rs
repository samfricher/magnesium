use std::fs::OpenOptions;
use std::io::Write;

use mg_core::commands::{Handler, Reply, json, named};
use mg_core::{Manager, commands};
use serde_json::{Value, json};

fn note(what: Value) {
    let noted = std::env::var("MAGNESIUM_HEADLESS_NOTED").ok();
    let file = noted.and_then(|path| OpenOptions::new().create(true).append(true).open(path).ok());
    if let Some(mut file) = file {
        let _ = writeln!(file, "{what}");
    }
}

static STAND_INS: &[(&str, Handler)] = commands![manager;
    initial_folder() => json(std::env::var("MAGNESIUM_APP_FOLDER").ok());
    share_file(folder: Option<String>, path: String) => {
        note(json!({"shared": manager.shareable_at(named(&folder), &path)?}));
        json(())
    };
    close_window() => {
        manager.shut_down();
        std::process::exit(0)
    };
    set_menu() => json(());
    about() => json(json!({"version": env!("CARGO_PKG_VERSION"), "commit": null}));
    show_window() => json(());
    visual_memory() => json(());
    first_frame() => json(());
    camera_devices() => json(json!([]));
    take_photo() => Err("Photos from an iPhone or iPad can be taken on a Mac only.".into());
    open_url(url: String) => {
        note(json!({"opened_url": url}));
        json(())
    };
    glass_state() => json(json!({"can": true, "liquid": false, "reduce": false}));
    set_glass() => json(());
];

pub fn call(manager: &Manager, cmd: &str, args: &Value) -> Reply {
    if cmd.starts_with("plugin:dialog|") {
        let picked = std::env::var("MAGNESIUM_HEADLESS_PICK").ok();
        return match args["options"]["multiple"] == true {
            true => json(picked.map(|path| [path])),
            false => json(picked),
        };
    }
    let own = || STAND_INS.iter().find(|(name, _)| *name == cmd);
    let known = commands::find(cmd).or_else(|| own().map(|(_, handler)| *handler));
    known.ok_or(format!("Command {cmd} not found"))?(manager, args)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use mg_core::commands::SHARED;

    use super::STAND_INS;

    const WINDOW: &str = include_str!("../../../src-tauri/src/main.rs");
    const PAGES: &str = include_str!("../../../src/bridge.ts");

    #[test]
    fn every_command_the_pages_ask_for_is_answered_by_the_window_and_here() {
        let list = WINDOW.split_once("generate_handler![").unwrap().1;
        let list = list.split_once(']').unwrap().0.split(',');
        let native: BTreeSet<_> = list
            .map(|name| name.rsplit("::").next().unwrap().trim())
            .filter(|name| !name.is_empty())
            .collect();
        let here: BTreeSet<_> = STAND_INS.iter().map(|(name, _)| *name).collect();
        assert_eq!(here, native);

        let shared = SHARED.iter().map(|(name, _)| *name);
        let answered: BTreeSet<_> = shared.chain(native).collect();
        let asked: BTreeSet<_> = PAGES
            .split("invoke")
            .filter(|call| call.starts_with(['(', '<']))
            .filter_map(|call| Some(call.split_once("(\"")?.1.split_once('"')?.0))
            .collect();
        assert_eq!(asked, answered);
    }
}
