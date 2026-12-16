use std::fmt::Display;
use std::path::{Path, PathBuf};

use serde::de::{Error as _, Visitor};
use serde::{Deserialize, Deserializer, Serialize, forward_to_deserialize_any};
use serde_json::Value;

use crate::Manager;
use crate::agent::{Answer, Decision, Payment, Permissions, Signals};
use crate::drive;
use crate::runtime::{LineStruck, StandingChange};
use crate::store::Engine;
use crate::study::Paper;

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

pub fn plain<T: Serialize, E: Display>(result: Result<T, E>) -> Reply {
    result.map_err(|error| error.to_string()).and_then(json)
}

pub fn named(folder: &Option<String>) -> Option<&Path> {
    folder.as_deref().filter(|f| !f.is_empty()).map(Path::new)
}

fn files(paths: Vec<String>) -> Vec<PathBuf> {
    paths.into_iter().map(PathBuf::from).collect()
}

fn camel(snake: &str) -> String {
    let mut words = snake.split('_');
    let mut out = words.next().unwrap_or_default().to_owned();
    for word in words {
        let (first, rest) = word.split_at(word.len().min(1));
        out.push_str(&first.to_ascii_uppercase());
        out.push_str(rest);
    }
    out
}

struct Missing<'a> {
    command: &'a str,
    key: &'a str,
}

impl<'de> Deserializer<'de> for Missing<'_> {
    type Error = serde_json::Error;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Self::Error> {
        Err(Self::Error::custom(format!(
            "command {} missing required key {}",
            self.command, self.key
        )))
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_none()
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct newtype_struct seq tuple
        tuple_struct map struct enum identifier ignored_any
    }
}

pub fn arg<'a, T: Deserialize<'a>>(
    args: &'a Value,
    command: &str,
    name: &str,
) -> Result<T, String> {
    let key = &camel(name);
    match args.get(key) {
        Some(value) => T::deserialize(value),
        None => T::deserialize(Missing { command, key }),
    }
    .map_err(|error| format!("invalid args `{key}` for command `{command}`: {error}"))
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

#[derive(Serialize)]
struct Words {
    shown: String,
    sent: String,
}

pub static SHARED: &[(&str, Handler)] = commands![manager;
    recent() => json(manager.recent());
    library() => json(manager.library());
    forget_folder(path: String) => plain(manager.forget_folder(Path::new(&path)));
    find_folders() => json(manager.find_folders());
    activity() => json(manager.activity());
    open_folder(path: String) => plain(manager.open_folder(Path::new(&path)));
    home(folder: Option<String>) => plain(manager.home_at(named(&folder)));
    visit_folder(path: String) => plain(manager.visit_folder(Path::new(&path)));
    workspaces() => json(manager.workspaces());
    lessons(folder: Option<String>) => plain(manager.lessons(named(&folder)));
    lesson_page(folder: Option<String>, session: String, before: Option<i64>, limit: usize) =>
        plain(manager.lesson_page(named(&folder), &session, before, limit.clamp(1, 400)));
    touch_session(folder: Option<String>, session: String) =>
        plain(manager.touch_session(named(&folder), &session));
    rename_session(folder: Option<String>, session: String, title: String) =>
        plain(manager.rename_session(named(&folder), &session, &title));
    window_state() => json(manager.window_state());
    set_window_state(value: Value) => {
        manager.set_window_state(value);
        json(())
    };
    set_up(folder: Option<String>) => plain(manager.set_up_at(named(&folder)));
    upgrade_folder(folder: Option<String>) => plain(manager.upgrade_folder_at(named(&folder)));
    new_folder(path: String) => plain(manager.new_folder(Path::new(&path)));
    setup() => json(manager.setup());
    replace_runtime() => json(manager.replace_runtime());
    keep_runtime() => json(manager.keep_runtime());
    account() => json(manager.account());
    set_payment(payment: Payment) => json(manager.set_payment(payment));
    set_permissions(permissions: Permissions) => plain(manager.set_permissions(permissions));
    sign_in() => plain(manager.sign_in());
    engine() => json(manager.engine());
    set_engine(engine: Engine) => json(manager.set_engine(engine));
    models() => json(manager.models());
    ask_models() => json(manager.ask_models());
    set_pick(model: String, effort: Option<String>) =>
        plain(manager.set_pick(&model, effort.as_deref()));
    session_models(folder: Option<String>, session: Option<String>, live: bool) =>
        json(manager.models_at(named(&folder), session.as_deref(), live));
    set_session_model(
        folder: Option<String>,
        session: Option<String>,
        live: bool,
        model: String,
        effort: Option<String>
    ) => plain(manager.set_model_at(
        named(&folder),
        session.as_deref(),
        live,
        &model,
        effort.as_deref(),
    ));
    open_session(
        resume: bool,
        folder: Option<String>,
        session: Option<String>,
        title: Option<String>
    ) => plain(manager.open_session_at(
        named(&folder),
        resume,
        session.as_deref(),
        title.as_deref(),
    ));
    send(text: String, signals: Option<Signals>) => plain(manager.send_beside(&text, signals));
    send_new_lesson(goal: String) => plain(manager.send_new_lesson(&goal));
    send_shown(shown: String, sent: String) => plain(manager.send_shown(&shown, &sent));
    interrupt() => plain(manager.interrupt());
    decide(id: String, decision: Decision) => plain(manager.decide(&id, decision));
    answer(id: String, answers: Vec<Answer>) => plain(manager.answer(&id, &answers));
    stop(stopped_at: Option<String>) => plain(manager.stop(stopped_at.as_deref()));
    turns() => plain(manager.saved_turns());
    plan(folder: Option<String>) => plain(manager.plan_at(named(&folder)));
    set_block_minutes(minutes: u32) => {
        manager.set_block_minutes(minutes);
        json(())
    };
    attach(folder: Option<String>, path: String, group: String) =>
        plain(manager.attach_at(named(&folder), Path::new(&path), &group));
    attach_bytes(folder: Option<String>, name: String, bytes: Vec<u8>, group: String) =>
        plain(manager.attach_bytes_at(named(&folder), &name, &bytes, &group));
    add_material(folder: Option<String>, paths: Vec<String>) =>
        plain(manager.add_material_at(named(&folder), &files(paths)));
    add_pasted_text(folder: Option<String>, text: String) =>
        plain(manager.add_pasted_text_at(named(&folder), &text));
    marks(folder: Option<String>) => plain(manager.marks_at(named(&folder)));
    strike(folder: Option<String>, session: Option<String>, answer: String, struck: bool) =>
        plain(manager.strike_at(named(&folder), session.as_deref(), &answer, struck));
    course_map(folder: Option<String>, target: Option<String>) =>
        plain(manager.course_map_at(named(&folder), target.as_deref()));
    strike_line(folder: Option<String>, asked: LineStruck) =>
        plain(manager.strike_line_at(named(&folder), &asked));
    standing(folder: Option<String>, change: Option<StandingChange>) =>
        plain(manager.standing_at(named(&folder), &change.unwrap_or_default()));
    logged_message(folder: Option<String>, event: String) =>
        plain(manager.message_at(named(&folder), &event));
    answers_only(folder: Option<String>) => plain(manager.answers_only_at(named(&folder)));
    material_list(folder: Option<String>) => plain(manager.material_list_at(named(&folder)));
    source(folder: Option<String>, path: String) =>
        plain(manager.source_at(named(&folder), &path));
    source_pdf(folder: Option<String>, path: String) => manager
        .source_pdf_at(named(&folder), &path)
        .map(Out::Bytes)
        .map_err(|error| error.to_string());
    open_file(folder: Option<String>, path: String) =>
        plain(manager.open_file_at(named(&folder), &path));
    image(folder: Option<String>, path: String) =>
        plain(manager.image_at(named(&folder), &path));
    paper_start(folder: Option<String>, paper: Paper, minutes: u32) =>
        plain(manager.paper_start_at(named(&folder), &paper, minutes));
    paper_end(folder: Option<String>, files: Vec<String>) =>
        plain(manager.paper_end_at(named(&folder), &self::files(files))
            .map(|words| words.map(|(shown, sent)| Words { shown, sent })));
    harness_next() => json(drive::next());
    harness_done(id: u64, result: Value) => plain(drive::done(id, &result));
    harness_write(name: String, value: Value) => plain(drive::write(&name, &value));
    harness_idle() => json(drive::dir().is_none() || !manager.busy());
];

pub fn find(name: &str) -> Option<Handler> {
    SHARED
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, handler)| *handler)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn arguments_are_named_as_the_pages_send_them() {
        assert_eq!(camel("folder"), "folder");
        let sent = json!({"stoppedAt": "the second line"});
        let stopped: Option<String> = arg(&sent, "stop", "stopped_at").unwrap();
        assert_eq!(stopped.as_deref(), Some("the second line"));
    }

    #[test]
    fn an_optional_argument_may_be_left_out_and_a_required_one_is_named_when_it_is() {
        let none: Option<String> = arg(&json!({}), "home", "folder").unwrap();
        assert_eq!(none, None);
        for error in [
            arg::<String>(&json!({}), "source", "path").unwrap_err(),
            arg::<Value>(&json!({}), "source", "path").unwrap_err(),
        ] {
            assert_eq!(
                error,
                "invalid args `path` for command `source`: command source missing required key path"
            );
        }
        assert_eq!(
            arg::<bool>(&json!({"live": 3}), "session_models", "live").unwrap_err(),
            "invalid args `live` for command `session_models`: invalid type: integer `3`, expected a boolean"
        );
    }

    #[test]
    fn a_folder_with_an_empty_name_is_no_folder() {
        assert_eq!(named(&Some(String::new())), None);
        assert_eq!(named(&Some("/a".into())), Some(Path::new("/a")));
    }

    #[test]
    fn a_reply_keeps_its_fields_in_the_order_they_are_declared() {
        let Ok(Out::Json(text)) = json(Words {
            shown: "a".into(),
            sent: "b".into(),
        }) else {
            panic!("a reply is JSON");
        };
        assert_eq!(text, r#"{"shown":"a","sent":"b"}"#);
    }
}
