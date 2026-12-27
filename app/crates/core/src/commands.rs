use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{Answer, Decision, Payment, Permissions, Signals};
use crate::runtime::{self, StandingChange};
use crate::study;
use crate::{Manager, files, find, material, paths, plan, workspace};

#[derive(Debug)]
pub enum Out {
    Json(String),
    Bytes(Vec<u8>),
}

pub type Reply = Result<Out, String>;
pub type Handler<Host = Manager> = fn(&Host, &Value) -> Reply;

pub fn json<T: Serialize>(value: T) -> Reply {
    serde_json::to_string(&value)
        .map(Out::Json)
        .map_err(|error| error.to_string())
}

fn root(manager: &Manager, folder: &Path) -> Result<PathBuf, String> {
    Ok(study::enclosing_root(&manager.at(folder)?))
}

pub fn arg<'a, T: Deserialize<'a>>(
    args: &'a Value,
    command: &str,
    name: &str,
) -> Result<T, String> {
    T::deserialize(&args[name])
        .map_err(|error| format!("invalid args `{name}` for command `{command}`: {error}"))
}

#[macro_export]
macro_rules! commands {
    ($host:ident, $args:ident; $($name:ident($($arg:ident: $kind:ty),*) => $reply:expr;)*) => {
        &[$((stringify!($name), |$host, $args| {
            let _ = ($host, $args);
            $(let $arg: $kind = $crate::commands::arg($args, stringify!($name), stringify!($arg))?;)*
            $reply
        }),)*]
    };
}

pub fn attach_bytes(manager: &Manager, sent: &[u8]) -> Reply {
    let mut parts = sent.splitn(2, |byte| *byte == b'\n');
    let mut part = || parts.next().unwrap_or_default();
    let (folder, group, name): (PathBuf, String, String) =
        serde_json::from_slice(part()).map_err(|error| error.to_string())?;
    json(files::hand_in_bytes(
        &manager.at(&folder)?,
        &group,
        &name,
        part(),
    )?)
}

pub static SHARED: &[(&str, Handler)] = commands![manager, args;
    forget_folder(path: PathBuf) => {
        manager.forget_folder(&path);
        json(())
    };
    find_folders() => {
        let found = find::study_folders(&paths::home(), Duration::from_secs(6));
        json(manager.store().add_folders(&found))
    };
    home(folder: PathBuf) =>
        json(study::home(&manager.at(&folder)?));
    visit_folder(path: PathBuf) => json(manager.visit_folder(&path)?);
    workspaces() => json(workspace::workspaces(manager.store()));
    lessons(folder: PathBuf) =>
        json(workspace::lessons(manager.store(), &manager.at(&folder)?));
    lesson_page(folder: PathBuf, session: String, before: Option<i64>, limit: usize) => {
        let folder = manager.at(&folder)?;
        json(manager.store().page(&folder, &session, before, limit.clamp(1, 400)))
    };
    touch_session(folder: PathBuf, session: String) => {
        manager.touch_session(&manager.at(&folder)?, &session);
        json(())
    };
    window_state() => json(manager.store().settings().window);
    set_window_state(value: Value) => {
        manager.store().set(|all| all.window = Some(value));
        json(())
    };
    set_up(folder: PathBuf) => {
        let folder = manager.at(&folder)?;
        runtime::init(&folder)
            .map_err(|e| format!("Magnesium could not set this space up: {e}."))?;
        json(study::home(&folder))
    };
    new_folder(path: PathBuf) => json(manager.new_folder(&path)?);
    setup() => json(manager.setup());
    account() => json(manager.account());
    set_payment(payment: Payment) => json(manager.set_payment(payment));
    set_permissions(permissions: Permissions) => json(manager.set_permissions(permissions)?);
    sign_in() => json(manager.sign_in()?);
    ask_models() => json(manager.ask_models());
    session_models(folder: PathBuf, session: Option<String>, live: bool) =>
        json(manager.models_at(&folder, session.as_deref(), live));
    set_session_model(
        folder: PathBuf,
        session: Option<String>,
        live: bool,
        model: String,
        effort: Option<String>
    ) => json(manager.set_model_at(
        &folder,
        session.as_deref(),
        live,
        &model,
        effort.as_deref(),
    )?);
    open_session(
        resume: bool,
        folder: PathBuf,
        session: Option<String>,
        title: Option<String>
    ) => json(manager.open_session_at(
        &folder,
        resume,
        session.as_deref(),
        title.as_deref(),
    )?);
    send(text: String, signals: Option<Signals>) => json(manager.send(&text, signals)?);
    send_new_lesson(goal: String) => json(manager.send_new_lesson(&goal)?);
    interrupt() => json(manager.interrupt()?);
    decide(id: String, decision: Decision) => json(manager.decide(&id, decision)?);
    answer(id: String, answers: Vec<Answer>) => json(manager.answer(&id, &answers)?);
    stop() => {
        manager.shut_down();
        json(())
    };
    plan(folder: PathBuf) => json(plan::read(&manager.at(&folder)?)?);
    attach(folder: PathBuf, path: PathBuf, group: String) =>
        json(files::hand_in(&manager.at(&folder)?, &group, &path)?);
    attach_bytes() =>
        attach_bytes(manager, &Vec::deserialize(args).map_err(|error| error.to_string())?);
    add_material(folder: PathBuf, paths: Vec<PathBuf>) =>
        json(material::add(&root(manager, &folder)?, &paths));
    add_pasted_text(folder: PathBuf, text: String) =>
        json(material::add_text(&root(manager, &folder)?, &text)?);
    search_says(folder: PathBuf, paths: Vec<String>) =>
        json(material::search_says(&root(manager, &folder)?, &paths));
    marks(folder: PathBuf) => json(runtime::marks(&manager.at(&folder)?));
    course_map(folder: PathBuf, target: Option<String>) =>
        json(runtime::course_map(&manager.at(&folder)?, target.as_deref())?);
    standing(folder: PathBuf, change: Option<StandingChange>) =>
        json(runtime::standing(&manager.at(&folder)?, &change.unwrap_or_default())?);
    logged_message(folder: PathBuf, event: String) =>
        json(runtime::message(&manager.at(&folder)?, &event)?);
    material_list(folder: PathBuf) => json(material::list(&root(manager, &folder)?));
    source(folder: PathBuf, path: String) =>
        json(files::source(&root(manager, &folder)?, &path)?);
    source_pdf(folder: PathBuf, path: String) =>
        files::source_pdf(&root(manager, &folder)?, &path).map(Out::Bytes);
    open_file(folder: PathBuf, path: String) =>
        json(files::open(&root(manager, &folder)?, &path)?);
    image(folder: PathBuf, path: String) =>
        json(files::image(&manager.at(&folder)?, &path)?);
];

pub fn find(name: &str) -> Option<Handler> {
    SHARED
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, handler)| *handler)
}
