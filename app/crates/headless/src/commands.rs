use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use mg_core::Manager;
use mg_core::agent::{Answer, Decision, Payment, Permissions, Signals};
use mg_core::runtime::{LineStruck, StandingChange};
use mg_core::store::Engine;
use mg_core::study::Paper;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::harness;

pub const SELFTEST_ENV: &str = "MAGNESIUM_APP_SELFTEST";
pub const FOLDER_ENV: &str = "MAGNESIUM_APP_FOLDER";
pub const NOTED_ENV: &str = "MAGNESIUM_HEADLESS_NOTED";
const FIRST_FRAME_AT_MOST: Duration = Duration::from_millis(500);

pub struct Host {
    pub manager: Manager,
    pub menu: Mutex<Value>,
    first: (Mutex<bool>, Condvar),
}

impl Host {
    pub fn new(manager: Manager) -> Self {
        Host {
            manager,
            menu: Mutex::new(Value::Null),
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

pub enum Out {
    Json(Value),
    Bytes(Vec<u8>),
}

type Reply = Result<Out, String>;
type Handler = fn(&Host, &Value) -> Reply;

fn json<T: Serialize>(value: T) -> Reply {
    serde_json::to_value(value)
        .map(Out::Json)
        .map_err(|e| e.to_string())
}

fn plain<T: Serialize, E: Display>(result: Result<T, E>) -> Reply {
    result.map_err(|error| error.to_string()).and_then(json)
}

fn camel(snake: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in snake.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn arg<T: DeserializeOwned>(args: &Value, snake: &str) -> Result<T, String> {
    let key = camel(snake);
    let found = args.get(&key).cloned().unwrap_or(Value::Null);
    serde_json::from_value(found).map_err(|e| format!("invalid args `{key}`: {e}"))
}

fn folder(args: &Value) -> Result<Option<PathBuf>, String> {
    Ok(arg::<Option<String>>(args, "folder")?
        .filter(|f| !f.is_empty())
        .map(PathBuf::from))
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

fn selftest_on() -> bool {
    std::env::var_os(SELFTEST_ENV).is_some_and(|path| !path.is_empty())
}

fn off<T>() -> Result<T, String> {
    Err("the headless window has no native menu, keys or frame".into())
}

pub static TABLE: &[(&str, Handler)] = &[
    ("initial_folder", |_, _| json(initial_folder())),
    ("recent", |h, _| json(h.manager.recent())),
    ("library", |h, _| json(h.manager.library())),
    ("forget_folder", |h, a| {
        plain(
            h.manager
                .forget_folder(Path::new(&arg::<String>(a, "path")?)),
        )
    }),
    ("find_folders", |h, _| json(h.manager.find_folders())),
    ("activity", |h, _| json(h.manager.activity())),
    ("open_folder", |h, a| {
        plain(h.manager.open_folder(Path::new(&arg::<String>(a, "path")?)))
    }),
    ("home", |h, a| {
        plain(h.manager.home_at(folder(a)?.as_deref()))
    }),
    ("visit_folder", |h, a| {
        plain(
            h.manager
                .visit_folder(Path::new(&arg::<String>(a, "path")?)),
        )
    }),
    ("workspaces", |h, _| json(h.manager.workspaces())),
    ("lessons", |h, a| {
        plain(h.manager.lessons(folder(a)?.as_deref()))
    }),
    ("lesson_page", |h, a| {
        let limit: usize = arg(a, "limit")?;
        plain(h.manager.lesson_page(
            folder(a)?.as_deref(),
            &arg::<String>(a, "session")?,
            arg(a, "before")?,
            limit.clamp(1, 400),
        ))
    }),
    ("touch_session", |h, a| {
        plain(
            h.manager
                .touch_session(folder(a)?.as_deref(), &arg::<String>(a, "session")?),
        )
    }),
    ("rename_session", |h, a| {
        plain(h.manager.rename_session(
            folder(a)?.as_deref(),
            &arg::<String>(a, "session")?,
            &arg::<String>(a, "title")?,
        ))
    }),
    ("share_file", |h, a| {
        let file = h
            .manager
            .shareable_at(folder(a)?.as_deref(), &arg::<String>(a, "path")?)
            .map_err(|e| e.to_string())?;
        note(json!({"shared": file}));
        json(())
    }),
    ("window_state", |h, _| json(h.manager.window_state())),
    ("set_window_state", |h, a| {
        h.manager.set_window_state(arg(a, "value")?);
        json(())
    }),
    ("close_window", |h, _| h.exit(0)),
    ("set_menu", |h, a| {
        *h.menu.lock().unwrap_or_else(|p| p.into_inner()) = arg(a, "spec")?;
        json(())
    }),
    ("set_up", |h, a| {
        plain(h.manager.set_up_at(folder(a)?.as_deref()))
    }),
    ("upgrade_folder", |h, a| {
        plain(h.manager.upgrade_folder_at(folder(a)?.as_deref()))
    }),
    ("new_folder", |h, a| {
        plain(h.manager.new_folder(Path::new(&arg::<String>(a, "path")?)))
    }),
    ("setup", |h, _| json(h.manager.setup())),
    ("replace_runtime", |h, _| json(h.manager.replace_runtime())),
    ("keep_runtime", |h, _| json(h.manager.keep_runtime())),
    ("account", |h, _| json(h.manager.account())),
    ("set_payment", |h, a| {
        json(h.manager.set_payment(arg::<Payment>(a, "payment")?))
    }),
    ("set_permissions", |h, a| {
        plain(
            h.manager
                .set_permissions(arg::<Permissions>(a, "permissions")?),
        )
    }),
    ("sign_in", |h, _| plain(h.manager.sign_in())),
    ("about", |_, _| {
        json(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "commit": option_env!("MAGNESIUM_BUILD_COMMIT").map(str::trim).filter(|c| !c.is_empty()),
        }))
    }),
    ("show_window", |_, _| json(())),
    ("visual_memory", |_, _| json(Option::<u64>::None)),
    ("first_frame", |h, _| {
        h.release_first_frame();
        json(())
    }),
    ("engine", |h, _| json(h.manager.engine())),
    ("set_engine", |h, a| {
        json(h.manager.set_engine(arg::<Engine>(a, "engine")?))
    }),
    ("models", |h, _| json(h.manager.models())),
    ("ask_models", |h, _| json(h.manager.ask_models())),
    ("set_pick", |h, a| {
        plain(h.manager.set_pick(
            &arg::<String>(a, "model")?,
            arg::<Option<String>>(a, "effort")?.as_deref(),
        ))
    }),
    ("session_models", |h, a| {
        json(h.manager.models_at(
            folder(a)?.as_deref(),
            arg::<Option<String>>(a, "session")?.as_deref(),
            arg(a, "live")?,
        ))
    }),
    ("set_session_model", |h, a| {
        plain(h.manager.set_model_at(
            folder(a)?.as_deref(),
            arg::<Option<String>>(a, "session")?.as_deref(),
            arg(a, "live")?,
            &arg::<String>(a, "model")?,
            arg::<Option<String>>(a, "effort")?.as_deref(),
        ))
    }),
    ("open_session", |h, a| {
        plain(h.manager.open_session_at(
            folder(a)?.as_deref(),
            arg(a, "resume")?,
            arg::<Option<String>>(a, "session")?.as_deref(),
            arg::<Option<String>>(a, "title")?.as_deref(),
        ))
    }),
    ("send", |h, a| {
        plain(h.manager.send_beside(
            &arg::<String>(a, "text")?,
            arg::<Option<Signals>>(a, "signals")?,
        ))
    }),
    ("send_new_lesson", |h, a| {
        plain(h.manager.send_new_lesson(&arg::<String>(a, "goal")?))
    }),
    ("send_shown", |h, a| {
        plain(
            h.manager
                .send_shown(&arg::<String>(a, "shown")?, &arg::<String>(a, "sent")?),
        )
    }),
    ("interrupt", |h, _| plain(h.manager.interrupt())),
    ("decide", |h, a| {
        plain(
            h.manager
                .decide(&arg::<String>(a, "id")?, arg::<Decision>(a, "decision")?),
        )
    }),
    ("answer", |h, a| {
        plain(
            h.manager
                .answer(&arg::<String>(a, "id")?, &arg::<Vec<Answer>>(a, "answers")?),
        )
    }),
    ("stop", |h, a| {
        plain(
            h.manager
                .stop(arg::<Option<String>>(a, "stopped_at")?.as_deref()),
        )
    }),
    ("turns", |h, _| plain(h.manager.saved_turns())),
    ("plan", |h, a| {
        plain(h.manager.plan_at(folder(a)?.as_deref()))
    }),
    ("set_block_minutes", |h, a| {
        h.manager.set_block_minutes(arg(a, "minutes")?);
        json(())
    }),
    ("attach", |h, a| {
        plain(h.manager.attach_at(
            folder(a)?.as_deref(),
            Path::new(&arg::<String>(a, "path")?),
            &arg::<String>(a, "group")?,
        ))
    }),
    ("attach_bytes", |h, a| {
        plain(h.manager.attach_bytes_at(
            folder(a)?.as_deref(),
            &arg::<String>(a, "name")?,
            &arg::<Vec<u8>>(a, "bytes")?,
            &arg::<String>(a, "group")?,
        ))
    }),
    ("camera_devices", |_, _| json(Vec::<Value>::new())),
    ("take_photo", |_, _| {
        Err("Photos from an iPhone or iPad can be taken on a Mac only.".into())
    }),
    ("add_material", |h, a| {
        let sources: Vec<PathBuf> = arg::<Vec<String>>(a, "paths")?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        plain(h.manager.add_material_at(folder(a)?.as_deref(), &sources))
    }),
    ("add_pasted_text", |h, a| {
        plain(
            h.manager
                .add_pasted_text_at(folder(a)?.as_deref(), &arg::<String>(a, "text")?),
        )
    }),
    ("marks", |h, a| {
        plain(h.manager.marks_at(folder(a)?.as_deref()))
    }),
    ("strike", |h, a| {
        plain(h.manager.strike_at(
            folder(a)?.as_deref(),
            arg::<Option<String>>(a, "session")?.as_deref(),
            &arg::<String>(a, "answer")?,
            arg(a, "struck")?,
        ))
    }),
    ("course_map", |h, a| {
        plain(h.manager.course_map_at(
            folder(a)?.as_deref(),
            arg::<Option<String>>(a, "target")?.as_deref(),
        ))
    }),
    ("strike_line", |h, a| {
        plain(
            h.manager
                .strike_line_at(folder(a)?.as_deref(), &arg::<LineStruck>(a, "asked")?),
        )
    }),
    ("standing", |h, a| {
        let change = arg::<Option<StandingChange>>(a, "change")?.unwrap_or_default();
        plain(h.manager.standing_at(folder(a)?.as_deref(), &change))
    }),
    ("logged_message", |h, a| {
        plain(
            h.manager
                .message_at(folder(a)?.as_deref(), &arg::<String>(a, "event")?),
        )
    }),
    ("answers_only", |h, a| {
        plain(h.manager.answers_only_at(folder(a)?.as_deref()))
    }),
    ("material_list", |h, a| {
        plain(h.manager.material_list_at(folder(a)?.as_deref()))
    }),
    ("source", |h, a| {
        plain(
            h.manager
                .source_at(folder(a)?.as_deref(), &arg::<String>(a, "path")?),
        )
    }),
    ("source_pdf", |h, a| {
        h.manager
            .source_pdf_at(folder(a)?.as_deref(), &arg::<String>(a, "path")?)
            .map(Out::Bytes)
            .map_err(|e| e.to_string())
    }),
    ("open_file", |h, a| {
        plain(
            h.manager
                .open_file_at(folder(a)?.as_deref(), &arg::<String>(a, "path")?),
        )
    }),
    ("image", |h, a| {
        plain(
            h.manager
                .image_at(folder(a)?.as_deref(), &arg::<String>(a, "path")?),
        )
    }),
    ("open_url", |_, a| {
        let url: String = arg(a, "url")?;
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://")) {
            return Err("Only web links can be opened.".into());
        }
        note(json!({"opened_url": url}));
        json(())
    }),
    ("paper_start", |h, a| {
        plain(h.manager.paper_start_at(
            folder(a)?.as_deref(),
            &arg::<Paper>(a, "paper")?,
            arg(a, "minutes")?,
        ))
    }),
    ("paper_end", |h, a| {
        let files: Vec<PathBuf> = arg::<Vec<String>>(a, "files")?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let words = h
            .manager
            .paper_end_at(folder(a)?.as_deref(), &files)
            .map_err(|e| e.to_string())?;
        json(words.map(|(shown, sent)| json!({"shown": shown, "sent": sent})))
    }),
    ("selftest", |_, _| json(selftest_on())),
    ("selftest_report", |h, a| {
        if let Some(path) = std::env::var_os(SELFTEST_ENV) {
            let report: Value = arg(a, "report")?;
            let _ = std::fs::write(
                path,
                serde_json::to_string_pretty(&report).unwrap_or_default(),
            );
        }
        h.exit(0)
    }),
    ("glass_state", |_, _| {
        json(json!({"can": true, "liquid": false, "reduce": false}))
    }),
    ("set_glass", |_, _| json(())),
    ("harness_config", |_, _| json(harness::config())),
    ("harness_next", |_, _| json(harness::next())),
    ("harness_done", |_, a| {
        plain(harness::done(arg(a, "id")?, &arg::<Value>(a, "result")?))
    }),
    ("harness_write", |_, a| {
        plain(harness::write(
            &arg::<String>(a, "name")?,
            &arg::<Value>(a, "value")?,
        ))
    }),
    ("harness_idle", |h, _| {
        json(harness::drive_dir().is_none() || !h.manager.busy())
    }),
    ("harness_quit", |h, _| {
        if harness::drive_dir().is_none() {
            return json(());
        }
        h.exit(0)
    }),
    ("harness_menu", |_, _| off()),
    ("harness_menu_replaced", |_, _| off()),
    ("harness_menu_native", |_, _| off()),
    ("harness_menu_click", |_, _| off()),
    ("harness_press", |_, _| off()),
    ("harness_frame", |_, _| off()),
    ("harness_camera", |_, _| Err("on the Mac only".into())),
];

pub static PLUGINS: &[(&str, Handler)] = &[
    ("plugin:dialog|open", |_, _| json(Value::Null)),
    ("plugin:dialog|save", |_, _| json(Value::Null)),
];

pub fn call(host: &Host, cmd: &str, args: &Value) -> Reply {
    match TABLE.iter().chain(PLUGINS).find(|(name, _)| *name == cmd) {
        Some((_, handler)) => handler(host, args),
        None => Err(format!("command {cmd} not found")),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{TABLE, camel};

    const WINDOW: &str = include_str!("../../../src-tauri/src/main.rs");

    fn window_commands() -> BTreeSet<String> {
        let start = WINDOW
            .find("generate_handler![")
            .expect("the window registers its commands")
            + "generate_handler![".len();
        let end = start + WINDOW[start..].find(']').expect("the list ends");
        WINDOW[start..end]
            .split(',')
            .map(|name| {
                name.trim()
                    .rsplit("::")
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .filter(|name| !name.is_empty())
            .collect()
    }

    #[test]
    fn every_command_the_window_answers_is_answered_here_and_nothing_more() {
        let here: BTreeSet<String> = TABLE.iter().map(|(name, _)| (*name).to_owned()).collect();
        let window = window_commands();
        assert!(
            window.len() > 80,
            "the window's list was not read: {window:?}"
        );
        let missing: Vec<_> = window.difference(&here).collect();
        let extra: Vec<_> = here.difference(&window).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "missing here: {missing:?}; not in the window: {extra:?}"
        );
    }

    #[test]
    fn arguments_are_named_as_the_pages_send_them() {
        assert_eq!(camel("stopped_at"), "stoppedAt");
        assert_eq!(camel("folder"), "folder");
    }
}
