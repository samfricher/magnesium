use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;

use crate::agent::{
    Account, AgentError, AgentEvent, AgentResult, Answer, Decision, EventSink, NoticeKind, Payment,
    Permissions, Signals, SourceSeen, StartOptions, WINDOW_SAYS, lock,
};
use crate::claude::{ClaudeCode, Conversation};
use crate::clock::now_ms;
use crate::files;
use crate::install::{self, RuntimeSetup};
use crate::models::{self, ModelOption, Pick};
use crate::plan::{self, Plan};
use crate::runtime::{self, Mark};
use crate::store::{FolderState, NotedTask, PaperSitting, SessionNote, Store, Turn};
use crate::study::{self, Home, Paper};

const MARK_LOOKS_MS: [u64; 6] = [0, 1_000, 2_500, 5_000, 10_000, 20_000];
const QUIET: Duration = Duration::from_secs(60 * 60);
const NOT_RUNNING: &str = "The tutor is not running. Send your message again to start it.";

#[derive(Default)]
struct Buffer {
    session: Option<String>,
    conversation: Option<String>,
    learner: String,
    tutor: Vec<String>,
    writing: String,
    clean: bool,
    ready: bool,
    ended: bool,
    title: Option<String>,
    signals: Option<Signals>,
    model: Option<String>,
    effort: Option<String>,
}

#[derive(Default)]
struct Inner {
    folder: Option<PathBuf>,
    conversation: Option<Conversation>,
    buffer: Arc<Mutex<Buffer>>,
}

impl Inner {
    fn going(&self) -> AgentResult<&Conversation> {
        let ended = lock(&self.buffer).ended;
        self.conversation
            .as_ref()
            .filter(|_| !ended)
            .ok_or_else(|| AgentError(NOT_RUNNING.into()))
    }
}

struct Sent {
    shown: String,
    sent: String,
    signals: Option<Signals>,
}

impl Sent {
    fn hand_to(&self, buffer: &Mutex<Buffer>) {
        let mut buffer = lock(buffer);
        buffer.learner.clone_from(&self.shown);
        buffer.signals.clone_from(&self.signals);
    }
}

struct Earlier {
    conversation: Conversation,
    buffer: Arc<Mutex<Buffer>>,
    generation: u64,
    after: u64,
    sent: Vec<Sent>,
}

#[derive(Default)]
struct Watch {
    seq: u64,
    marks_before: Option<HashMap<String, Mark>>,
    sent_ms: i64,
    sitting_ended: bool,
}

struct Desk {
    store: Arc<Store>,
    out: EventSink,
    inner: Mutex<Inner>,
    earlier: Mutex<Option<Earlier>>,
    current: Mutex<u64>,
    watch: Mutex<Watch>,
    seen: Mutex<Option<(PathBuf, Plan)>>,
}

pub struct Manager {
    desk: Arc<Desk>,
    harness: Arc<ClaudeCode>,
    started: AtomicU64,
    asking_models: Mutex<()>,
    quiet: Duration,
}

#[derive(Serialize)]
pub struct Struck {
    pub session: Option<String>,
    pub marks: Option<Vec<Mark>>,
    pub task: Option<NotedTask>,
}

#[derive(Serialize)]
pub struct Setup {
    pub runtime: RuntimeSetup,
    pub account: Account,
    pub payment: Payment,
    pub permissions: Permissions,
}

#[derive(Debug, Serialize)]
pub struct Opened {
    pub resumed: bool,
    pub turns: Vec<Turn>,
}

#[derive(Debug, Serialize)]
pub struct ModelChoice {
    pub models: Vec<ModelOption>,
    pub failed: bool,
    pub pick: Option<Pick>,
    pub not_offered: bool,
    pub waiting: Vec<String>,
    pub on: Option<On>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct On {
    pub model: String,
    pub effort: Option<String>,
    pub live: bool,
}

#[derive(Serialize)]
pub struct Words {
    pub shown: String,
    pub sent: String,
}

fn trimmed(text: Option<&str>) -> Option<String> {
    let text: String = text?.trim().chars().take(200).collect();
    (!text.is_empty()).then_some(text)
}

fn named_in(list: &[ModelOption], model: &str) -> String {
    models::find(list, model).map_or_else(|| model.to_owned(), |row| row.id().to_owned())
}

impl Desk {
    fn earlier_for(&self, after: u64) -> Option<Earlier> {
        lock(&self.earlier).take_if(|kept| kept.after == after)
    }

    fn waits_on(&self, after: u64) -> bool {
        lock(&self.earlier)
            .as_ref()
            .is_some_and(|kept| kept.after == after && !lock(&kept.buffer).ended)
    }

    fn fall_back(&self, after: u64) {
        let mut inner = lock(&self.inner);
        let Some(kept) = self.earlier_for(after) else {
            return;
        };
        *lock(&self.current) = kept.generation;
        let dead = inner.conversation.replace(kept.conversation);
        inner.buffer = kept.buffer;
        for message in &kept.sent {
            message.hand_to(&inner.buffer);
            if let Some(conversation) = &inner.conversation {
                let _ = conversation.send(&message.sent);
            }
        }
        drop(inner);
        if let Some(dead) = dead {
            dead.close();
        }
    }

    fn heard(
        self: &Arc<Self>,
        event: AgentEvent,
        folder: &Path,
        kept: &Mutex<Buffer>,
        generation: u64,
    ) {
        let current = lock(&self.current);
        let live = *current == generation;
        let unproven = live && self.waits_on(generation) && !lock(kept).ready;
        match &event {
            AgentEvent::TurnEnded { .. } if unproven => return,
            AgentEvent::Exited { .. } if unproven => {
                let desk = Arc::clone(self);
                std::thread::spawn(move || desk.fall_back(generation));
                return;
            }
            AgentEvent::Ready { .. } if live => {
                if let Some(proven) = self.earlier_for(generation) {
                    std::thread::spawn(move || proven.conversation.close());
                }
            }
            _ => {}
        }
        let mut buffer = lock(kept);
        let mut settling = None;
        let mut told = vec![event];
        match &mut told[0] {
            AgentEvent::Ready {
                session_id, model, ..
            } if !session_id.is_empty() => {
                self.began(folder, &mut buffer, session_id, model.as_deref(), live);
            }
            AgentEvent::Exited { expected, .. } => {
                buffer.ended = true;
                if live
                    && !*expected
                    && !buffer.ready
                    && let (Some(lesson), Some(conversation)) =
                        (&buffer.session, &buffer.conversation)
                {
                    self.store.conversation_over(folder, lesson, conversation);
                }
            }
            AgentEvent::Models { models } => {
                self.store.received_models(models.clone());
                let missing = buffer.model.as_ref().filter(|model| {
                    let list = models.as_ref();
                    list.is_some_and(|list| models::find(list, model).is_none())
                });
                told = missing.map(|m| self.not_offered(m)).into_iter().collect();
            }
            AgentEvent::TextDelta { text } => buffer.writing.push_str(text),
            AgentEvent::TextDone { text } => {
                buffer.writing.clear();
                buffer.tutor.push(text.clone());
            }
            AgentEvent::TurnEnded {
                ok, interrupted, ..
            } => {
                let turn = self.keep_turn(folder, &mut buffer, *ok, *interrupted);
                settling = Some((buffer.session.clone(), turn));
            }
            AgentEvent::SittingEnded => {
                if live {
                    lock(&self.watch).sitting_ended = true;
                }
                return;
            }
            _ => {}
        }
        drop(buffer);
        if !live {
            return;
        }
        told.into_iter().for_each(|event| (self.out)(event));
        if let Some((session, turn_ms)) = settling {
            let mut watch = lock(&self.watch);
            let settling = Settling {
                desk: Arc::clone(self),
                folder: folder.to_path_buf(),
                generation,
                seq: watch.seq,
                sent_ms: watch.sent_ms,
                before: watch.marks_before.take(),
                session,
                turn_ms,
                told: None,
                wished: None,
                closed: Vec::new(),
            };
            std::thread::spawn(move || settling.run());
        }
    }

    fn began(
        &self,
        folder: &Path,
        buffer: &mut Buffer,
        session_id: &mut String,
        model: Option<&str>,
        live: bool,
    ) {
        let conversation = session_id.clone();
        let lesson = buffer
            .session
            .get_or_insert_with(|| conversation.clone())
            .clone();
        session_id.clone_from(&lesson);
        buffer.conversation = Some(conversation.clone());
        buffer.ready = true;
        if let Some(model) = model {
            buffer.model = Some(named_in(&self.store.models().models, model));
        }
        if !live {
            return;
        }
        self.store
            .update(folder, |state| state.session_id = Some(lesson.clone()));
        self.store.note_session(folder, &lesson, |note| {
            note.began(&lesson, &conversation);
            note.opened_ms = Some(now_ms());
            if note.title.is_none() {
                note.title.clone_from(&buffer.title);
            }
            if buffer.model.is_some() {
                note.model.clone_from(&buffer.model);
                note.effort.clone_from(&buffer.effort);
            }
        });
    }

    fn not_offered(&self, model: &str) -> AgentEvent {
        let name = self
            .store
            .settings()
            .pick
            .filter(|pick| pick.model == model)
            .and_then(|pick| pick.name)
            .unwrap_or_else(|| model.to_owned());
        AgentEvent::Notice {
            kind: NoticeKind::Other,
            text: format!(
                "{name} is not offered on your account now, so this lesson may not start. Start a new session and pick another model on its first line."
            ),
        }
    }

    fn keep_turn(
        &self,
        folder: &Path,
        buffer: &mut Buffer,
        ok: bool,
        interrupted: bool,
    ) -> Option<i64> {
        let mut tutor = std::mem::take(&mut buffer.tutor);
        let unfinished = std::mem::take(&mut buffer.writing);
        if !unfinished.trim().is_empty() {
            tutor.push(unfinished);
        }
        let tutor = tutor.join("\n\n");
        let learner = std::mem::take(&mut buffer.learner);
        let signals = buffer.signals.take();
        let answered = !tutor.trim().is_empty();
        if !answered && (learner.trim().is_empty() || !(ok || interrupted)) {
            return None;
        }
        let ms = now_ms();
        let turn = Turn {
            session: buffer.session.clone()?,
            ms,
            learner,
            tutor,
            interrupted,
            signals,
            ..Turn::default()
        };
        self.store.append_turn(folder, &turn);
        Some(ms)
    }
}

struct Settling {
    desk: Arc<Desk>,
    folder: PathBuf,
    generation: u64,
    seq: u64,
    sent_ms: i64,
    before: Option<HashMap<String, Mark>>,
    session: Option<String>,
    turn_ms: Option<i64>,
    told: Option<NotedTask>,
    wished: Option<bool>,
    closed: Vec<String>,
}

impl Settling {
    fn run(mut self) {
        self.look_at_the_plan();
        self.look_at_the_lesson();
        self.look_at_the_closing();
        let late = self.look_for_marks();
        if late {
            self.look_at_the_lesson();
        }
        if late || self.closed.is_empty() {
            self.look_at_the_closing();
        }
        self.say_if_latest(AgentEvent::Settled);
    }

    fn say(&self, event: AgentEvent) {
        let live = *lock(&self.desk.current) == self.generation;
        if live {
            (self.desk.out)(event);
        }
    }

    fn is_latest(&self) -> bool {
        lock(&self.desk.watch).seq == self.seq && *lock(&self.desk.current) == self.generation
    }

    fn say_if_latest(&self, event: AgentEvent) {
        if self.is_latest() {
            self.say(event);
        }
    }

    fn keep(&self, found: serde_json::Value) {
        if let (Some(session), Some(ms)) = (&self.session, self.turn_ms) {
            self.desk.store.note_turn(&self.folder, session, ms, found);
        }
    }

    fn look_at_the_plan(&self) {
        let plan = plan::read(&self.folder);
        let before = lock(&self.desk.seen).replace((self.folder.clone(), plan.clone()));
        if before.is_some_and(|(folder, before)| folder == self.folder && before != plan) {
            self.say(AgentEvent::PlanChanged);
        }
    }

    fn look_at_the_lesson(&mut self) {
        if self.session.is_none() || !self.is_latest() {
            return;
        }
        let lesson = runtime::lesson(&self.folder, self.session.as_deref());
        let Some(lesson) = lesson.filter(|_| self.is_latest()) else {
            return;
        };
        let open = lesson.open_task;
        let posed = open.as_ref().is_some_and(|t| t.posed_at_ms >= self.sent_ms);
        let noted = NotedTask {
            check: open.as_ref().is_some_and(|task| task.check),
            task: open.map(|task| task.text),
        };
        if self.told.as_ref() != Some(&noted) {
            let NotedTask { task, check } = noted.clone();
            self.keep(json!({"noted": true, "task": task, "posed": posed, "check": check}));
            self.say_if_latest(AgentEvent::OpenTask {
                fallback: task.is_none(),
                task,
                posed,
                check,
            });
            self.told = Some(noted);
        }
        if self.wished != Some(lesson.answers_only) {
            self.wished = Some(lesson.answers_only);
            self.say_if_latest(AgentEvent::AnswersOnly {
                on: lesson.answers_only,
            });
        }
    }

    fn look_at_the_closing(&mut self) {
        if !self.is_latest() || !lock(&self.desk.watch).sitting_ended {
            return;
        }
        let lines = runtime::closing(&self.folder, self.sent_ms);
        if let Some(lines) = lines.filter(|lines| *lines != self.closed) {
            self.keep(json!({ "closing": lines }));
            self.closed.clone_from(&lines);
            self.say(AgentEvent::Closing { lines });
        }
    }

    fn look_for_marks(&mut self) -> bool {
        let Some(mut before) = self.before.take() else {
            return false;
        };
        let mut read = false;
        let mut waited = 0;
        for at in MARK_LOOKS_MS {
            std::thread::sleep(Duration::from_millis(at - waited));
            waited = at;
            if !self.is_latest() {
                return false;
            }
            let Some(rows) = runtime::marks(&self.folder) else {
                continue;
            };
            read = true;
            let mut fresh = Vec::new();
            for mark in rows {
                if before.get(&mark.id) == Some(&mark) {
                    continue;
                }
                match before.get_mut(&mark.id) {
                    None => fresh.push(mark),
                    Some(was) => {
                        let quiet = was.same_answer(&mark);
                        was.clone_from(&mark);
                        self.say(AgentEvent::Marked { mark, quiet });
                    }
                }
            }
            if !fresh.is_empty() {
                let ids: Vec<&str> = fresh.iter().map(|mark| mark.id.as_str()).collect();
                self.keep(json!({ "mark_ids": ids }));
                for mark in fresh {
                    self.say(AgentEvent::Marked { mark, quiet: false });
                }
                return at > 0;
            }
        }
        if read {
            self.keep(json!({"mark_ids": []}));
        }
        false
    }
}

impl Manager {
    pub fn new(store: Arc<Store>, harness: Arc<ClaudeCode>, sink: EventSink) -> Self {
        Self {
            desk: Arc::new(Desk {
                store,
                out: sink,
                inner: Mutex::default(),
                earlier: Mutex::default(),
                current: Mutex::default(),
                watch: Mutex::default(),
                seen: Mutex::default(),
            }),
            harness,
            started: AtomicU64::new(0),
            asking_models: Mutex::new(()),
            quiet: QUIET,
        }
    }

    pub fn with_quiet(mut self, quiet: Duration) -> Self {
        self.quiet = quiet;
        self
    }

    pub fn store(&self) -> &Store {
        &self.desk.store
    }

    pub fn window_state(&self) -> Option<serde_json::Value> {
        self.store().settings().window
    }

    pub fn transcript_file(&self, folder: &Path) -> PathBuf {
        self.store().transcript_file(folder)
    }

    pub fn shareable_at(&self, folder: Option<&Path>, path: &str) -> AgentResult<PathBuf> {
        files::shareable(&study::enclosing_root(&self.at(folder)?), path).map_err(AgentError)
    }

    pub fn attach_bytes_at(
        &self,
        folder: Option<&Path>,
        name: &str,
        bytes: &[u8],
        group: &str,
    ) -> AgentResult<String> {
        files::hand_in_bytes(&self.at(folder)?, group, name, bytes).map_err(AgentError)
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        lock(&self.desk.inner)
    }

    pub fn models(&self) -> ModelChoice {
        let list = self.store().models();
        let pick = self.store().settings().pick;
        let offered = |pick: &Pick| models::find(&list.models, &pick.model).is_some();
        ModelChoice {
            not_offered: !list.models.is_empty() && !pick.as_ref().is_none_or(offered),
            waiting: models::waiting(&list.models),
            models: list.models,
            failed: list.failed,
            pick,
            on: None,
        }
    }

    pub fn ask_models(&self) -> ModelChoice {
        let _one = lock(&self.asking_models);
        let kept = self.store().models();
        let fresh = !kept.models.is_empty()
            && !kept.failed
            && kept.at_ms.is_some_and(|at| now_ms() - at < 30_000);
        if !fresh {
            let listed = self.harness.models(self.store().settings().payment);
            self.store().received_models(listed);
        }
        self.models()
    }

    pub fn set_pick(&self, model: &str, effort: Option<&str>) -> AgentResult<ModelChoice> {
        let pick = self.checked_pick(model, effort)?;
        self.store().set(|all| all.pick = Some(pick));
        Ok(self.models())
    }

    fn checked_pick(&self, model: &str, effort: Option<&str>) -> AgentResult<Pick> {
        let effort = effort.filter(|e| !e.is_empty());
        if !models::usable_model(model) || effort.is_some_and(|e| !models::usable_effort(e)) {
            return Err(AgentError("That model cannot be picked.".into()));
        }
        let list = self.store().models().models;
        let row = models::find(&list, model);
        if !list.is_empty() && row.is_none() {
            return Err(AgentError(
                "That model is not on the agent's list now.".into(),
            ));
        }
        if let (Some(row), Some(effort)) = (row, effort)
            && !row.efforts.iter().any(|level| level == effort)
        {
            return Err(AgentError(format!(
                "{} does not take that effort.",
                row.name
            )));
        }
        let id = named_in(&list, model);
        let name = match models::find(&list, &id).or(row) {
            Some(row) => Some(row.name.clone()),
            None => {
                let kept = self.store().settings().pick.filter(|pick| pick.model == id);
                kept.and_then(|pick| pick.name)
            }
        };
        Ok(Pick {
            model: id,
            name,
            effort: effort.map(str::to_owned),
        })
    }

    pub fn models_at(
        &self,
        folder: Option<&Path>,
        session: Option<&str>,
        live: bool,
    ) -> ModelChoice {
        let mut choice = self.models();
        if let Ok(folder) = self.at(folder) {
            let session = session.filter(|id| !id.is_empty());
            choice.on = match self.on_running(&folder, session, live, None) {
                Some((_, on)) => on,
                None => session.and_then(|id| {
                    let note = self.store().folder(&folder).sessions.remove(id)?;
                    Some(On {
                        model: note.model?,
                        effort: note.effort,
                        live: false,
                    })
                }),
            };
        }
        choice
    }

    pub fn set_model_at(
        &self,
        folder: Option<&Path>,
        session: Option<&str>,
        live: bool,
        model: &str,
        effort: Option<&str>,
    ) -> AgentResult<ModelChoice> {
        let pick = self.checked_pick(model, effort)?;
        let folder = self.at(folder)?;
        let session = session.filter(|id| !id.is_empty());
        if let Some((changed, _)) = self.on_running(&folder, session, live, Some(&pick)) {
            changed?;
        } else if let Some(id) = session {
            self.store().note_session(&folder, id, |note| {
                note.model = Some(pick.model.clone());
                note.effort.clone_from(&pick.effort);
            });
        }
        self.store().set(|all| all.pick = Some(pick));
        Ok(self.models_at(Some(&folder), session, live))
    }

    fn on_running(
        &self,
        folder: &Path,
        session: Option<&str>,
        live: bool,
        pick: Option<&Pick>,
    ) -> Option<(AgentResult<()>, Option<On>)> {
        let inner = self.inner();
        let ours = match session {
            Some(id) => lock(&inner.buffer).session.as_deref() == Some(id),
            None => live,
        };
        if !ours || inner.folder.as_deref() != Some(folder) {
            return None;
        }
        let conversation = inner.going().ok()?;
        let changed =
            pick.map(|pick| conversation.change_model(&pick.model, pick.effort.as_deref()));
        let (changed, applied) = match changed {
            Some(Ok(applied)) => (Ok(()), Some(applied)),
            Some(Err(error)) => (Err(error), conversation.applied().ok()),
            None => (Ok(()), conversation.applied().ok()),
        };
        let mut buffer = lock(&inner.buffer);
        if let Some(applied) = applied {
            buffer.model = Some(named_in(&self.store().models().models, &applied.model));
        }
        if let (Some(pick), Ok(())) = (pick, &changed) {
            buffer.effort.clone_from(&pick.effort);
        }
        let on = buffer.model.clone().map(|model| On {
            model,
            effort: buffer.effort.clone(),
            live: true,
        });
        if let (Some(id), Some(on)) = (&buffer.session, &on) {
            self.store().note_session(folder, id, |note| {
                note.model = Some(on.model.clone());
                note.effort.clone_from(&on.effort);
            });
        }
        Some((changed, on))
    }

    fn start_on(
        &self,
        saved: &FolderState,
        lesson: Option<&str>,
    ) -> (Option<String>, Option<String>) {
        if let Some(id) = lesson {
            let note = saved.sessions.get(id).cloned().unwrap_or_default();
            return (note.model, note.effort);
        }
        let Some(pick) = self.store().settings().pick else {
            return (None, None);
        };
        let list = self.store().models().models;
        match models::find(&list, &pick.model) {
            Some(row) => (
                Some(pick.model),
                pick.effort.filter(|e| row.efforts.contains(e)),
            ),
            None if list.is_empty() => (Some(pick.model), pick.effort),
            None => (None, None),
        }
    }

    fn make_current(&self) -> (u64, u64) {
        let generation = self.started.fetch_add(1, Ordering::SeqCst) + 1;
        let before = std::mem::replace(&mut *lock(&self.desk.current), generation);
        (generation, before)
    }

    fn close_earlier(&self) {
        let kept = lock(&self.desk.earlier).take();
        if let Some(kept) = kept {
            kept.conversation.close();
        }
    }

    fn close_conversation(&self, inner: &mut Inner) {
        self.make_current();
        if let Some(conversation) = inner.conversation.take() {
            conversation.close();
        }
        self.close_earlier();
    }

    fn leave_for(&self, inner: &mut Inner, folder: Option<PathBuf>) {
        self.close_conversation(inner);
        *inner = Inner {
            folder,
            ..Inner::default()
        };
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.inner().folder.clone()
    }

    pub fn at(&self, folder: Option<&Path>) -> AgentResult<PathBuf> {
        match folder {
            Some(path) => path
                .canonicalize()
                .ok()
                .filter(|p| p.is_dir())
                .ok_or_else(|| AgentError("That folder is not there any more.".into())),
            None => self
                .folder()
                .ok_or_else(|| AgentError("Open a space first.".into())),
        }
    }

    pub fn visit_folder(&self, path: &Path) -> AgentResult<Home> {
        let folder = self.at(Some(path))?;
        self.store().opened(&folder);
        Ok(study::home(&folder, self.store()))
    }

    pub fn touch_session(&self, folder: &Path, session: &str) {
        self.store().opened(folder);
        self.store()
            .note_session(folder, session, |note| note.opened_ms = Some(now_ms()));
    }

    pub fn rename_session(&self, folder: &Path, session: &str, title: &str) {
        if let Some(title) = trimmed(Some(title)) {
            self.store()
                .note_session(folder, session, |note| note.title = Some(title));
        }
    }

    pub fn forget_folder(&self, path: &Path) {
        let folder = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut inner = self.inner();
        if inner.folder.as_deref() == Some(folder.as_path()) {
            self.leave_for(&mut inner, None);
        }
        drop(inner);
        self.store().forget(&folder);
    }

    pub fn open_folder(&self, path: &Path) -> AgentResult<Home> {
        let folder = self.at(Some(path))?;
        self.leave_for(&mut self.inner(), Some(folder.clone()));
        self.store().opened(&folder);
        Ok(study::home(&folder, self.store()))
    }

    pub fn new_folder(&self, path: &Path) -> AgentResult<Home> {
        if path.exists() {
            return Err(AgentError(
                "A file or folder with that name is already there.".into(),
            ));
        }
        std::fs::create_dir_all(path)
            .map_err(|e| AgentError(format!("The folder could not be made: {e}.")))?;
        self.open_folder(path)
    }

    pub fn strike(
        &self,
        folder: &Path,
        session: Option<String>,
        answer: &str,
        struck: bool,
    ) -> AgentResult<Struck> {
        let answered_in = runtime::strike(folder, answer, struck).map_err(AgentError)?;
        let session = session.or(answered_in);
        let task = session.as_deref().and_then(|session| {
            let open = runtime::lesson(folder, Some(session))?.open_task;
            let check = open.as_ref().is_some_and(|task| task.check);
            let task = open.map(|task| task.text);
            if let Some(turn) = self.store().turns(folder, session).last() {
                let posed = turn.posed && turn.task == task;
                let noted = json!({"noted": true, "task": task, "posed": posed, "check": check});
                self.store().note_turn(folder, session, turn.ms, noted);
            }
            Some(NotedTask { task, check })
        });
        Ok(Struck {
            marks: runtime::marks(folder),
            session,
            task,
        })
    }

    pub fn setup(&self) -> Setup {
        Setup {
            runtime: install::check(),
            account: self.account(),
            payment: self.store().settings().payment,
            permissions: self.store().settings().permissions,
        }
    }

    pub fn account(&self) -> Account {
        self.harness.account(self.store().settings().payment)
    }

    pub fn set_payment(&self, payment: Payment) -> Account {
        self.store().set(|all| all.payment = payment);
        self.harness.account(payment)
    }

    pub fn set_permissions(&self, permissions: Permissions) -> AgentResult<()> {
        self.store().set(|all| all.permissions = permissions);
        match self.inner().going() {
            Ok(conversation) => conversation.set_permissions(permissions),
            Err(_) => Ok(()),
        }
    }

    pub fn sign_in(&self) -> AgentResult<()> {
        self.harness.sign_in(self.store().settings().payment)
    }

    pub fn open_session(&self, resume: bool) -> AgentResult<Opened> {
        self.open_session_at(None, resume, None, None)
    }

    pub fn open_session_at(
        &self,
        folder: Option<&Path>,
        resume: bool,
        session: Option<&str>,
        title: Option<&str>,
    ) -> AgentResult<Opened> {
        let folder = self.at(folder)?;
        let chosen = session.filter(|id| resume && !id.is_empty());
        let title = trimmed(title);
        self.prepare(&folder);
        let mut inner = self.inner();
        if inner.folder.as_deref() != Some(folder.as_path()) {
            self.leave_for(&mut inner, Some(folder.clone()));
        }
        self.store().opened(&folder);
        self.store().update(&folder, |state| {
            let other = chosen.is_some_and(|id| state.session_id.as_deref() != Some(id));
            if !resume || other {
                state.session_id = chosen.map(str::to_owned);
                state.stopped_at = None;
                state.stopped_ms = None;
            }
        });
        let lesson = self.store().folder(&folder).session_id;
        if let Some(id) = &lesson {
            self.store().note_session(&folder, id, |note| {
                if chosen.is_some() {
                    note.opened_ms = Some(now_ms());
                }
                if note.title.is_none() {
                    note.title.clone_from(&title);
                }
            });
        }
        let running = lock(&inner.buffer).session.clone();
        let goes_on = resume
            && inner.going().is_ok()
            && chosen.is_none_or(|id| running.as_deref() == Some(id));
        let lesson = if goes_on { running } else { lesson };
        if !goes_on {
            self.close_conversation(&mut inner);
            inner.buffer = Arc::new(Mutex::new(Buffer {
                session: lesson.clone(),
                title: title.clone(),
                ended: true,
                ..Buffer::default()
            }));
            self.start_in(&mut inner, &folder, lesson.clone(), title, HashSet::new())?;
        }
        Ok(Opened {
            resumed: goes_on || lesson.is_some(),
            turns: lesson
                .map(|id| self.store().turns(&folder, &id))
                .unwrap_or_default(),
        })
    }

    fn prepare(&self, folder: &Path) {
        let root = study::enclosing_root(folder);
        let version = runtime::program().and_then(|program| runtime::version_of(&program));
        if version.is_some()
            && root.join(".magnesium").is_dir()
            && self.store().folder(folder).prepared_by != version
            && runtime::init(&root).is_ok()
        {
            self.store()
                .update(folder, |state| state.prepared_by = version);
        }
    }

    fn is_over(&self, folder: &Path, lesson: &str, note: &SessionNote) -> bool {
        let quiet = i64::try_from(self.quiet.as_millis()).unwrap_or(i64::MAX);
        note.is_over(lesson, self.store().last_turn_ms(folder, lesson), quiet)
    }

    fn start_in(
        &self,
        inner: &mut Inner,
        folder: &Path,
        lesson: Option<String>,
        title: Option<String>,
        allowed: HashSet<String>,
    ) -> AgentResult<()> {
        let saved = self.store().folder(folder);
        let resume = lesson.as_deref().and_then(|lesson| {
            let note = saved.sessions.get(lesson).cloned().unwrap_or_default();
            (!self.is_over(folder, lesson, &note)).then(|| note.conversation(lesson).to_owned())
        });
        let (model, effort) = self.start_on(&saved, lesson.as_deref());
        let buffer = Arc::new(Mutex::new(Buffer {
            session: lesson.clone(),
            conversation: resume.clone(),
            title,
            model: model.clone(),
            effort: effort.clone(),
            clean: resume.is_none(),
            ..Buffer::default()
        }));
        self.close_earlier();
        let (generation, before) = self.make_current();
        let options = StartOptions {
            folder: folder.to_path_buf(),
            lesson,
            resume,
            allowed,
            payment: self.store().settings().payment,
            model,
            effort,
            permissions: self.store().settings().permissions,
        };
        let sink = {
            let (desk, buffer) = (Arc::clone(&self.desk), Arc::clone(&buffer));
            let folder = folder.to_path_buf();
            Arc::new(move |event| desk.heard(event, &folder, &buffer, generation))
        };
        let conversation = self.harness.start(options, sink).inspect_err(|_| {
            *lock(&self.desk.current) = before;
        })?;
        if let Some(replaced) = inner.conversation.replace(conversation) {
            replaced.close();
        }
        inner.buffer = buffer;
        Ok(())
    }

    fn go_on_clean_after_a_break(&self, inner: &mut Inner) {
        let Some(folder) = inner.folder.clone() else {
            return;
        };
        let (lesson, title) = {
            let buffer = lock(&inner.buffer);
            match &buffer.session {
                Some(lesson) if !buffer.ended && (buffer.ready || !buffer.clean) => {
                    (lesson.clone(), buffer.title.clone())
                }
                _ => return,
            }
        };
        let note = self.store().folder(&folder).sessions.remove(&lesson);
        if !self.is_over(&folder, &lesson, &note.unwrap_or_default()) {
            return;
        }
        let Some(conversation) = inner.conversation.take_if(|kept| !kept.at_work()) else {
            return;
        };
        let generation = *lock(&self.desk.current);
        let buffer = Arc::clone(&inner.buffer);
        let allowed = conversation.allowed();
        if self
            .start_in(inner, &folder, Some(lesson), title, allowed)
            .is_err()
        {
            inner.conversation = Some(conversation);
            return;
        }
        let current = lock(&self.desk.current);
        let kept = Earlier {
            conversation,
            buffer,
            generation,
            after: *current,
            sent: Vec::new(),
        };
        if lock(&inner.buffer).ready {
            drop(current);
            kept.conversation.close();
        } else {
            *lock(&self.desk.earlier) = Some(kept);
        }
    }

    fn start_again_if_it_ended(&self, inner: &mut Inner) -> AgentResult<()> {
        let (ended, lesson, title) = {
            let buffer = lock(&inner.buffer);
            (buffer.ended, buffer.session.clone(), buffer.title.clone())
        };
        match inner.folder.clone() {
            Some(folder) if lesson.is_some() && (ended || inner.conversation.is_none()) => {
                self.start_in(inner, &folder, lesson, title, HashSet::new())
            }
            _ => Ok(()),
        }
    }

    fn send_as(&self, shown: &str, sent: &str, signals: Option<Signals>) -> AgentResult<()> {
        let message = Sent {
            shown: shown.to_owned(),
            sent: sent.to_owned(),
            signals,
        };
        let (buffer, folder) = {
            let mut inner = self.inner();
            self.go_on_clean_after_a_break(&mut inner);
            self.start_again_if_it_ended(&mut inner)?;
            (Arc::clone(&inner.buffer), inner.folder.clone())
        };
        message.hand_to(&buffer);
        if let Some(folder) = &folder {
            self.watch(folder);
        }
        let inner = self.inner();
        if !Arc::ptr_eq(&buffer, &inner.buffer) {
            message.hand_to(&inner.buffer);
        }
        let generation = *lock(&self.desk.current);
        let waiting = match lock(&self.desk.earlier).as_mut() {
            Some(kept) if kept.after == generation => {
                kept.sent.push(message);
                true
            }
            _ => false,
        };
        let sent = inner
            .going()
            .and_then(|conversation| conversation.send(sent));
        drop(inner);
        if sent.is_err() && waiting {
            self.desk.fall_back(generation);
            return Ok(());
        }
        sent
    }

    fn watch(&self, folder: &Path) {
        let rows = runtime::marks(folder);
        let before = rows.map(|rows| rows.into_iter().map(|row| (row.id.clone(), row)).collect());
        {
            let mut watch = lock(&self.desk.watch);
            *watch = Watch {
                seq: watch.seq + 1,
                marks_before: before,
                sent_ms: now_ms(),
                sitting_ended: false,
            };
        }
        let mut seen = lock(&self.desk.seen);
        if seen.as_ref().is_none_or(|(seen, _)| seen != folder) {
            *seen = Some((folder.to_path_buf(), plan::read(folder)));
        }
    }

    pub fn send(&self, text: &str) -> AgentResult<()> {
        self.send_beside(text, None)
    }

    pub fn send_beside(&self, text: &str, signals: Option<Signals>) -> AgentResult<()> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        if signals.is_none() && text.starts_with('/') && !text.contains(WINDOW_SAYS) {
            return self.send_as(text, text, None);
        }
        let signals = signals.unwrap_or_default();
        signals.check()?;
        self.send_as(text, &signals.after(text), Some(signals))
    }

    pub fn send_shown(&self, shown: &str, sent: &str) -> AgentResult<()> {
        self.send_as(shown, sent, None)
    }

    pub fn send_new_lesson(&self, goal: &str) -> AgentResult<()> {
        let goal = goal.trim();
        if goal.is_empty() {
            return Ok(());
        }
        self.send_as(goal, &format!("/magnesium:learn {goal}"), None)
    }

    pub fn interrupt(&self) -> AgentResult<()> {
        self.inner().going()?.interrupt()
    }

    pub fn decide(&self, id: &str, decision: Decision) -> AgentResult<()> {
        self.inner().going()?.decide(id, decision)
    }

    pub fn answer(&self, id: &str, answers: &[Answer]) -> AgentResult<()> {
        self.inner().going()?.answer(id, answers)
    }

    pub fn stop(&self, stopped_at: Option<&str>) -> AgentResult<()> {
        let folder = self.at(None)?;
        let line = stopped_at.map(str::trim).filter(|line| !line.is_empty());
        self.store().update(&folder, |state| {
            state.stopped_at = line.map(str::to_owned);
            state.stopped_ms = Some(now_ms());
        });
        self.shut_down();
        Ok(())
    }

    pub fn shut_down(&self) {
        self.close_conversation(&mut self.inner());
    }

    pub fn paper_start(&self, folder: &Path, paper: Paper, minutes: u32) -> PaperSitting {
        let root = study::enclosing_root(folder);
        let path = paper.path.clone();
        let sitting = PaperSitting {
            target: paper.target,
            name: paper.name,
            path: Some(paper.path),
            minutes: minutes.clamp(1, 600),
            started_ms: now_ms(),
        };
        self.store()
            .update(folder, |state| state.paper = Some(sitting.clone()));
        let _ = files::open(&root, &path);
        sitting
    }

    pub fn paper_end(&self, folder: &Path, work: &[PathBuf]) -> Result<Option<Words>, String> {
        let Some(sitting) = self.store().folder(folder).paper else {
            return Ok(None);
        };
        let copied = work
            .iter()
            .map(|source| files::hand_in(folder, &sitting.name, source))
            .collect::<Result<Vec<_>, _>>()?;
        self.store().update(folder, |state| state.paper = None);
        if copied.is_empty() {
            return Ok(None);
        }
        let used = ((now_ms() - sitting.started_ms) / 60_000).max(0);
        let shown = format!(
            "Mark my {}. I used {} of {} minutes. My work: {}",
            sitting.name,
            used.min(i64::from(sitting.minutes) * 3),
            sitting.minutes,
            copied.join(", ")
        );
        let closed = Signals {
            source: Some(SourceSeen::Closed),
            ..Signals::default()
        };
        let sent = closed.after(&format!("/magnesium:papers {shown}"));
        Ok(Some(Words { shown, sent }))
    }
}
