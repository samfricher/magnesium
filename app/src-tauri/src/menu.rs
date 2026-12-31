use std::collections::HashMap;
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::json;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem as Native, Submenu};
use tauri::{AppHandle, Emitter, State, Wry};

#[derive(Default, Deserialize)]
pub struct Spec {
    workspaces: Vec<Named>,
    tabs: Vec<Named>,
    disabled: Vec<String>,
    titles: HashMap<String, String>,
}

#[derive(Deserialize, PartialEq)]
struct Named {
    id: String,
    title: String,
}

enum Row {
    Line,
    Standard(fn(&AppHandle, Option<&str>) -> tauri::Result<Native<Wry>>),
    Command(&'static str, &'static str, &'static str),
}

use Row::{Command, Line, Standard};

const GO: usize = 4;
const WINDOW: usize = 6;
const HELP: usize = 7;

static BAR: [(&str, &[Row]); 8] = [
    (
        "Magnesium",
        &[
            Command("about", "About Magnesium", ""),
            Line,
            Command("settings", "Settings…", "cmd+,"),
            Line,
            Standard(Native::services),
            Line,
            Standard(Native::hide),
            Standard(Native::hide_others),
            Standard(Native::show_all),
            Line,
            Command("quit", "Quit Magnesium", "cmd+q"),
        ],
    ),
    (
        "File",
        &[
            Command("new-tab", "New Tab", "cmd+t"),
            Command("new-session", "New Session", "cmd+n"),
            Command("open-workspace", "Open a Folder…", "cmd+o"),
            Line,
            Command("close-session", "Close Session", "cmd+w"),
            Line,
            Command("open-document", "Open Document…", "cmd+shift+o"),
            Command("close-document", "Close Document", "cmd+shift+w"),
            Command("share-document", "Share Document…", ""),
            Line,
            Command("attach", "Attach a Photo or PDF…", "cmd+u"),
        ],
    ),
    (
        "Edit",
        &[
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
        &[
            Command("home", "Home", "cmd+1"),
            Command("plan", "Show Plan", "cmd+p"),
            Command("expand-panel", "Expand Panel", "cmd+shift+e"),
            Command("flip-panel", "Switch to the Document", "cmd+\\"),
            Line,
            Command("zoom-in-document", "Zoom In on the Document", "cmd+alt+="),
            Command("zoom-out-document", "Zoom Out of the Document", "cmd+alt+-"),
            Command("zoom-fit-document", "Fit the Document to the Panel", ""),
            Line,
            Command("bigger", "Bigger Text", "cmd+="),
            Command("smaller", "Smaller Text", "cmd+-"),
            Command("actual-size", "Actual Size", "cmd+0"),
            Line,
            Command("commands", "Command Menu…", "cmd+k"),
            Line,
            Standard(Native::fullscreen),
        ],
    ),
    ("Go", &[]),
    (
        "Session",
        &[
            Command("look-back", "Show the Lesson", "cmd+arrowup"),
            Line,
            Command("symbols", "Symbols", "cmd+shift+m"),
            Command("model", "Model and Effort…", "cmd+shift+j"),
            Line,
            Command("stop-reply", "Stop the Reply", "cmd+."),
        ],
    ),
    (
        "Window",
        &[
            Command("previous-tab", "Show Previous Tab", "cmd+shift+["),
            Command("next-tab", "Show Next Tab", "cmd+shift+]"),
            Line,
            Standard(Native::minimize),
            Standard(Native::maximize),
        ],
    ),
    ("Help", &[Command("keys-help", "Keys and Commands", "")]),
];

struct List {
    command: &'static str,
    menu: Submenu<Wry>,
    start: usize,
    rows: Vec<(MenuItem<Wry>, Named)>,
}

impl List {
    fn show(&mut self, app: &AppHandle, wanted: Vec<Named>) -> tauri::Result<()> {
        let tabs = self.command == "tab";
        if tabs && self.rows.is_empty() && !wanted.is_empty() {
            self.menu.insert(&Native::separator(app)?, self.start)?;
        }
        while self.rows.len() > wanted.len() {
            self.rows
                .pop()
                .map_or(Ok(()), |(row, _)| self.menu.remove(&row))?;
        }
        for (at, named) in wanted.into_iter().enumerate() {
            let enabled = !named.id.is_empty();
            if let Some((row, shown)) = self.rows.get_mut(at) {
                if *shown != named {
                    row.set_text(&named.title)?;
                    row.set_enabled(enabled)?;
                    *shown = named;
                }
                continue;
            }
            let key = (tabs && (1..9).contains(&at)).then(|| format!("cmd+{}", at + 1));
            let id = format!("{}/{at}", self.command);
            let row = MenuItem::with_id(app, id, &named.title, enabled, key)?;
            self.menu.insert(&row, self.start + at)?;
            self.rows.push((row, named));
        }
        Ok(())
    }
}

struct Shown {
    commands: Vec<(MenuItem<Wry>, &'static str)>,
    spaces: List,
    tabs: List,
}

impl Shown {
    fn follow(&mut self, app: &AppHandle, mut spec: Spec) -> tauri::Result<()> {
        for (item, usual) in &self.commands {
            let id = item.id().as_ref();
            let title = spec.titles.get(id).map_or(*usual, String::as_str);
            if item.text()? != title {
                item.set_text(title)?;
            }
            let enabled = !spec.disabled.iter().any(|off| off == id);
            if item.is_enabled()? != enabled {
                item.set_enabled(enabled)?;
            }
        }
        if spec.workspaces.is_empty() {
            let title = "No spaces yet".into();
            spec.workspaces.push(Named {
                id: String::new(),
                title,
            });
        }
        self.spaces.show(app, spec.workspaces)?;
        self.tabs.show(app, spec.tabs)
    }
}

pub struct MenuBar(Mutex<Shown>);

impl MenuBar {
    pub fn new(app: &AppHandle) -> tauri::Result<Self> {
        let (bar, mut menus, mut commands) = (Menu::new(app)?, Vec::new(), Vec::new());
        for (title, rows) in &BAR {
            let menu = Submenu::new(app, title, true)?;
            for row in *rows {
                match row {
                    Line => menu.append(&Native::separator(app)?)?,
                    Standard(make) => menu.append(&make(app, None)?)?,
                    Command(id, title, key) => {
                        let item = MenuItem::with_id(app, id, title, true, Some(key))?;
                        menu.append(&item)?;
                        commands.push((item, *title));
                    }
                }
            }
            bar.append(&menu)?;
            menus.push(menu);
        }
        app.set_menu(bar)?;
        menus[WINDOW].set_as_windows_menu_for_nsapp()?;
        menus[HELP].set_as_help_menu_for_nsapp()?;
        let list = |command, menu: usize, start| List {
            command,
            menu: menus[menu].clone(),
            start,
            rows: Vec::new(),
        };
        let mut shown = Shown {
            commands,
            spaces: list("go", GO, 0),
            tabs: list("tab", WINDOW, 3),
        };
        shown.follow(app, Spec::default())?;
        Ok(Self(Mutex::new(shown)))
    }

    pub fn chosen(&self, app: &AppHandle, id: &str) {
        if id == "quit" {
            return crate::window::quit(app);
        }
        let shown = self.0.lock().unwrap();
        let lists = [&shown.spaces, &shown.tabs];
        let mut rows = lists
            .iter()
            .flat_map(|list| list.rows.iter().map(|row| (list.command, row)));
        let listed = rows.find(|(_, (row, _))| row.id().as_ref() == id);
        let (command, arg) = match &listed {
            Some((command, (_, named))) => (*command, Some(&named.id)),
            None => (id, None),
        };
        let _ = app.emit("menu", json!({ "command": command, "arg": arg }));
    }
}

#[tauri::command]
pub fn set_menu(app: AppHandle, bar: State<'_, MenuBar>, spec: Spec) -> Result<(), String> {
    let mut shown = bar.0.lock().unwrap();
    shown.follow(&app, spec).map_err(|error| error.to_string())
}
