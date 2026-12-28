use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;

use crate::agent::{
    Account, AgentEvent, Answer, Decision, EventSink, NoticeKind, Payment, Permissions, Signals,
    StartOptions, WINDOW_SAYS, lock,
};
use crate::claude::{ClaudeCode, Conversation};
use crate::clock::now_ms;
use crate::files;
use crate::install::{self, RuntimeSetup};
use crate::models::{self, ModelOption, Pick};
use crate::plan::{self, Plan};
use crate::runtime::{self, Lesson, Mark, OpenTask, Stamp};
use crate::store::{FolderState, NotedTask, SessionNote, Store, Turn};
use crate::study::{self, Home};

const MARK_LOOKS_MS: [u64; 13] = [
    0, 50, 100, 1_000, 1_100, 2_500, 2_600, 5_000, 5_100, 10_000, 10_100, 20_000, 20_100,
];
const QUIET: Duration = Duration::from_secs(60 * 60);
const NOT_RUNNING: &str = "The tutor is not running. Send your message again to start it.";

#[derive(Default)]
struct Buffer {
    session: Option<String>,
    conversation: Option<String>,
    learner: String,
    tutor: Vec<String>,
    writing: String,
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
    fn going(&self) -> Result<&Conversation, String> {
        let ended = lock(&self.buffer).ended;
        self.conversation
            .as_ref()
            .filter(|_| !ended)
            .ok_or_else(|| NOT_RUNNING.to_owned())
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
struct Marks {
    known: Option<HashMap<String, Mark>>,
    given: Vec<String>,
}

#[derive(Default)]
struct Watch {
    marks: Arc<Mutex<Marks>>,
    sent_ms: i64,
    record_written: bool,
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
    looking: Mutex<()>,
    look_waits: AtomicBool,
    marked: Mutex<Option<Marked>>,
}

struct Marked {
    folder: PathBuf,
    stamp: Stamp,
    rows: Vec<Mark>,
}

pub struct Manager {
    desk: Arc<Desk>,
    harness: Arc<ClaudeCode>,
    started: AtomicU64,
    asking_models: Mutex<()>,
    quiet: Duration,
}

#[derive(Serialize)]
pub struct Setup {
    pub runtime: RuntimeSetup,
    pub account: Account,
    pub payment: Payment,
    pub permissions: Permissions,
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

fn trimmed(text: Option<&str>) -> Option<String> {
    let text: String = text?.trim().chars().take(200).collect();
    (!text.is_empty()).then_some(text)
}

fn named_in(list: &[ModelOption], model: &str) -> String {
    models::find(list, model).map_or_else(|| model.to_owned(), |row| row.id().to_owned())
}

fn noted(open: Option<OpenTask>) -> NotedTask {
    NotedTask {
        check: open.as_ref().is_some_and(|task| task.check),
        task: open.map(|task| task.text),
    }
}

fn task_line(noted: &NotedTask, posed: bool) -> serde_json::Value {
    json!({"noted": true, "task": noted.task, "posed": posed, "check": noted.check})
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
        let _dead = inner.conversation.replace(kept.conversation);
        inner.buffer = kept.buffer;
        for message in &kept.sent {
            message.hand_to(&inner.buffer);
            if let Some(conversation) = &inner.conversation {
                let _ = conversation.send(&message.sent);
            }
        }
        drop(inner);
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
            AgentEvent::TextDropped => buffer.writing.clear(),
            AgentEvent::TextDone { text } => {
                buffer.writing.clear();
                buffer.tutor.push(text.clone());
            }
            AgentEvent::TurnEnded {
                ok, interrupted, ..
            } => {
                let kept = self.keep_turn(folder, &mut buffer, *ok, *interrupted);
                if live {
                    let mut turn = self.settling(folder, generation);
                    turn.session.clone_from(&buffer.session);
                    turn.turn_ms = *kept.as_ref().unwrap_or(&None);
                    turn.all_written &= *ok && !*interrupted;
                    settling = Some(turn);
                }
                if let Err(why) = kept {
                    told.push(AgentEvent::Notice {
                        kind: NoticeKind::Other,
                        text: format!(
                            "This turn could not be saved on this Mac, so it will not be here when you open the lesson again: {why}."
                        ),
                    });
                }
            }
            AgentEvent::CutOff { half, filed } => {
                if let Some(lesson) = &buffer.session {
                    self.store.note_session(folder, lesson, |note| {
                        let waiting = note.cut_off.take().unwrap_or_default();
                        let all = match filed {
                            None => format!("{waiting}\n\n{half}"),
                            Some(filed) => match waiting.strip_suffix(&**filed) {
                                Some(earlier) => format!("{earlier}{half}"),
                                None => waiting,
                            },
                        };
                        note.cut_off = Some(all.trim().to_owned()).filter(|all| !all.is_empty());
                    });
                }
                return;
            }
            AgentEvent::MapWritten => {
                if !self.look_waits.swap(true, Ordering::SeqCst) {
                    let desk = Arc::clone(self);
                    let folder = folder.to_path_buf();
                    std::thread::spawn(move || desk.look_at_the_plan(&folder, generation));
                }
                return;
            }
            AgentEvent::RecordWritten {
                marks,
                sitting_ended,
            } => {
                if live {
                    let mut watch = lock(&self.watch);
                    watch.record_written = true;
                    watch.sitting_ended |= *sitting_ended;
                    drop(watch);
                    if *marks {
                        let turn = self.settling(folder, generation);
                        std::thread::spawn(move || turn.look_at_the_marks());
                    }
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
        if let Some(settling) = settling {
            std::thread::spawn(move || settling.run());
        }
    }

    fn look_at_the_plan(&self, folder: &Path, generation: u64) {
        let _one_at_a_time = lock(&self.looking);
        self.look_waits.store(false, Ordering::SeqCst);
        if let Ok(plan) = plan::read(folder) {
            self.tell_the_plan(folder, generation, plan, false);
        }
    }

    fn tell_the_plan(&self, folder: &Path, generation: u64, mut plan: Plan, reply_over: bool) {
        let still_being_made = plan.items.is_empty() && !reply_over;
        if still_being_made || !self.hears_of(folder, generation) {
            return;
        }
        let mut seen = lock(&self.seen);
        let before = seen.take().filter(|(seen, _)| seen == folder);
        if let Some((_, before)) = &before
            && !reply_over
        {
            plan.text.clone_from(&before.text);
        }
        let changed = before.is_some_and(|(_, before)| before != plan);
        *seen = Some((folder.to_path_buf(), plan));
        drop(seen);
        if changed {
            (self.out)(AgentEvent::PlanChanged);
        }
    }

    fn hears_of(&self, folder: &Path, generation: u64) -> bool {
        let live = *lock(&self.current) == generation;
        live || {
            let inner = lock(&self.inner);
            inner.going().is_ok() && inner.folder.as_deref() == Some(folder)
        }
    }

    fn settling(self: &Arc<Self>, folder: &Path, generation: u64) -> Settling {
        let watch = lock(&self.watch);
        Settling {
            desk: Arc::clone(self),
            folder: folder.to_path_buf(),
            generation,
            marks: Arc::clone(&watch.marks),
            sent_ms: watch.sent_ms,
            all_written: watch.record_written,
            session: None,
            turn_ms: None,
            told: None,
            closed: Vec::new(),
        }
    }

    fn marks(&self, folder: &Path) -> Option<Vec<Mark>> {
        let stamp = runtime::stamp(folder);
        if let Some(held) = &*lock(&self.marked)
            && held.folder == folder
            && stamp.as_ref() == Some(&held.stamp)
        {
            return Some(held.rows.clone());
        }
        let rows = runtime::marks(folder)?;
        self.hold(folder, stamp, &rows);
        Some(rows)
    }

    fn hold(&self, folder: &Path, stamp: Option<Stamp>, rows: &[Mark]) {
        *lock(&self.marked) = stamp.map(|stamp| Marked {
            folder: folder.to_path_buf(),
            stamp,
            rows: rows.to_vec(),
        });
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
    ) -> std::io::Result<Option<i64>> {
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
            return Ok(None);
        }
        let Some(session) = buffer.session.clone() else {
            return Ok(None);
        };
        let ms = now_ms();
        let turn = Turn {
            session,
            ms,
            learner,
            tutor,
            interrupted,
            signals,
            ..Turn::default()
        };
        self.store.append(folder, &turn)?;
        Ok(Some(ms))
    }
}

fn marked_before(rows: &[Mark], sent_ms: i64) -> HashMap<String, Mark> {
    let sent = chrono::DateTime::from_timestamp_millis(sent_ms)
        .map(|at| at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M"))
        .map(|at| at.to_string())
        .unwrap_or_default();
    let earlier = rows.iter().filter(|mark| mark.at < sent);
    earlier
        .map(|mark| (mark.id.clone(), mark.clone()))
        .collect()
}

struct Settling {
    desk: Arc<Desk>,
    folder: PathBuf,
    generation: u64,
    marks: Arc<Mutex<Marks>>,
    sent_ms: i64,
    all_written: bool,
    session: Option<String>,
    turn_ms: Option<i64>,
    told: Option<NotedTask>,
    closed: Vec<String>,
}

impl Settling {
    fn run(mut self) {
        let one_at_a_time = lock(&self.desk.looking);
        let stamp = runtime::stamp(&self.folder);
        let session = self.session.as_deref();
        if let Some(found) = session.and_then(|lesson| runtime::after_reply(&self.folder, lesson)) {
            self.desk.hold(&self.folder, stamp, &found.marks);
            if let Some(plans) = found.plans {
                let plan = plan::of(&self.folder, &plans);
                self.desk
                    .tell_the_plan(&self.folder, self.generation, plan, true);
            }
            drop(one_at_a_time);
            self.tell_the_lesson(found.lesson);
        } else {
            drop(one_at_a_time);
            self.look_at_the_lesson();
        }
        self.look_at_the_closing();
        if self.look_for_marks() {
            self.look_at_the_lesson();
            self.look_at_the_closing();
        }
        if self.is_latest() {
            self.say(AgentEvent::Settled);
        }
    }

    fn say(&self, event: AgentEvent) {
        let live = *lock(&self.desk.current) == self.generation;
        if live {
            (self.desk.out)(event);
        }
    }

    fn is_latest(&self) -> bool {
        let latest = || {
            let current = lock(&self.desk.current);
            *current == self.generation && Arc::ptr_eq(&lock(&self.desk.watch).marks, &self.marks)
        };
        latest() || {
            let _no_start_is_under_way = lock(&self.desk.inner);
            latest()
        }
    }

    fn keep(&self, found: serde_json::Value) {
        if let (Some(session), Some(ms)) = (&self.session, self.turn_ms) {
            self.desk.store.note_turn(&self.folder, session, ms, found);
        }
    }

    fn look_at_the_lesson(&mut self) {
        let Some(session) = self.session.as_deref().filter(|_| self.is_latest()) else {
            return;
        };
        let lesson = runtime::lesson(&self.folder, session);
        self.tell_the_lesson(lesson);
    }

    fn tell_the_lesson(&mut self, lesson: Option<Lesson>) {
        let Some(lesson) = lesson.filter(|_| self.is_latest()) else {
            return;
        };
        let open = lesson.open_task;
        let posed = open.as_ref().is_some_and(|t| t.posed_at_ms >= self.sent_ms);
        let noted = noted(open);
        if self.told.as_ref() != Some(&noted) {
            self.keep(task_line(&noted, posed));
            let NotedTask { task, check } = noted.clone();
            self.say(AgentEvent::OpenTask { task, posed, check });
            self.told = Some(noted);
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

    fn look_for_marks(&self) -> bool {
        let mut read = false;
        let mut waited = 0;
        for at in MARK_LOOKS_MS {
            std::thread::sleep(Duration::from_millis(at - waited));
            waited = at;
            let latest = self.is_latest();
            read |= latest && self.look_at_the_marks();
            let given = std::mem::take(&mut lock(&self.marks).given);
            if !given.is_empty() || (read && self.all_written) {
                self.keep(json!({ "mark_ids": given }));
                return at > 0;
            }
            if !latest {
                return false;
            }
        }
        if read {
            self.keep(json!({"mark_ids": []}));
        }
        false
    }

    fn look_at_the_marks(&self) -> bool {
        let mut marks = lock(&self.marks);
        let Some(rows) = self.desk.marks(&self.folder) else {
            return false;
        };
        let Marks { known, given } = &mut *marks;
        let known = known.get_or_insert_with(|| marked_before(&rows, self.sent_ms));
        let held: HashSet<&str> = rows.iter().map(|mark| mark.id.as_str()).collect();
        for (id, _) in known.extract_if(|id, _| !held.contains(id.as_str())) {
            self.say(AgentEvent::Unmarked { id });
        }
        for mark in rows {
            let was = known.insert(mark.id.clone(), mark.clone());
            if was.is_none() {
                given.push(mark.id.clone());
            }
            if was.as_ref() != Some(&mark) {
                let quiet = was.is_some_and(|was| was.same_answer(&mark));
                self.say(AgentEvent::Marked { mark, quiet });
            }
        }
        true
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
                looking: Mutex::default(),
                look_waits: AtomicBool::default(),
                marked: Mutex::default(),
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

    pub fn shareable_at(&self, folder: &Path, path: &str) -> Result<PathBuf, String> {
        files::shareable(&study::enclosing_root(&self.at(folder)?), path)
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        lock(&self.desk.inner)
    }

    fn models(&self) -> ModelChoice {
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
            let listed = self.harness.models(self.payment());
            self.store().received_models(listed);
        }
        self.models()
    }

    fn checked_pick(&self, model: &str, effort: Option<&str>) -> Result<Pick, String> {
        let list = self.store().models().models;
        if list.is_empty()
            && models::usable_model(model)
            && effort.is_none_or(models::usable_effort)
        {
            return Ok(Pick {
                model: model.to_owned(),
                name: None,
                effort: effort.map(str::to_owned),
            });
        }
        let Some(row) = models::find(&list, model) else {
            return Err("That model is not on the agent's list now.".to_owned());
        };
        if let Some(effort) = effort
            && !row.efforts.iter().any(|level| level == effort)
        {
            return Err(format!("{} does not take that effort.", row.name));
        }
        let shown = models::find(&list, row.id()).unwrap_or(row);
        Ok(Pick {
            model: row.id().to_owned(),
            name: Some(shown.name.clone()),
            effort: effort.map(str::to_owned),
        })
    }

    pub fn models_at(&self, folder: &Path, session: Option<&str>, live: bool) -> ModelChoice {
        let mut choice = self.models();
        if let Ok(folder) = self.at(folder) {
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
        folder: &Path,
        session: Option<&str>,
        live: bool,
        model: &str,
        effort: Option<&str>,
    ) -> Result<ModelChoice, String> {
        let pick = self.checked_pick(model, effort)?;
        let folder = self.at(folder)?;
        if let Some((changed, _)) = self.on_running(&folder, session, live, Some(&pick)) {
            changed?;
        } else if let Some(id) = session {
            self.store().note_session(&folder, id, |note| {
                note.model = Some(pick.model.clone());
                note.effort.clone_from(&pick.effort);
            });
        }
        self.store().set(|all| all.pick = Some(pick));
        Ok(self.models_at(&folder, session, live))
    }

    fn on_running(
        &self,
        folder: &Path,
        session: Option<&str>,
        live: bool,
        pick: Option<&Pick>,
    ) -> Option<(Result<(), String>, Option<On>)> {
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
        drop(kept);
    }

    fn close_conversation(&self, inner: &mut Inner) {
        self.make_current();
        inner.conversation = None;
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

    pub fn at(&self, folder: &Path) -> Result<PathBuf, String> {
        folder
            .canonicalize()
            .ok()
            .filter(|p| p.is_dir())
            .ok_or_else(|| "That folder is not there any more.".to_owned())
    }

    pub fn visit_folder(&self, path: &Path) -> Result<Home, String> {
        let folder = self.at(path)?;
        self.store().opened(&folder);
        Ok(study::home(&folder))
    }

    pub fn touch_session(&self, folder: &Path, session: &str) {
        self.store().opened(folder);
        self.store()
            .note_session(folder, session, |note| note.opened_ms = Some(now_ms()));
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

    pub fn new_folder(&self, path: &Path) -> Result<Home, String> {
        if path.exists() {
            return Err("A file or folder with that name is already there.".to_owned());
        }
        std::fs::create_dir_all(path).map_err(|e| format!("The folder could not be made: {e}."))?;
        self.visit_folder(path)
    }

    pub fn setup(&self) -> Setup {
        Setup {
            runtime: install::check(),
            account: self.account(),
            payment: self.payment(),
            permissions: self.store().settings().permissions,
        }
    }

    fn payment(&self) -> Payment {
        self.store().settings().payment.unwrap_or_default()
    }

    pub fn account(&self) -> Account {
        self.harness.account(self.payment())
    }

    pub fn set_payment(&self, payment: Payment) -> Account {
        self.store().set(|all| all.payment = Some(payment));
        self.harness.account(payment)
    }

    pub fn set_permissions(&self, permissions: Permissions) -> Result<(), String> {
        self.store().set(|all| all.permissions = permissions);
        match self.inner().going() {
            Ok(conversation) => conversation.set_permissions(permissions),
            Err(_) => Ok(()),
        }
    }

    pub fn sign_in(&self) -> Result<(), String> {
        self.harness.sign_in(self.payment())
    }

    pub fn open_session_at(
        &self,
        folder: &Path,
        resume: bool,
        session: Option<&str>,
        title: Option<&str>,
    ) -> Result<(), String> {
        let folder = self.at(folder)?;
        let chosen = session.filter(|_| resume);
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
        if goes_on {
            return Ok(());
        }
        self.close_conversation(&mut inner);
        inner.buffer = Arc::new(Mutex::new(Buffer {
            session: lesson.clone(),
            title: title.clone(),
            ended: true,
            ..Buffer::default()
        }));
        self.start_in(&mut inner, &folder, lesson, title, HashSet::new())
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
    ) -> Result<(), String> {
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
            ..Buffer::default()
        }));
        self.close_earlier();
        let (generation, before) = self.make_current();
        let options = StartOptions {
            folder: folder.to_path_buf(),
            lesson,
            resume,
            allowed,
            payment: self.payment(),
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
        inner.conversation = Some(conversation);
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
                Some(lesson) if !buffer.ended && buffer.conversation.is_some() => {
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

    fn start_again_if_it_ended(&self, inner: &mut Inner) -> Result<(), String> {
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

    fn send_as(&self, shown: &str, sent: &str, signals: Option<Signals>) -> Result<(), String> {
        let message = Sent {
            shown: shown.to_owned(),
            sent: sent.to_owned(),
            signals,
        };
        let before = self.folder().and_then(|folder| self.look_before(&folder));
        let mut inner = self.inner();
        self.go_on_clean_after_a_break(&mut inner);
        self.start_again_if_it_ended(&mut inner)?;
        self.watch(before);
        message.hand_to(&inner.buffer);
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

    fn watch(&self, known: Option<HashMap<String, Mark>>) {
        let marks = Marks {
            known,
            ..Marks::default()
        };
        *lock(&self.desk.watch) = Watch {
            marks: Arc::new(Mutex::new(marks)),
            sent_ms: now_ms(),
            ..Watch::default()
        };
    }

    fn look_before(&self, folder: &Path) -> Option<HashMap<String, Mark>> {
        let rows = self.desk.marks(folder);
        let mut seen = lock(&self.desk.seen);
        if seen.as_ref().is_none_or(|(seen, _)| seen != folder) {
            *seen = plan::read(folder)
                .ok()
                .map(|plan| (folder.to_path_buf(), plan));
        }
        rows.map(|rows| rows.into_iter().map(|row| (row.id.clone(), row)).collect())
    }

    pub fn send(&self, text: &str, signals: Option<Signals>) -> Result<(), String> {
        let text = text.trim();
        if signals.is_none() && text.starts_with('/') && !text.contains(WINDOW_SAYS) {
            return self.send_as(text, text, None);
        }
        let signals = signals.unwrap_or_default();
        let mut sent = signals.after(text);
        let cut_off = self.cut_off();
        if let Some((.., words)) = &cut_off {
            sent.push_str(&format!("\nReply cut off: {}", json!(words)));
        }
        self.send_as(text, &sent, Some(signals))?;
        if let Some((folder, lesson, _)) = cut_off {
            self.store()
                .note_session(&folder, &lesson, |note| note.cut_off = None);
        }
        Ok(())
    }

    fn cut_off(&self) -> Option<(PathBuf, String, String)> {
        let inner = self.inner();
        let folder = inner.folder.clone()?;
        let lesson = lock(&inner.buffer).session.clone()?;
        let words = self
            .store()
            .folder(&folder)
            .sessions
            .remove(&lesson)?
            .cut_off?;
        Some((folder, lesson, words))
    }

    pub fn send_new_lesson(&self, goal: &str) -> Result<(), String> {
        let goal = goal.trim();
        self.send_as(goal, &format!("/magnesium:learn {goal}"), None)
    }

    pub fn interrupt(&self) -> Result<(), String> {
        self.inner().going()?.interrupt()
    }

    pub fn decide(&self, id: &str, decision: Decision) -> Result<(), String> {
        self.inner().going()?.decide(id, decision)
    }

    pub fn answer(&self, id: &str, answers: &[Answer]) -> Result<(), String> {
        self.inner().going()?.answer(id, answers)
    }

    pub fn shut_down(&self) {
        self.close_conversation(&mut self.inner());
    }
}
