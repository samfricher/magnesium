use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{AgentError, Answer, Decision, Payment, Permissions, Signals};
use crate::runtime::{self, LineStruck, StandingChange};
use crate::study::{self, Paper};
use crate::{Manager, files, find, material, paths, plan, workspace};

#[derive(Debug)]
pub enum Out {
    Json(String),
    Bytes(Vec<u8>),
}

pub type Reply = Result<Out, String>;
pub type Handler<Host = Manager> = fn(&Host, &Value) -> Reply;

impl From<AgentError> for String {
    fn from(error: AgentError) -> Self {
        error.0
    }
}

pub fn json<T: Serialize>(value: T) -> Reply {
    serde_json::to_string(&value)
        .map(Out::Json)
        .map_err(|error| error.to_string())
}

pub fn named(folder: &Option<String>) -> Option<&Path> {
    folder.as_deref().filter(|f| !f.is_empty()).map(Path::new)
}

fn at(manager: &Manager, folder: Option<String>) -> Result<PathBuf, String> {
    Ok(manager.at(named(&folder))?)
}

fn root(manager: &Manager, folder: Option<String>) -> Result<PathBuf, String> {
    Ok(study::enclosing_root(&at(manager, folder)?))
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
    ($host:ident; $($name:ident($($arg:ident: $kind:ty),*) => $reply:expr;)*) => {
        &[$((stringify!($name), |$host, args| {
            let _ = ($host, args);
            $(let $arg: $kind = $crate::commands::arg(args, stringify!($name), stringify!($arg))?;)*
            $reply
        }),)*]
    };
}

#[allow(non_snake_case)]
pub static SHARED: &[(&str, Handler)] = commands![manager;
    forget_folder(path: PathBuf) => {
        manager.forget_folder(&path);
        json(())
    };
    find_folders() => {
        let found = find::study_folders(&paths::home(), Duration::from_secs(6));
        json(manager.store().add_folders(&found))
    };
    home(folder: Option<String>) =>
        json(study::home(&at(manager, folder)?, manager.store()));
    visit_folder(path: PathBuf) => json(manager.visit_folder(&path)?);
    workspaces() => json(workspace::workspaces(manager.store()));
    lessons(folder: Option<String>) =>
        json(workspace::lessons(manager.store(), &at(manager, folder)?));
    lesson_page(folder: Option<String>, session: String, before: Option<i64>, limit: usize) => {
        let folder = at(manager, folder)?;
        json(manager.store().page(&folder, &session, before, limit.clamp(1, 400)))
    };
    touch_session(folder: Option<String>, session: String) => {
        manager.touch_session(&at(manager, folder)?, &session);
        json(())
    };
    rename_session(folder: Option<String>, session: String, title: String) => {
        manager.rename_session(&at(manager, folder)?, &session, &title);
        json(())
    };
    window_state() => json(manager.window_state());
    set_window_state(value: Value) => {
        manager.store().set(|all| all.window = Some(value));
        json(())
    };
    set_up(folder: Option<String>) => {
        let folder = at(manager, folder)?;
        runtime::init(&folder)
            .map_err(|e| format!("Magnesium could not set this space up: {e}."))?;
        json(study::home(&folder, manager.store()))
    };
    new_folder(path: PathBuf) => json(manager.new_folder(&path)?);
    setup() => json(manager.setup());
    account() => json(manager.account());
    set_payment(payment: Payment) => json(manager.set_payment(payment));
    set_permissions(permissions: Permissions) => json(manager.set_permissions(permissions)?);
    sign_in() => json(manager.sign_in()?);
    models() => json(manager.models());
    ask_models() => json(manager.ask_models());
    set_pick(model: String, effort: Option<String>) =>
        json(manager.set_pick(&model, effort.as_deref())?);
    session_models(folder: Option<String>, session: Option<String>, live: bool) =>
        json(manager.models_at(named(&folder), session.as_deref(), live));
    set_session_model(
        folder: Option<String>,
        session: Option<String>,
        live: bool,
        model: String,
        effort: Option<String>
    ) => json(manager.set_model_at(
        named(&folder),
        session.as_deref(),
        live,
        &model,
        effort.as_deref(),
    )?);
    open_session(
        resume: bool,
        folder: Option<String>,
        session: Option<String>,
        title: Option<String>
    ) => json(manager.open_session_at(
        named(&folder),
        resume,
        session.as_deref(),
        title.as_deref(),
    )?);
    send(text: String, signals: Option<Signals>) => json(manager.send_beside(&text, signals)?);
    send_new_lesson(goal: String) => json(manager.send_new_lesson(&goal)?);
    send_shown(shown: String, sent: String) => json(manager.send_shown(&shown, &sent)?);
    interrupt() => json(manager.interrupt()?);
    decide(id: String, decision: Decision) => json(manager.decide(&id, decision)?);
    answer(id: String, answers: Vec<Answer>) => json(manager.answer(&id, &answers)?);
    stop(stoppedAt: Option<String>) => json(manager.stop(stoppedAt.as_deref())?);
    plan(folder: Option<String>) => json(plan::read(&at(manager, folder)?));
    set_block_minutes(minutes: u32) => {
        let minutes = Some(minutes.clamp(5, 240));
        manager.store().set(|all| all.block_minutes = minutes);
        json(())
    };
    attach(folder: Option<String>, path: PathBuf, group: String) =>
        json(files::hand_in(&at(manager, folder)?, &group, &path)?);
    attach_bytes(folder: Option<String>, name: String, bytes: Vec<u8>, group: String) =>
        json(manager.attach_bytes_at(named(&folder), &name, &bytes, &group)?);
    add_material(folder: Option<String>, paths: Vec<PathBuf>) =>
        json(material::add(&root(manager, folder)?, &paths));
    add_pasted_text(folder: Option<String>, text: String) =>
        json(material::add_text(&root(manager, folder)?, &text)?);
    marks(folder: Option<String>) => json(runtime::marks(&at(manager, folder)?));
    strike(folder: Option<String>, session: Option<String>, answer: String, struck: bool) =>
        json(manager.strike(&at(manager, folder)?, session, &answer, struck)?);
    course_map(folder: Option<String>, target: Option<String>) =>
        json(runtime::course_map(&at(manager, folder)?, target.as_deref()));
    strike_line(folder: Option<String>, asked: LineStruck) =>
        json(runtime::strike_line(&at(manager, folder)?, &asked)?);
    standing(folder: Option<String>, change: Option<StandingChange>) =>
        json(runtime::standing(&at(manager, folder)?, &change.unwrap_or_default())?);
    logged_message(folder: Option<String>, event: String) =>
        json(runtime::message(&at(manager, folder)?, &event)?);
    answers_only(folder: Option<String>) => {
        let lesson = runtime::lesson(&at(manager, folder)?, None);
        json(lesson.is_some_and(|lesson| lesson.answers_only))
    };
    material_list(folder: Option<String>) => json(material::list(&root(manager, folder)?));
    source(folder: Option<String>, path: String) =>
        json(files::source(&root(manager, folder)?, &path)?);
    source_pdf(folder: Option<String>, path: String) =>
        files::source_pdf(&root(manager, folder)?, &path).map(Out::Bytes);
    open_file(folder: Option<String>, path: String) =>
        json(files::open(&root(manager, folder)?, &path)?);
    image(folder: Option<String>, path: String) =>
        json(files::image(&at(manager, folder)?, &path)?);
    paper_start(folder: Option<String>, paper: Paper, minutes: u32) =>
        json(manager.paper_start(&at(manager, folder)?, paper, minutes));
    paper_end(folder: Option<String>, files: Vec<PathBuf>) =>
        json(manager.paper_end(&at(manager, folder)?, &files)?);
];

pub fn find(name: &str) -> Option<Handler> {
    SHARED
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, handler)| *handler)
}
