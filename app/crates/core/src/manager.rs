use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use std::time::Duration;

use chrono::Local;
use serde::Serialize;

use crate::activity::{self, Activity};

use crate::agent::{
    Account, AgentError, AgentEvent, AgentResult, Answer, Conversation, Decision, EventSink,
    Harness, NoticeKind, Payment, Permissions, SavedWaiter, Signals, SourceSeen, StartOptions,
    WINDOW_SAYS,
};
use crate::files;
use crate::find;
use crate::install::{self, RuntimeSetup};
use crate::material::{self, Added};
use crate::models::{self, ModelOption, Pick};
use crate::paths;
use crate::plan::{self, Plan, PlanPart};
use crate::runtime;
use crate::store::{
    Engine, FolderState, LessonPage, NotedTask, PaperSitting, SessionNote, StepBegun, Store, Turn,
};
use crate::study::{self, Card, Home, Paper};
use crate::workspace::{self, LessonInfo, Workspace};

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
    typed: bool,
    title: Option<String>,
    signals: Option<Signals>,
    last_ms: Option<i64>,
    sent: u64,
    ended_turns: u64,
    model: Option<String>,
    effort: Option<String>,
}

struct Inner {
    folder: Option<PathBuf>,
    conversation: Option<Box<dyn Conversation>>,
    buffer: Arc<Mutex<Buffer>>,
    engine: Engine,
}

struct Sent {
    shown: String,
    sent: String,
    typed: bool,
    signals: Option<Signals>,
}

struct Earlier {
    conversation: Box<dyn Conversation>,
    buffer: Arc<Mutex<Buffer>>,
    generation: u64,
    after: u64,
    sent: Vec<Sent>,
}

fn earlier_for(earlier: &Mutex<Option<Earlier>>, after: u64) -> Option<Earlier> {
    let mut slot = lock(earlier);
    if slot.as_ref().is_some_and(|kept| kept.after == after) {
        slot.take()
    } else {
        None
    }
}

fn waits_on(earlier: &Mutex<Option<Earlier>>, after: u64) -> bool {
    lock(earlier)
        .as_ref()
        .is_some_and(|kept| kept.after == after && !lock(&kept.buffer).ended)
}

fn hand_to(buffer: &Mutex<Buffer>, message: &Sent) {
    let mut buffer = lock(buffer);
    buffer.learner.clone_from(&message.shown);
    buffer.typed = message.typed;
    buffer.sent += 1;
    buffer.signals.clone_from(&message.signals);
}

fn fall_back(
    inner: &Mutex<Inner>,
    earlier: &Mutex<Option<Earlier>>,
    current: &Mutex<u64>,
    turn_running: &AtomicBool,
    after: u64,
) {
    let mut inner = lock(inner);
    let Some(kept) = earlier_for(earlier, after) else {
        return;
    };
    *lock(current) = kept.generation;
    let dead = inner.conversation.replace(kept.conversation);
    inner.buffer = kept.buffer;
    for message in &kept.sent {
        hand_to(&inner.buffer, message);
        let sent = inner
            .conversation
            .as_mut()
            .is_some_and(|conversation| conversation.send(&message.sent).is_ok());
        turn_running.store(sent, Ordering::SeqCst);
    }
    drop(inner);
    if let Some(mut dead) = dead {
        dead.close();
    }
}

#[derive(Default)]
struct Watch {
    seq: u64,
    marks_before: Option<HashMap<String, runtime::Mark>>,
    sent_ms: i64,
    sitting_ended: bool,
}

struct Seen {
    folder: PathBuf,
    plan: Plan,
    goal_changed_ms: Option<i64>,
}

#[derive(Clone)]
struct Settling {
    watch: Arc<Mutex<Watch>>,
    seen: Arc<Mutex<Option<Seen>>>,
    turn_running: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
}

const SAVE_WAIT: Duration = Duration::from_secs(35);
const MARK_LOOKS_MS: [u64; 6] = [0, 1_000, 2_500, 5_000, 10_000, 20_000];
const BUSY_LOOKS: usize = 3;
const QUIET: Duration = Duration::from_secs(60 * 60);
pub const QUIET_ENV: &str = "MAGNESIUM_APP_QUIET_MS";

#[derive(Clone, Debug, Serialize)]
pub struct Struck {
    pub session: Option<String>,
    pub marks: Option<Vec<runtime::Mark>>,
    pub task: Option<NotedTask>,
}

pub struct Manager {
    store: Arc<Store>,
    harness: Arc<dyn Harness>,
    direct: Option<Arc<dyn Harness>>,
    sink: EventSink,
    inner: Arc<Mutex<Inner>>,
    earlier: Arc<Mutex<Option<Earlier>>>,
    current: Arc<Mutex<u64>>,
    started: AtomicU64,
    settling: Settling,
    asking_models: Mutex<()>,
    quiet: Duration,
}

#[derive(Clone, Debug, Serialize)]
pub struct Setup {
    pub runtime: RuntimeSetup,
    pub account: Account,
    pub payment: Payment,
    pub permissions: Permissions,
}

#[derive(Clone, Debug, Serialize)]
pub struct Opened {
    pub resumed: bool,
    pub turns: Vec<Turn>,
    pub engine: Engine,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelChoice {
    pub models: Vec<ModelOption>,
    pub failed: bool,
    pub pick: Option<Pick>,
    pub not_offered: bool,
    pub on: Option<On>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct On {
    pub model: String,
    pub effort: Option<String>,
    pub live: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EngineChoice {
    pub chosen: Engine,
    pub conversation: Option<Engine>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn none_open() -> AgentError {
    AgentError("Open a space first.".into())
}

impl Manager {
    pub fn new(store: Arc<Store>, harness: Arc<dyn Harness>, sink: EventSink) -> Self {
        Self {
            store,
            harness,
            direct: None,
            sink,
            inner: Arc::new(Mutex::new(Inner {
                folder: None,
                conversation: None,
                buffer: Arc::new(Mutex::new(Buffer::default())),
                engine: Engine::Plugin,
            })),
            earlier: Arc::new(Mutex::new(None)),
            current: Arc::new(Mutex::new(0)),
            started: AtomicU64::new(0),
            settling: Settling {
                watch: Arc::new(Mutex::new(Watch::default())),
                seen: Arc::new(Mutex::new(None)),
                turn_running: Arc::new(AtomicBool::new(false)),
                pending: Arc::new(AtomicUsize::new(0)),
            },
            asking_models: Mutex::new(()),
            quiet: std::env::var(QUIET_ENV)
                .ok()
                .and_then(|ms| ms.parse().ok())
                .map_or(QUIET, Duration::from_millis),
        }
    }

    pub fn with_quiet(mut self, quiet: Duration) -> Self {
        self.quiet = quiet;
        self
    }

    pub fn with_direct(mut self, direct: Arc<dyn Harness>) -> Self {
        self.direct = Some(direct);
        self
    }

    fn harness_for(&self, engine: Engine) -> &Arc<dyn Harness> {
        match (engine, &self.direct) {
            (Engine::Direct, Some(direct)) => direct,
            _ => &self.harness,
        }
    }

    fn chosen(&self) -> Engine {
        match self.direct {
            Some(_) => self.store.engine(),
            None => Engine::Plugin,
        }
    }

    pub fn engine(&self) -> EngineChoice {
        let inner = lock(&self.inner);
        let running = inner.conversation.is_some() && !lock(&inner.buffer).ended;
        let conversation = if running {
            Some(inner.engine)
        } else {
            inner.folder.as_ref().and_then(|folder| {
                let state = self.store.folder(folder);
                state.session_id.map(|_| state.engine.unwrap_or_default())
            })
        };
        EngineChoice {
            chosen: self.chosen(),
            conversation,
        }
    }

    pub fn set_engine(&self, engine: Engine) -> EngineChoice {
        self.store.set_engine(engine);
        self.engine()
    }

    pub fn models(&self) -> ModelChoice {
        let list = self.store.models();
        let pick = self.store.pick();
        let not_offered = pick.as_ref().is_some_and(|pick| {
            !list.models.is_empty() && models::find(&list.models, &pick.model).is_none()
        });
        ModelChoice {
            models: list.models,
            failed: list.failed,
            pick,
            not_offered,
            on: None,
        }
    }

    pub fn ask_models(&self) -> ModelChoice {
        let _one = lock(&self.asking_models);
        let kept = self.store.models();
        let fresh = !kept.models.is_empty()
            && !kept.failed
            && kept
                .at_ms
                .is_some_and(|at| Local::now().timestamp_millis() - at < 30_000);
        if !fresh {
            let listed = self.harness_for(self.chosen()).models(self.store.payment());
            self.store.received_models(listed.ok().flatten());
        }
        self.models()
    }

    pub fn set_pick(&self, model: &str, effort: Option<&str>) -> AgentResult<ModelChoice> {
        let pick = self.checked_pick(model, effort)?;
        self.store.set_pick(pick);
        Ok(self.models())
    }

    fn checked_pick(&self, model: &str, effort: Option<&str>) -> AgentResult<Pick> {
        let effort = effort.filter(|e| !e.is_empty());
        if !models::usable_model(model) || effort.is_some_and(|e| !models::usable_effort(e)) {
            return Err(AgentError("That model cannot be picked.".into()));
        }
        let list = self.store.models();
        let row = models::find(&list.models, model);
        if !list.models.is_empty() && row.is_none() {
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
        let id = row.map_or(model, ModelOption::id).to_owned();
        let name = models::find(&list.models, &id)
            .or(row)
            .map(|row| row.name.clone())
            .or_else(|| {
                self.store
                    .pick()
                    .filter(|p| p.model == id)
                    .and_then(|p| p.name)
            });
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
        let Ok(folder) = self.at(folder) else {
            return choice;
        };
        let session = session.filter(|id| !id.is_empty());
        {
            let mut inner = lock(&self.inner);
            if let Some(conversation) = Self::running_for(&mut inner, &folder, session, live) {
                let applied = conversation.applied();
                let buffer = Arc::clone(&inner.buffer);
                let mut buffer = lock(&buffer);
                if let Ok(applied) = applied {
                    buffer.model = Some(self.list_id(&applied.model));
                }
                if let Some(model) = buffer.model.clone() {
                    choice.on = Some(On {
                        model,
                        effort: buffer.effort.clone(),
                        live: true,
                    });
                }
                let kept = (
                    buffer.session.clone(),
                    buffer.model.clone(),
                    buffer.effort.clone(),
                );
                drop(buffer);
                drop(inner);
                if let (Some(id), Some(model)) = (kept.0, kept.1) {
                    self.store.note_session(&folder, &id, |note| {
                        note.model = Some(model);
                        note.effort = kept.2;
                    });
                }
                return choice;
            }
        }
        if let Some(id) = session {
            let saved = self.store.folder(&folder);
            if let Some(note) = saved.sessions.get(id) {
                choice.on = Some(On {
                    model: note.model.clone().unwrap_or_else(|| models::EARLIER.into()),
                    effort: note.effort.clone(),
                    live: false,
                });
            }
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
        let mut changed_live = false;
        {
            let mut inner = lock(&self.inner);
            if let Some(conversation) = Self::running_for(&mut inner, &folder, session, live) {
                let result = conversation.change_model(&pick.model, pick.effort.as_deref());
                let applied = match &result {
                    Ok(applied) => Some(applied.clone()),
                    Err(_) => conversation.applied().ok(),
                };
                let buffer = Arc::clone(&inner.buffer);
                let mut buffer = lock(&buffer);
                if let Some(applied) = applied {
                    buffer.model = Some(self.list_id(&applied.model));
                }
                if result.is_ok() {
                    buffer.effort.clone_from(&pick.effort);
                }
                let kept = (
                    buffer.session.clone(),
                    buffer.model.clone(),
                    buffer.effort.clone(),
                );
                drop(buffer);
                drop(inner);
                if let (Some(id), Some(model)) = (kept.0, kept.1) {
                    self.store.note_session(&folder, &id, |note| {
                        note.model = Some(model);
                        note.effort = kept.2;
                    });
                }
                result?;
                changed_live = true;
            }
        }
        if !changed_live && let Some(id) = session {
            self.store.note_session(&folder, id, |note| {
                note.model = Some(pick.model.clone());
                note.effort.clone_from(&pick.effort);
            });
        }
        self.store.set_pick(pick);
        Ok(self.models_at(Some(&folder), session, live))
    }

    fn running_for<'a>(
        inner: &'a mut Inner,
        folder: &Path,
        session: Option<&str>,
        live: bool,
    ) -> Option<&'a mut Box<dyn Conversation>> {
        if inner.folder.as_deref() != Some(folder) {
            return None;
        }
        let ours = {
            let buffer = lock(&inner.buffer);
            !buffer.ended
                && match (session, buffer.session.as_deref()) {
                    (Some(id), Some(running)) => id == running,
                    (None, _) => live,
                    (Some(_), None) => false,
                }
        };
        if ours {
            inner.conversation.as_mut()
        } else {
            None
        }
    }

    fn list_id(&self, model: &str) -> String {
        let list = self.store.models().models;
        models::find(&list, model).map_or_else(|| model.to_owned(), |row| row.id().to_owned())
    }

    fn start_on(
        &self,
        saved: &FolderState,
        remembered: Option<&str>,
    ) -> (Option<String>, Option<String>) {
        if let Some(id) = remembered {
            let note = saved.sessions.get(id);
            let model = note
                .and_then(|note| note.model.clone())
                .unwrap_or_else(|| models::EARLIER.into());
            return (Some(model), note.and_then(|note| note.effort.clone()));
        }
        let Some(pick) = self.store.pick() else {
            return (None, None);
        };
        let list = self.store.models();
        if list.models.is_empty() {
            return (Some(pick.model), pick.effort);
        }
        match models::find(&list.models, &pick.model) {
            None => (None, None),
            Some(row) => {
                let effort = pick.effort.filter(|e| row.efforts.contains(e));
                (Some(pick.model), effort)
            }
        }
    }

    fn make_current(&self) -> (u64, u64) {
        let generation = self.started.fetch_add(1, Ordering::SeqCst) + 1;
        let before = std::mem::replace(&mut *lock(&self.current), generation);
        (generation, before)
    }

    fn close_conversation(&self, inner: &mut Inner) {
        self.make_current();
        if let Some(mut conversation) = inner.conversation.take() {
            conversation.close();
        }
        let kept = lock(&self.earlier).take();
        if let Some(mut kept) = kept {
            kept.conversation.close();
        }
        self.settling.turn_running.store(false, Ordering::SeqCst);
    }

    fn leave_for(&self, inner: &mut Inner, folder: Option<PathBuf>) {
        self.close_conversation(inner);
        inner.folder = folder;
        inner.buffer = Arc::default();
    }

    pub fn busy(&self) -> bool {
        self.settling.turn_running.load(Ordering::SeqCst)
            || self.settling.pending.load(Ordering::SeqCst) > 0
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn folder(&self) -> Option<PathBuf> {
        lock(&self.inner).folder.clone()
    }

    fn need_folder(&self) -> AgentResult<PathBuf> {
        self.folder().ok_or_else(none_open)
    }

    fn at(&self, folder: Option<&Path>) -> AgentResult<PathBuf> {
        match folder {
            Some(path) => path
                .canonicalize()
                .ok()
                .filter(|p| p.is_dir())
                .ok_or_else(|| AgentError("That folder is not there any more.".into())),
            None => self.need_folder(),
        }
    }

    pub fn visit_folder(&self, path: &Path) -> AgentResult<Home> {
        let folder = self.at(Some(path))?;
        self.store.opened(&folder);
        Ok(study::home(&folder, &self.store))
    }

    pub fn workspaces(&self) -> Vec<Workspace> {
        workspace::workspaces(&self.store)
    }

    pub fn lessons(&self, folder: Option<&Path>) -> AgentResult<Vec<LessonInfo>> {
        let folder = self.at(folder)?;
        let state = self.store.folder(&folder);
        let mut listed = workspace::sessions(
            &self.store.turn_heads(&folder),
            state.session_id.as_deref(),
            &state.sessions,
        );
        let root = study::root(&folder);
        for lesson in &mut listed {
            lesson.goal = crate::peek::goal_of_conversation(&root, &lesson.session);
        }
        Ok(listed)
    }

    pub fn lesson_turns(&self, folder: Option<&Path>, session: &str) -> AgentResult<Vec<Turn>> {
        let folder = self.at(folder)?;
        Ok(self.store.turns(&folder, session))
    }

    pub fn lesson_page(
        &self,
        folder: Option<&Path>,
        session: &str,
        before: Option<i64>,
        limit: usize,
    ) -> AgentResult<LessonPage> {
        let folder = self.at(folder)?;
        Ok(crate::store::page_of(
            self.store.turns(&folder, session),
            before,
            limit,
        ))
    }

    pub fn rename_session(
        &self,
        folder: Option<&Path>,
        session: &str,
        title: &str,
    ) -> AgentResult<()> {
        let folder = self.at(folder)?;
        let title: String = title.trim().chars().take(200).collect();
        if title.is_empty() {
            return Ok(());
        }
        self.store
            .note_session(&folder, session, |note| note.title = Some(title));
        Ok(())
    }

    pub fn touch_session(&self, folder: Option<&Path>, session: &str) -> AgentResult<()> {
        let folder = self.at(folder)?;
        self.store.opened(&folder);
        let now = Local::now().timestamp_millis();
        self.store
            .note_session(&folder, session, |note| note.opened_ms = Some(now));
        Ok(())
    }

    pub fn window_state(&self) -> Option<serde_json::Value> {
        self.store.window()
    }

    pub fn set_window_state(&self, value: serde_json::Value) {
        self.store.set_window(value);
    }

    pub fn transcript_file(&self, folder: &Path) -> PathBuf {
        self.store.transcript_file(folder)
    }

    pub fn recent(&self) -> Vec<String> {
        self.store.recent()
    }

    pub fn library(&self) -> Vec<Card> {
        study::library(&self.store.recent(), &self.store)
    }

    pub fn forget_folder(&self, path: &Path) -> AgentResult<()> {
        let folder = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut inner = lock(&self.inner);
        if inner.folder.as_deref() == Some(folder.as_path()) {
            self.leave_for(&mut inner, None);
        }
        drop(inner);
        self.store.forget(&folder);
        Ok(())
    }

    pub fn find_folders(&self) -> usize {
        let found = find::study_folders(&paths::home(), Duration::from_secs(6));
        self.store.add_folders(&found)
    }

    pub fn activity(&self) -> Activity {
        activity::summarize(&self.store.days(), study::today())
    }

    pub fn open_folder(&self, path: &Path) -> AgentResult<Home> {
        let folder = path
            .canonicalize()
            .ok()
            .filter(|p| p.is_dir())
            .ok_or_else(|| AgentError("That folder does not exist.".into()))?;
        {
            let mut inner = lock(&self.inner);
            self.leave_for(&mut inner, Some(folder.clone()));
        }
        self.store.opened(&folder);
        Ok(study::home(&folder, &self.store))
    }

    pub fn home(&self) -> AgentResult<Home> {
        self.home_at(None)
    }

    pub fn home_at(&self, folder: Option<&Path>) -> AgentResult<Home> {
        Ok(study::home(&self.at(folder)?, &self.store))
    }

    pub fn saved_turns(&self) -> AgentResult<Vec<Turn>> {
        let folder = self.need_folder()?;
        Ok(self
            .store
            .folder(&folder)
            .session_id
            .map(|id| self.store.turns(&folder, &id))
            .unwrap_or_default())
    }

    pub fn plan(&self) -> AgentResult<Plan> {
        self.plan_at(None)
    }

    pub fn plan_at(&self, folder: Option<&Path>) -> AgentResult<Plan> {
        let folder = self.at(folder)?;
        let mut plan = plan::read(&folder);
        if let Some(seen) = lock(&self.settling.seen)
            .as_ref()
            .filter(|seen| seen.folder == folder)
        {
            plan.changed_ms = plan.changed_ms.max(seen.goal_changed_ms);
        }
        Ok(plan)
    }

    pub fn course_map_at(
        &self,
        folder: Option<&Path>,
        target: Option<&str>,
    ) -> AgentResult<Option<serde_json::Value>> {
        Ok(runtime::course_map(&self.at(folder)?, target))
    }

    pub fn strike_line_at(
        &self,
        folder: Option<&Path>,
        asked: &runtime::LineStruck,
    ) -> AgentResult<()> {
        runtime::strike_line(&self.at(folder)?, asked).map_err(AgentError)
    }

    pub fn standing_at(
        &self,
        folder: Option<&Path>,
        change: &runtime::StandingChange,
    ) -> AgentResult<serde_json::Value> {
        runtime::standing(&self.at(folder)?, change).map_err(AgentError)
    }

    pub fn message_at(&self, folder: Option<&Path>, event: &str) -> AgentResult<serde_json::Value> {
        runtime::message(&self.at(folder)?, event).map_err(AgentError)
    }

    pub fn answers_only_at(&self, folder: Option<&Path>) -> AgentResult<bool> {
        Ok(runtime::lesson(&self.at(folder)?, None)
            .flatten()
            .is_some_and(|lesson| lesson.answers_only))
    }

    pub fn marks(&self) -> AgentResult<Option<Vec<runtime::Mark>>> {
        self.marks_at(None)
    }

    pub fn marks_at(&self, folder: Option<&Path>) -> AgentResult<Option<Vec<runtime::Mark>>> {
        Ok(runtime::marks(&self.at(folder)?))
    }

    pub fn strike_at(
        &self,
        folder: Option<&Path>,
        session: Option<&str>,
        answer: &str,
        struck: bool,
    ) -> AgentResult<Struck> {
        let folder = self.at(folder)?;
        let answered_in = runtime::strike(&folder, answer, struck).map_err(AgentError)?;
        let session = session.map(str::to_owned).or(answered_in);
        let task = session.as_deref().and_then(|session| {
            let lesson = runtime::lesson(&folder, Some(session))??;
            let open = lesson.open_task;
            let task = NotedTask {
                check: open.as_ref().is_some_and(|task| task.check),
                task: open.map(|task| task.text),
            };
            self.store.note_task_again(&folder, session, &task);
            Some(task)
        });
        Ok(Struck {
            marks: runtime::marks(&folder),
            session,
            task,
        })
    }

    pub fn material_list(&self) -> AgentResult<material::Listed> {
        self.material_list_at(None)
    }

    pub fn material_list_at(&self, folder: Option<&Path>) -> AgentResult<material::Listed> {
        Ok(material::list(&study::root(&self.at(folder)?)))
    }

    pub fn set_up(&self) -> AgentResult<Home> {
        self.set_up_at(None)
    }

    pub fn set_up_at(&self, folder: Option<&Path>) -> AgentResult<Home> {
        let folder = self.at(folder)?;
        runtime::init(&folder)
            .map_err(|e| AgentError(format!("Magnesium could not set this space up: {e}.")))?;
        Ok(study::home(&folder, &self.store))
    }

    pub fn upgrade_folder(&self) -> AgentResult<Home> {
        self.upgrade_folder_at(None)
    }

    pub fn upgrade_folder_at(&self, folder: Option<&Path>) -> AgentResult<Home> {
        let folder = self.at(folder)?;
        runtime::upgrade(&study::root(&folder))
            .map_err(|e| AgentError(format!("Magnesium could not upgrade this space: {e}.")))?;
        Ok(study::home(&folder, &self.store))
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

    pub fn setup(&self) -> Setup {
        let payment = self.store.payment();
        Setup {
            runtime: install::check(&self.store),
            account: self.harness.account(payment),
            payment,
            permissions: self.store.permissions(),
        }
    }

    pub fn replace_runtime(&self) -> RuntimeSetup {
        install::replace(&self.store)
    }

    pub fn keep_runtime(&self) -> RuntimeSetup {
        install::keep(&self.store)
    }

    pub fn account(&self) -> Account {
        self.harness.account(self.store.payment())
    }

    pub fn set_payment(&self, payment: Payment) -> Account {
        self.store.set_payment(payment);
        self.harness.account(payment)
    }

    pub fn set_permissions(&self, permissions: Permissions) -> AgentResult<()> {
        self.store.set_permissions(permissions);
        let mut inner = lock(&self.inner);
        let running = !lock(&inner.buffer).ended;
        match inner.conversation.as_mut() {
            Some(conversation) if running => conversation.set_permissions(permissions),
            _ => Ok(()),
        }
    }

    pub fn sign_in(&self) -> AgentResult<()> {
        self.harness.sign_in(self.store.payment())
    }

    fn sink_for(
        &self,
        folder: PathBuf,
        buffer: Arc<Mutex<Buffer>>,
        generation: u64,
        engine: Engine,
        waiter: Arc<Mutex<Option<SavedWaiter>>>,
    ) -> EventSink {
        let store = Arc::clone(&self.store);
        let out = Arc::clone(&self.sink);
        let current = Arc::clone(&self.current);
        let settling = self.settling.clone();
        let inner = Arc::clone(&self.inner);
        let earlier = Arc::clone(&self.earlier);
        Arc::new(move |mut event: AgentEvent| {
            let now = lock(&current);
            let live = *now == generation;
            let unproven = live
                && !matches!(event, AgentEvent::Ready { .. })
                && waits_on(&earlier, generation)
                && !lock(&buffer).ready;
            match &event {
                AgentEvent::TurnEnded { .. } if unproven => return,
                AgentEvent::Exited { .. } if unproven => {
                    let (inner, earlier, current) = (
                        Arc::clone(&inner),
                        Arc::clone(&earlier),
                        Arc::clone(&current),
                    );
                    let turn_running = Arc::clone(&settling.turn_running);
                    std::thread::spawn(move || {
                        fall_back(&inner, &earlier, &current, &turn_running, generation);
                    });
                    return;
                }
                AgentEvent::Ready { .. } if live => {
                    if let Some(mut proven) = earlier_for(&earlier, generation) {
                        std::thread::spawn(move || proven.conversation.close());
                    }
                }
                _ => {}
            }
            let mut kept_turn: Option<(String, i64)> = None;
            let mut also: Option<AgentEvent> = None;
            match &mut event {
                AgentEvent::Ready {
                    session_id, model, ..
                } if !session_id.is_empty() => {
                    let mut buffer = lock(&buffer);
                    let conversation = session_id.clone();
                    let lesson = buffer
                        .session
                        .get_or_insert_with(|| conversation.clone())
                        .clone();
                    session_id.clone_from(&lesson);
                    buffer.conversation = Some(conversation.clone());
                    buffer.ready = true;
                    if let Some(model) = model {
                        let list = store.models().models;
                        buffer.model = Some(
                            models::find(&list, model)
                                .map_or(model.clone(), |row| row.id().to_owned()),
                        );
                    }
                    if live {
                        store.update(&folder, |state| {
                            state.session_id = Some(lesson.clone());
                            state.engine = Some(engine);
                        });
                        let title = buffer.title.clone();
                        let (model, effort) = (buffer.model.clone(), buffer.effort.clone());
                        let now = Local::now().timestamp_millis();
                        store.note_session(&folder, &lesson, |note| {
                            note.began(&lesson, &conversation, now);
                            note.engine = Some(engine);
                            note.opened_ms = Some(now);
                            if note.title.is_none() {
                                note.title = title;
                            }
                            if model.is_some() {
                                note.model = model;
                                note.effort = effort;
                            }
                        });
                    }
                }
                AgentEvent::Exited { expected, .. } => {
                    if live {
                        settling.turn_running.store(false, Ordering::SeqCst);
                    }
                    let mut buffer = lock(&buffer);
                    buffer.ended = true;
                    if live
                        && !*expected
                        && !buffer.ready
                        && let (Some(lesson), Some(conversation)) =
                            (&buffer.session, &buffer.conversation)
                    {
                        store.conversation_over(&folder, lesson, conversation);
                    }
                }
                AgentEvent::Models { models } => {
                    store.received_models(models.clone());
                    let model = lock(&buffer).model.clone();
                    if let (Some(list), Some(model)) = (models, model)
                        && models::find(list, &model).is_none()
                    {
                        let name = store
                            .pick()
                            .filter(|pick| pick.model == model)
                            .and_then(|pick| pick.name)
                            .unwrap_or(model);
                        also = Some(AgentEvent::Notice {
                            kind: NoticeKind::Other,
                            text: format!(
                                "{name} is not offered on your account now, so this lesson may not start. Start a new session and pick another model on its first line."
                            ),
                        });
                    }
                }
                AgentEvent::TextDelta { text } => lock(&buffer).writing.push_str(text),
                AgentEvent::TextDone { text } => {
                    let mut buffer = lock(&buffer);
                    buffer.writing.clear();
                    buffer.tutor.push(text.clone());
                }
                AgentEvent::TurnEnded {
                    ok, interrupted, ..
                } => {
                    let mut buffer = lock(&buffer);
                    buffer.ended_turns += 1;
                    let unfinished = std::mem::take(&mut buffer.writing);
                    if !unfinished.trim().is_empty() {
                        buffer.tutor.push(unfinished);
                    }
                    let tutor = buffer.tutor.join("\n\n");
                    let learner = std::mem::take(&mut buffer.learner);
                    buffer.tutor.clear();
                    let unanswered = !*ok && !*interrupted && tutor.trim().is_empty();
                    if std::mem::take(&mut buffer.typed)
                        && !learner.trim().is_empty()
                        && !unanswered
                    {
                        store.count_turn(study::today());
                    }
                    let signals = buffer.signals.take();
                    if let Some(session) = buffer.session.clone().filter(|_| !unanswered)
                        && (!tutor.trim().is_empty() || !learner.trim().is_empty())
                    {
                        let ms = Local::now().timestamp_millis();
                        store.append_turn(
                            &folder,
                            &Turn {
                                session: session.clone(),
                                ms,
                                learner,
                                tutor,
                                interrupted: *interrupted,
                                signals,
                                ..Turn::default()
                            },
                        );
                        buffer.last_ms = Some(ms);
                        kept_turn = Some((session, ms));
                    }
                }
                AgentEvent::SittingEnded if live => {
                    lock(&settling.watch).sitting_ended = true;
                }
                AgentEvent::QueuedDropped { count } => lock(&buffer).ended_turns += *count,
                AgentEvent::OpenTask {
                    task, posed, check, ..
                } if live => {
                    let buffer = lock(&buffer);
                    if let (Some(session), Some(ms)) = (buffer.session.clone(), buffer.last_ms) {
                        store.note_task(&folder, &session, ms, task.as_deref(), *posed, *check);
                    }
                }
                _ => {}
            }
            let ended = matches!(event, AgentEvent::TurnEnded { .. });
            if live {
                if !matches!(
                    event,
                    AgentEvent::Models { .. }
                        | AgentEvent::SittingEnded
                        | AgentEvent::QueuedDropped { .. }
                ) {
                    out(event);
                }
                if let Some(notice) = also {
                    out(notice);
                }
            }
            if live && ended {
                settling.turn_running.store(false, Ordering::SeqCst);
                let waiter = lock(&waiter).clone();
                let task_of = lock(&buffer).session.clone();
                settle(
                    settling.clone(),
                    folder.clone(),
                    waiter,
                    Arc::clone(&out),
                    Arc::clone(&current),
                    generation,
                    kept_turn.map(|(session, ms)| (Arc::clone(&store), session, ms)),
                    task_of,
                );
            }
        })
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
        let title = title
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.chars().take(200).collect::<String>());
        {
            let mut inner = lock(&self.inner);
            if inner.folder.as_deref() != Some(folder.as_path()) {
                self.leave_for(&mut inner, Some(folder.clone()));
            }
        }
        self.store.opened(&folder);
        if let Some(id) = session.filter(|id| resume && !id.is_empty()) {
            let state = self.store.folder(&folder);
            let known = state
                .sessions
                .get(id)
                .and_then(|note| note.engine)
                .or_else(|| {
                    (state.session_id.as_deref() == Some(id))
                        .then_some(state.engine)
                        .flatten()
                });
            let engine = known.unwrap_or_else(|| self.chosen());
            let now = Local::now().timestamp_millis();
            self.store.update(&folder, |state| {
                if state.session_id.as_deref() != Some(id) {
                    state.stopped_at = None;
                    state.stopped_ms = None;
                }
                state.session_id = Some(id.to_owned());
                state.engine = Some(engine);
            });
            self.store.note_session(&folder, id, |note| {
                note.opened_ms = Some(now);
                if note.title.is_none() {
                    note.title.clone_from(&title);
                }
            });
        }
        self.open_session_in(
            &folder,
            resume,
            session.filter(|id| resume && !id.is_empty()),
            title,
        )
    }

    fn open_session_in(
        &self,
        folder: &Path,
        resume: bool,
        session: Option<&str>,
        title: Option<String>,
    ) -> AgentResult<Opened> {
        let folder = folder.to_path_buf();
        if study::needs_upgrade(&folder) {
            return Err(AgentError(
                "An earlier Magnesium set this space up. Upgrade it from the space’s page first."
                    .into(),
            ));
        }
        let mut inner = lock(&self.inner);
        let saved_state = self.store.folder(&folder);
        let engine = if let Some(engine) = session.and(saved_state.engine) {
            engine
        } else {
            self.chosen()
        };
        let running_session = lock(&inner.buffer).session.clone();
        let running = inner.conversation.is_some()
            && !lock(&inner.buffer).ended
            && inner.engine == engine
            && session.is_none_or(|id| running_session.as_deref() == Some(id));
        if running && resume {
            let session = lock(&inner.buffer).session.clone();
            let turns = session
                .map(|id| self.store.turns(&folder, &id))
                .unwrap_or_default();
            return Ok(Opened {
                resumed: true,
                turns,
                engine,
            });
        }
        let lesson = saved_state
            .session_id
            .clone()
            .filter(|_| resume && saved_state.engine.unwrap_or_default() == engine);
        if !resume {
            self.store.update(&folder, |state| {
                state.session_id = None;
                state.stopped_at = None;
                state.stopped_ms = None;
            });
        }
        if let (Some(id), Some(name)) = (lesson.as_deref(), title.as_ref()) {
            self.store.note_session(&folder, id, |note| {
                if note.title.is_none() {
                    note.title = Some(name.clone());
                }
            });
        }
        self.close_conversation(&mut inner);
        inner.engine = engine;
        inner.buffer = Arc::new(Mutex::new(Buffer {
            session: lesson.clone(),
            title: title.clone(),
            ended: true,
            ..Buffer::default()
        }));
        self.start_in(
            &mut inner,
            &folder,
            engine,
            lesson.as_deref(),
            title,
            HashSet::new(),
        )?;
        let turns = lesson
            .as_deref()
            .map(|id| self.store.turns(&folder, id))
            .unwrap_or_default();
        Ok(Opened {
            resumed: lesson.is_some(),
            turns,
            engine,
        })
    }

    fn is_over(&self, folder: &Path, lesson: &str, note: &SessionNote) -> bool {
        note.is_over(
            lesson,
            self.store.last_turn_ms(folder, lesson),
            Local::now().timestamp_millis(),
            i64::try_from(self.quiet.as_millis()).unwrap_or(i64::MAX),
        )
    }

    fn start_in(
        &self,
        inner: &mut Inner,
        folder: &Path,
        engine: Engine,
        lesson: Option<&str>,
        title: Option<String>,
        allowed: HashSet<String>,
    ) -> AgentResult<()> {
        let saved = self.store.folder(folder);
        let resume = lesson.and_then(|lesson| {
            let note = saved.sessions.get(lesson).cloned().unwrap_or_default();
            (!self.is_over(folder, lesson, &note)).then(|| note.conversation(lesson).to_owned())
        });
        let (model, effort) = self.start_on(&saved, lesson);
        let buffer = Arc::new(Mutex::new(Buffer {
            session: lesson.map(str::to_owned),
            conversation: resume.clone(),
            title,
            model: model.clone(),
            effort: effort.clone(),
            clean: resume.is_none(),
            ..Buffer::default()
        }));
        let waiter = Arc::new(Mutex::new(None));
        let stale = lock(&self.earlier).take();
        if let Some(mut stale) = stale {
            stale.conversation.close();
        }
        let (generation, before) = self.make_current();
        let started = self.harness_for(engine).start(
            StartOptions {
                folder: folder.to_path_buf(),
                lesson: lesson.map(str::to_owned),
                resume,
                allowed,
                payment: self.store.payment(),
                model,
                effort,
                permissions: self.store.permissions(),
            },
            self.sink_for(
                folder.to_path_buf(),
                Arc::clone(&buffer),
                generation,
                engine,
                Arc::clone(&waiter),
            ),
        );
        let conversation = match started {
            Ok(conversation) => conversation,
            Err(error) => {
                *lock(&self.current) = before;
                return Err(error);
            }
        };
        *lock(&waiter) = conversation.saved_waiter();
        if let Some(mut earlier) = inner.conversation.replace(conversation) {
            earlier.close();
        }
        self.settling.turn_running.store(false, Ordering::SeqCst);
        inner.buffer = buffer;
        inner.engine = engine;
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
        let note = self.store.folder(&folder).sessions.remove(&lesson);
        if !self.is_over(&folder, &lesson, &note.unwrap_or_default()) {
            return;
        }
        let allowed = match &inner.conversation {
            Some(conversation) if !conversation.at_work() => conversation.allowed(),
            _ => return,
        };
        let engine = inner.engine;
        let generation = *lock(&self.current);
        let buffer = Arc::clone(&inner.buffer);
        let kept = inner.conversation.take();
        if self
            .start_in(inner, &folder, engine, Some(&lesson), title, allowed)
            .is_err()
        {
            inner.conversation = kept;
            return;
        }
        let Some(conversation) = kept else {
            return;
        };
        let current = lock(&self.current);
        let mut kept = Some(Earlier {
            conversation,
            buffer,
            generation,
            after: *current,
            sent: Vec::new(),
        });
        if !lock(&inner.buffer).ready {
            std::mem::swap(&mut *lock(&self.earlier), &mut kept);
        }
        drop(current);
        if let Some(mut proven) = kept {
            proven.conversation.close();
        }
    }

    fn start_again_if_it_ended(&self, inner: &mut Inner) -> AgentResult<()> {
        let (ended, lesson, title) = {
            let buffer = lock(&inner.buffer);
            (buffer.ended, buffer.session.clone(), buffer.title.clone())
        };
        if inner.conversation.is_some() && !ended {
            return Ok(());
        }
        let (Some(folder), Some(lesson)) = (inner.folder.clone(), lesson) else {
            return Ok(());
        };
        let engine = inner.engine;
        self.start_in(inner, &folder, engine, Some(&lesson), title, HashSet::new())
    }

    fn with_conversation<T>(
        &self,
        act: impl FnOnce(&mut dyn Conversation) -> AgentResult<T>,
    ) -> AgentResult<T> {
        let mut inner = lock(&self.inner);
        let ended = lock(&inner.buffer).ended;
        let conversation = inner
            .conversation
            .as_mut()
            .filter(|_| !ended)
            .ok_or_else(|| {
                AgentError("The tutor is not running. Send your message again to start it.".into())
            })?;
        act(conversation.as_mut())
    }

    fn send_as(
        &self,
        shown: &str,
        sent: &str,
        typed: bool,
        signals: Option<Signals>,
    ) -> AgentResult<()> {
        let message = Sent {
            shown: shown.to_owned(),
            sent: sent.to_owned(),
            typed,
            signals,
        };
        let (buffer, folder) = {
            let mut inner = lock(&self.inner);
            self.go_on_clean_after_a_break(&mut inner);
            self.start_again_if_it_ended(&mut inner)?;
            (Arc::clone(&inner.buffer), inner.folder.clone())
        };
        hand_to(&buffer, &message);
        if let Some(folder) = &folder {
            let before = runtime::marks(folder).map(|rows| {
                rows.into_iter()
                    .map(|row| (row.id.clone(), row))
                    .collect::<HashMap<_, _>>()
            });
            {
                let mut watch = lock(&self.settling.watch);
                watch.seq += 1;
                watch.marks_before = before;
                watch.sent_ms = Local::now().timestamp_millis();
                watch.sitting_ended = false;
            }
            let mut seen = lock(&self.settling.seen);
            if seen.as_ref().is_none_or(|seen| &seen.folder != folder) {
                *seen = Some(Seen {
                    folder: folder.clone(),
                    plan: plan::read(folder),
                    goal_changed_ms: None,
                });
            }
        }
        self.settling.turn_running.store(true, Ordering::SeqCst);
        let (sent, waiting) = {
            let mut inner = lock(&self.inner);
            if !Arc::ptr_eq(&buffer, &inner.buffer) {
                hand_to(&inner.buffer, &message);
            }
            let generation = *lock(&self.current);
            let waiting = {
                let mut slot = lock(&self.earlier);
                match slot.as_mut().filter(|kept| kept.after == generation) {
                    Some(kept) => {
                        kept.sent.push(message);
                        Some(generation)
                    }
                    None => None,
                }
            };
            let ended = lock(&inner.buffer).ended;
            let sent = match inner.conversation.as_mut().filter(|_| !ended) {
                Some(conversation) => conversation.send(sent),
                None => Err(AgentError(
                    "The tutor is not running. Send your message again to start it.".into(),
                )),
            };
            (sent, waiting)
        };
        if let (Err(_), Some(after)) = (&sent, waiting) {
            fall_back(
                &self.inner,
                &self.earlier,
                &self.current,
                &self.settling.turn_running,
                after,
            );
            return Ok(());
        }
        if sent.is_err() {
            self.settling.turn_running.store(false, Ordering::SeqCst);
        }
        sent
    }

    pub fn send(&self, text: &str) -> AgentResult<()> {
        self.send_beside(text, None)
    }

    pub fn send_beside(&self, text: &str, signals: Option<Signals>) -> AgentResult<()> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        let signals = match signals {
            Some(signals) => signals,
            None if text.starts_with('/') && !text.contains(WINDOW_SAYS) => {
                return self.send_as(text, text, true, None);
            }
            None => Signals::default(),
        };
        signals.check()?;
        self.send_as(text, &signals.after(text), true, Some(signals))
    }

    pub fn send_new_lesson(&self, goal: &str) -> AgentResult<()> {
        let goal = goal.trim();
        if goal.is_empty() {
            return Ok(());
        }
        let engine = lock(&self.inner).engine;
        self.send_as(
            goal,
            &self.harness_for(engine).new_lesson(goal),
            false,
            None,
        )
    }

    pub fn wait_saved(&self, limit: Duration) -> bool {
        lock(&self.inner)
            .conversation
            .as_ref()
            .is_none_or(|conversation| conversation.wait_saved(limit))
    }

    pub fn interrupt(&self) -> AgentResult<()> {
        self.with_conversation(|conversation| conversation.interrupt())
    }

    pub fn decide(&self, id: &str, decision: Decision) -> AgentResult<()> {
        self.with_conversation(|conversation| conversation.decide(id, decision))
    }

    pub fn answer(&self, id: &str, answers: &[Answer]) -> AgentResult<()> {
        self.with_conversation(|conversation| conversation.answer(id, answers))
    }

    pub fn stop(&self, stopped_at: Option<&str>) -> AgentResult<()> {
        let folder = self.need_folder()?;
        let line = stopped_at
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned);
        self.store.update(&folder, |state| {
            state.stopped_at = line;
            state.stopped_ms = Some(Local::now().timestamp_millis());
        });
        self.close_conversation(&mut lock(&self.inner));
        Ok(())
    }

    pub fn attach(&self, source: &Path, group: &str) -> AgentResult<String> {
        self.attach_at(None, source, group)
    }

    pub fn attach_at(
        &self,
        folder: Option<&Path>,
        source: &Path,
        group: &str,
    ) -> AgentResult<String> {
        let folder = self.at(folder)?;
        files::hand_in(&folder, group, source).map_err(AgentError)
    }

    pub fn attach_bytes_at(
        &self,
        folder: Option<&Path>,
        name: &str,
        bytes: &[u8],
        group: &str,
    ) -> AgentResult<String> {
        let folder = self.at(folder)?;
        files::hand_in_bytes(&folder, group, name, bytes).map_err(AgentError)
    }

    pub fn add_material(&self, sources: &[PathBuf]) -> AgentResult<Added> {
        self.add_material_at(None, sources)
    }

    pub fn add_material_at(
        &self,
        folder: Option<&Path>,
        sources: &[PathBuf],
    ) -> AgentResult<Added> {
        let root = study::root(&self.at(folder)?);
        let (saved, problems) = material::copy_in(&root, sources);
        Ok(self.said(&root, saved, problems, false))
    }

    pub fn add_pasted_text(&self, text: &str) -> AgentResult<Added> {
        self.add_pasted_text_at(None, text)
    }

    pub fn add_pasted_text_at(&self, folder: Option<&Path>, text: &str) -> AgentResult<Added> {
        let root = study::root(&self.at(folder)?);
        let saved = material::save_text(&root, text).map_err(AgentError)?;
        Ok(self.said(&root, vec![saved], Vec::new(), true))
    }

    fn said(
        &self,
        root: &Path,
        saved: Vec<material::Saved>,
        problems: Vec<String>,
        pasted: bool,
    ) -> Added {
        let named: Vec<String> = saved
            .iter()
            .filter(|file| !file.key)
            .map(|file| file.relative.clone())
            .collect();
        let search = if named.is_empty() {
            None
        } else {
            runtime::searchable(root, &named)
        };
        material::report(&saved, problems, search.as_deref(), pasted)
    }

    pub fn source(&self, path: &str) -> AgentResult<files::Source> {
        self.source_at(None, path)
    }

    pub fn source_at(&self, folder: Option<&Path>, path: &str) -> AgentResult<files::Source> {
        files::source(&study::root(&self.at(folder)?), path).map_err(AgentError)
    }

    pub fn shareable_at(&self, folder: Option<&Path>, path: &str) -> AgentResult<PathBuf> {
        files::shareable(&study::root(&self.at(folder)?), path).map_err(AgentError)
    }

    pub fn source_pdf(&self, path: &str) -> AgentResult<Vec<u8>> {
        self.source_pdf_at(None, path)
    }

    pub fn source_pdf_at(&self, folder: Option<&Path>, path: &str) -> AgentResult<Vec<u8>> {
        files::source_pdf(&study::root(&self.at(folder)?), path).map_err(AgentError)
    }

    pub fn open_file(&self, path: &str) -> AgentResult<()> {
        self.open_file_at(None, path)
    }

    pub fn open_file_at(&self, folder: Option<&Path>, path: &str) -> AgentResult<()> {
        files::open(&self.at(folder)?, path).map_err(AgentError)
    }

    pub fn image(&self, path: &str) -> AgentResult<String> {
        self.image_at(None, path)
    }

    pub fn image_at(&self, folder: Option<&Path>, path: &str) -> AgentResult<String> {
        files::image(&self.at(folder)?, path).map_err(AgentError)
    }

    pub fn paper_start(&self, paper: &Paper, minutes: u32) -> AgentResult<PaperSitting> {
        self.paper_start_at(None, paper, minutes)
    }

    pub fn paper_start_at(
        &self,
        folder: Option<&Path>,
        paper: &Paper,
        minutes: u32,
    ) -> AgentResult<PaperSitting> {
        let folder = self.at(folder)?;
        let sitting = PaperSitting {
            target: paper.target.clone(),
            name: paper.name.clone(),
            path: Some(paper.path.clone()),
            minutes: minutes.clamp(1, 600),
            started_ms: Local::now().timestamp_millis(),
        };
        let saved = sitting.clone();
        self.store
            .update(&folder, |state| state.paper = Some(saved));
        let _ = files::openable(&study::root(&folder), &paper.path)
            .map_err(AgentError)
            .and_then(|file| files::launch(&file).map_err(AgentError));
        Ok(sitting)
    }

    pub fn paper_file(&self, paper: &Paper) -> AgentResult<PathBuf> {
        let root = study::root(&self.need_folder()?);
        files::openable(&root, &paper.path).map_err(AgentError)
    }

    pub fn paper_end(&self, hand_in: &[PathBuf]) -> AgentResult<Option<(String, String)>> {
        self.paper_end_at(None, hand_in)
    }

    pub fn paper_end_at(
        &self,
        folder: Option<&Path>,
        hand_in: &[PathBuf],
    ) -> AgentResult<Option<(String, String)>> {
        let folder = self.at(folder)?;
        let Some(sitting) = self.store.folder(&folder).paper else {
            return Ok(None);
        };
        let mut copied = Vec::new();
        for source in hand_in {
            copied.push(files::hand_in(&folder, &sitting.name, source).map_err(AgentError)?);
        }
        self.store.update(&folder, |state| state.paper = None);
        if copied.is_empty() {
            return Ok(None);
        }
        let used = ((Local::now().timestamp_millis() - sitting.started_ms) / 60_000).max(0);
        let used = used.min(i64::from(sitting.minutes) * 3);
        let words = format!(
            "Mark my {}. I used {} of {} minutes. My work: {}",
            sitting.name,
            used,
            sitting.minutes,
            copied.join(", ")
        );
        let papers = Signals {
            source: Some(SourceSeen::Closed),
            ..Signals::default()
        }
        .after(&self.harness_for(self.chosen()).papers(&words));
        Ok(Some((words, papers)))
    }

    pub fn send_shown(&self, shown: &str, sent: &str) -> AgentResult<()> {
        self.send_as(shown, sent, false, None)
    }

    pub fn set_block_minutes(&self, minutes: u32) {
        self.store.set_block_minutes(minutes);
    }

    pub fn shut_down(&self) {
        self.close_conversation(&mut lock(&self.inner));
    }
}

fn step_in_hand(steps: &[runtime::Step]) -> Option<StepBegun> {
    let at = steps.iter().position(|step| step.status == "doing")?;
    Some(StepBegun {
        n: at + 1,
        of: steps.len(),
        name: steps[at].step.clone(),
    })
}

#[allow(clippy::too_many_arguments)]
fn settle(
    settling: Settling,
    folder: PathBuf,
    waiter: Option<SavedWaiter>,
    out: EventSink,
    current: Arc<Mutex<u64>>,
    generation: u64,
    turn: Option<(Arc<Store>, String, i64)>,
    task_of: Option<String>,
) {
    let (seq, before, sent_ms) = {
        let mut watch = lock(&settling.watch);
        (watch.seq, watch.marks_before.take(), watch.sent_ms)
    };
    settling.pending.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        let mut counted = true;
        let release = |counted: &mut bool| {
            if std::mem::take(counted) {
                settling.pending.fetch_sub(1, Ordering::SeqCst);
            }
        };
        let live = || *lock(&current) == generation;
        let kept = waiter.as_ref().map(|wait| wait(SAVE_WAIT));
        let mut after = plan::read(&folder);
        let what = {
            let mut seen = lock(&settling.seen);
            let (what, mut goal_changed_ms) = match seen.as_ref().filter(|s| s.folder == folder) {
                Some(last) => (plan::changes(&last.plan, &after), last.goal_changed_ms),
                None => (Vec::new(), None),
            };
            if what
                .iter()
                .any(|part| matches!(part, PlanPart::Goal | PlanPart::Steps))
            {
                goal_changed_ms = Some(Local::now().timestamp_millis());
            }
            after.changed_ms = after.changed_ms.max(goal_changed_ms);
            *seen = Some(Seen {
                folder: folder.clone(),
                plan: after,
                goal_changed_ms,
            });
            what
        };
        if !what.is_empty() && live() {
            out(AgentEvent::PlanChanged { what });
        }
        let read_lesson = || -> (Option<Option<runtime::Lesson>>, bool) {
            let Some(conversation) = task_of.as_deref() else {
                return (None, false);
            };
            if lock(&settling.watch).seq != seq {
                return (None, true);
            }
            let lesson = runtime::lesson(&folder, Some(conversation));
            (lesson, lock(&settling.watch).seq != seq)
        };
        let told: Mutex<Option<(Option<String>, bool)>> = Mutex::new(None);
        let read_task = |told: &Mutex<Option<(Option<String>, bool)>>,
                         lesson: &Option<Option<runtime::Lesson>>| {
            if task_of.is_none() || lock(&settling.watch).seq != seq || !live() {
                return;
            }
            let Some(Some(lesson)) = lesson else {
                return;
            };
            let open = lesson.open_task.clone();
            let posed = open
                .as_ref()
                .is_some_and(|task| task.posed_at_ms >= sent_ms);
            let check = open.as_ref().is_some_and(|task| task.check);
            let task = open.map(|task| task.text);
            let mut told = lock(told);
            if told.as_ref() == Some(&(task.clone(), check)) {
                return;
            }
            if let Some((store, session, ms)) = &turn {
                store.note_task(&folder, session, *ms, task.as_deref(), posed, check);
            }
            if lock(&settling.watch).seq == seq && live() {
                let fallback = task.is_none();
                out(AgentEvent::OpenTask {
                    task: task.clone(),
                    posed,
                    fallback,
                    check,
                });
            }
            *told = Some((task, check));
        };
        let wished: Mutex<Option<bool>> = Mutex::new(None);
        let read_wish = |lesson: &Option<Option<runtime::Lesson>>| {
            let Some(Some(lesson)) = lesson else {
                return;
            };
            let mut wished = lock(&wished);
            if *wished == Some(lesson.answers_only) {
                return;
            }
            *wished = Some(lesson.answers_only);
            if lock(&settling.watch).seq == seq && live() {
                out(AgentEvent::AnswersOnly {
                    on: lesson.answers_only,
                });
            }
        };
        let stepped: Mutex<Option<Option<Option<StepBegun>>>> = Mutex::new(None);
        let read_step = |lesson: &Option<Option<runtime::Lesson>>, moved_on: bool| {
            let Some((store, session, ms)) = &turn else {
                return;
            };
            if task_of.is_none() {
                return;
            }
            let step = if moved_on {
                None
            } else {
                lesson.as_ref().map(|lesson| {
                    lesson
                        .as_ref()
                        .and_then(|lesson| step_in_hand(&lesson.steps))
                })
            };
            let mut stepped = lock(&stepped);
            if stepped.as_ref() == Some(&step) {
                return;
            }
            let began = store.note_step(&folder, session, *ms, step.clone());
            *stepped = Some(step);
            if let Some(StepBegun { n, of, name }) = began
                && lock(&settling.watch).seq == seq
                && live()
            {
                out(AgentEvent::StepBegun { n, of, name });
            }
        };
        let (lesson, moved_on) = read_lesson();
        read_task(&told, &lesson);
        read_wish(&lesson);
        read_step(&lesson, moved_on);
        let mut closed: Option<Vec<String>> = None;
        let read_closing = |closed: &mut Option<Vec<String>>| {
            {
                let watch = lock(&settling.watch);
                if watch.seq != seq || !watch.sitting_ended || !live() {
                    return;
                }
            }
            let Some(closing) = runtime::closing(&folder) else {
                return;
            };
            if closing.ended_ms.is_none_or(|ended| ended < sent_ms)
                || closing.lines.is_empty()
                || closed.as_ref() == Some(&closing.lines)
            {
                return;
            }
            if let Some((store, session, ms)) = &turn {
                store.note_closing(&folder, session, *ms, &closing.lines);
            }
            out(AgentEvent::Closing {
                lines: closing.lines.clone(),
            });
            *closed = Some(closing.lines);
        };
        read_closing(&mut closed);
        let mut marked_late = false;
        let mut found: Option<Vec<String>> = None;
        if let Some(mut before) = before {
            let once = kept == Some(true);
            let mut waited = 0;
            let mut read = false;
            let mut cut = false;
            for (look, at) in MARK_LOOKS_MS.iter().enumerate() {
                if look >= BUSY_LOOKS {
                    release(&mut counted);
                }
                let at = crate::drive::scaled_ms(*at);
                std::thread::sleep(Duration::from_millis(at - waited));
                waited = at;
                if lock(&settling.watch).seq != seq || !live() {
                    cut = true;
                    break;
                }
                let rows = runtime::marks(&folder);
                read |= rows.is_some();
                let (fresh, changed): (Vec<runtime::Mark>, Vec<runtime::Mark>) = rows
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|row| before.get(&row.id) != Some(row))
                    .partition(|row| !before.contains_key(&row.id));
                for mark in changed {
                    let was = before.insert(mark.id.clone(), mark.clone());
                    if live() {
                        let quiet = was.is_some_and(|was| was.same_answer(&mark));
                        out(AgentEvent::Marked { mark, quiet });
                    }
                }
                if !fresh.is_empty() {
                    marked_late = look > 0;
                    found = Some(fresh.iter().map(|mark| mark.id.clone()).collect());
                    if live() {
                        for mark in fresh {
                            out(AgentEvent::Marked { mark, quiet: false });
                        }
                    }
                    break;
                }
                if once {
                    break;
                }
            }
            if found.is_none() && read && !cut {
                found = Some(Vec::new());
            }
        }
        if let (Some(ids), Some((store, session, ms))) = (&found, &turn) {
            store.note_marks(&folder, session, *ms, ids);
        }
        if found.as_ref().is_some_and(|ids| !ids.is_empty()) && marked_late {
            let (lesson, moved_on) = read_lesson();
            if !moved_on && lesson.is_some() {
                read_task(&told, &lesson);
                read_wish(&lesson);
                read_step(&lesson, false);
            }
        }
        if closed.is_none() || marked_late {
            read_closing(&mut closed);
        }
        if lock(&settling.watch).seq == seq && live() {
            out(AgentEvent::Settled);
        }
        release(&mut counted);
    });
}
