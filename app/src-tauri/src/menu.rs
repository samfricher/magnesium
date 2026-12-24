use std::collections::HashMap;
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::json;
use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem as Native, Submenu};
use tauri::{AppHandle, Emitter, State, Wry};

use crate::plain;

const WINDOW: usize = 6;
const MOST_SPACES: usize = 40;
const MOST_TABS: usize = 20;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Spec {
    keys: HashMap<String, String>,
    workspaces: Vec<Named>,
    tabs: Vec<Named>,
    disabled: Vec<String>,
    titles: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Named {
    id: String,
    title: String,
}

#[derive(PartialEq)]
struct Choice {
    id: String,
    command: &'static str,
    arg: Option<String>,
    title: String,
    enabled: bool,
    key: String,
}

type MakeNative = fn(&AppHandle, Option<&str>) -> tauri::Result<Native<Wry>>;

enum Part {
    Line,
    Standard(MakeNative),
    Choice(Choice),
}

use Part::{Line, Standard};

impl Part {
    fn id(&self) -> &str {
        match self {
            Line => "line",
            Standard(_) => "standard",
            Part::Choice(choice) => &choice.id,
        }
    }

    fn put(&self, app: &AppHandle, menu: &Submenu<Wry>, at: usize) -> tauri::Result<()> {
        match self {
            Line => menu.insert(&Native::separator(app)?, at),
            Standard(make) => menu.insert(&make(app, None)?, at),
            Part::Choice(choice) => {
                let Choice {
                    id, title, enabled, ..
                } = choice;
                let key = Some(&choice.key);
                menu.insert(&MenuItem::with_id(app, id, title, *enabled, key)?, at)
            }
        }
    }
}

type Menus = [(&'static str, Vec<Part>); 8];

fn wanted(spec: &Spec) -> Menus {
    let command = |id: &'static str, title: &str, key: &str| {
        let title = spec.titles.get(id).map_or(title, String::as_str);
        let key = spec.keys.get(id).map_or(key, String::as_str);
        Part::Choice(Choice {
            id: id.into(),
            command: id,
            arg: None,
            title: title.into(),
            enabled: !spec.disabled.iter().any(|off| off == id),
            key: key.replace("++", "+="),
        })
    };
    let named = |id: String, command, named: &Named, key| {
        Part::Choice(Choice {
            id,
            command,
            arg: Some(named.id.clone()),
            title: named.title.clone(),
            enabled: true,
            key,
        })
    };
    let spaces = spec.workspaces.iter().take(MOST_SPACES).enumerate();
    let mut spaces: Vec<_> = spaces
        .map(|(n, space)| named(format!("go-{n}"), "go", space, String::new()))
        .collect();
    if spaces.is_empty() {
        spaces.push(Part::Choice(Choice {
            id: "go-none".into(),
            command: "go",
            arg: None,
            title: "No spaces yet".into(),
            enabled: false,
            key: String::new(),
        }));
    }
    let mut menus = [
        (
            "Magnesium",
            vec![
                command("about", "About Magnesium", ""),
                Line,
                command("settings", "Settings…", "cmd+,"),
                Line,
                Standard(Native::services),
                Line,
                Standard(Native::hide),
                Standard(Native::hide_others),
                Standard(Native::show_all),
                Line,
                command("quit", "Quit Magnesium", "cmd+q"),
            ],
        ),
        (
            "File",
            vec![
                command("new-tab", "New Tab", "cmd+t"),
                command("new-session", "New Session", "cmd+n"),
                command("just-checks", "Just the Quick Checks", "cmd+shift+n"),
                command("open-workspace", "Open a Folder…", "cmd+o"),
                Line,
                command("close-session", "Close Session", "cmd+w"),
                Line,
                command("open-document", "Open Document…", "cmd+shift+o"),
                command("close-document", "Close Document", "cmd+shift+w"),
                command("share-document", "Share Document…", ""),
                Line,
                command("attach", "Attach a Photo or PDF…", "cmd+u"),
            ],
        ),
        (
            "Edit",
            vec![
                Standard(Native::undo),
                Standard(Native::redo),
                Line,
                Standard(Native::cut),
                Standard(Native::copy),
                Standard(Native::paste),
                Standard(Native::select_all),
            ],
        ),
        (
            "View",
            vec![
                command("home", "Home", "cmd+1"),
                command("plan", "Show Plan", "cmd+p"),
                command("expand-panel", "Expand Panel", "cmd+shift+e"),
                command("flip-panel", "Switch to the Document", "cmd+\\"),
                Line,
                command("zoom-in-document", "Zoom In on the Document", "cmd+alt+="),
                command("zoom-out-document", "Zoom Out of the Document", "cmd+alt+-"),
                command("zoom-fit-document", "Fit the Document to the Panel", ""),
                Line,
                command("bigger", "Bigger Text", "cmd+="),
                command("smaller", "Smaller Text", "cmd+-"),
                command("actual-size", "Actual Size", "cmd+0"),
                Line,
                command("commands", "Command Menu…", "cmd+k"),
                Line,
                Standard(Native::fullscreen),
            ],
        ),
        ("Go", spaces),
        (
            "Session",
            vec![
                command("hint", "Hint", "cmd+shift+h"),
                command("lost", "I’m Lost", "cmd+shift+l"),
                command("unknown", "I Don’t Know", "cmd+shift+d"),
                Line,
                command("look-back", "Show the Lesson", "cmd+arrowup"),
                Line,
                command("symbols", "Symbols", "cmd+shift+m"),
                command("model", "Model and Effort…", "cmd+shift+j"),
                Line,
                command("stop-reply", "Stop the Reply", "cmd+."),
            ],
        ),
        (
            "Window",
            vec![
                command("previous-tab", "Show Previous Tab", "cmd+shift+["),
                command("next-tab", "Show Next Tab", "cmd+shift+]"),
            ],
        ),
        ("Help", vec![command("keys-help", "Keys and Commands", "")]),
    ];
    let free = |key: &String| {
        let mut parts = menus.iter().flat_map(|(_, parts)| parts);
        !parts.any(|part| matches!(part, Part::Choice(choice) if choice.key == *key))
    };
    let tabs = spec.tabs.iter().take(MOST_TABS).enumerate();
    let tabs: Vec<_> = tabs
        .map(|(n, tab)| {
            let key = (n < 9).then(|| format!("cmd+{}", n + 1)).filter(free);
            named(format!("tab-{n}"), "tab", tab, key.unwrap_or_default())
        })
        .collect();
    if !tabs.is_empty() {
        menus[WINDOW].1.push(Line);
        menus[WINDOW].1.extend(tabs);
    }
    let of_macos = [Line, Standard(Native::minimize), Standard(Native::maximize)];
    menus[WINDOW].1.extend(of_macos);
    menus
}

fn change(
    app: &AppHandle,
    menu: &Submenu<Wry>,
    shown: &[Part],
    wanted: &[Part],
) -> tauri::Result<()> {
    let pairs = || shown.iter().zip(wanted);
    let alike = |(a, b): &(&Part, &Part)| a.id() == b.id();
    let same = pairs().take_while(alike).count();
    let ends = shown.iter().rev().zip(wanted.iter().rev());
    let ends = ends.take(pairs().count() - same).take_while(alike).count();
    for at in (same..shown.len() - ends).rev() {
        menu.remove_at(at)?;
    }
    let items = menu.items()?;
    for (at, ((old, new), item)) in pairs().take(same).zip(&items).enumerate() {
        let (Part::Choice(old), Part::Choice(choice), MenuItemKind::MenuItem(item)) =
            (old, new, item)
        else {
            continue;
        };
        if old.key != choice.key {
            menu.remove_at(at)?;
            new.put(app, menu, at)?;
            continue;
        }
        if old.title != choice.title {
            item.set_text(&choice.title)?;
        }
        if old.enabled != choice.enabled {
            item.set_enabled(choice.enabled)?;
        }
    }
    for (at, part) in wanted[..wanted.len() - ends].iter().enumerate().skip(same) {
        part.put(app, menu, at)?;
    }
    Ok(())
}

pub struct MenuBar(Mutex<Vec<(Submenu<Wry>, Vec<Part>)>>);

impl MenuBar {
    pub fn new(app: &AppHandle) -> tauri::Result<Self> {
        let bar = Menu::new(app)?;
        let mut shown = Vec::new();
        for (title, parts) in wanted(&Spec::default()) {
            let menu = Submenu::new(app, title, true)?;
            change(app, &menu, &[], &parts)?;
            bar.append(&menu)?;
            shown.push((menu, parts));
        }
        app.set_menu(bar)?;
        #[cfg(target_os = "macos")]
        shown[WINDOW].0.set_as_windows_menu_for_nsapp()?;
        Ok(Self(Mutex::new(shown)))
    }

    pub fn chosen(&self, app: &AppHandle, id: &str) {
        let shown = self.0.lock().unwrap();
        let parts = shown.iter().flat_map(|(_, parts)| parts);
        let choices = parts.filter_map(|part| match part {
            Part::Choice(choice) => Some(choice),
            _ => None,
        });
        match choices.into_iter().find(|choice| choice.id == id) {
            Some(quit) if quit.command == "quit" => crate::window::quit(app),
            Some(Choice { command, arg, .. }) => {
                let _ = app.emit("menu", json!({ "command": command, "arg": arg }));
            }
            None => {}
        }
    }
}

#[tauri::command]
pub fn set_menu(app: AppHandle, bar: State<'_, MenuBar>, spec: Spec) -> Result<(), String> {
    let mut shown = bar.0.lock().unwrap();
    for ((menu, shown), (_, wanted)) in shown.iter_mut().zip(wanted(&spec)) {
        plain(change(&app, menu, shown, &wanted))?;
        *shown = wanted;
    }
    Ok(())
}
