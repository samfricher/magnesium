use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::ChildStdout;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use std::{iter, mem, thread};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::{
    AgentEvent, Answer, Decision, NoticeKind, Permissions, Question, Signals, WINDOW_SAYS, clip,
    lock,
};
use crate::claude::{self, OWN_TOOL};
use crate::clock::{self, now_ms};
use crate::manager::Desk;
use crate::models::{self, Pick, Running};
use crate::planner::{self, Planning, Run};
use crate::process::Process;
use crate::provider::Provider;
use crate::runtime::{self, Mark};
use crate::say::Say;
use crate::store::{AfterTurn, SessionNote, Turn};
use crate::stream::{
    Answered, Asked, Block, Call, Delta, Ended, Init, Line, MapWrites, Request, Stream, System,
};
use crate::trouble::{self, Notice};
use crate::{asks, paths, study};

const REFUSED: &str = "The learner refused this. Carry on without it, or say why it is needed.";
pub(crate) const NOT_RUNNING: &str =
    "The tutor is not running. Send your message again to start it.";
const STILL_ANSWERING: &str =
    "The tutor is still answering. Send your message again when it finishes.";
const NO_LONGER: &str = "That request is no longer waiting.";

pub(crate) struct Lesson {
    desk: Arc<Desk>,
    pub(crate) folder: PathBuf,
    pub(crate) provider: Provider,
    root: PathBuf,
    id: OnceLock<String>,
    title: Option<String>,
    planning: Arc<Planning>,
    on_page: Mutex<bool>,
    starting: Mutex<()>,
    marks: Mutex<Marks>,
    state: Mutex<State>,
}

#[derive(Default)]
struct Marks {
    known: Option<HashMap<String, Mark>>,
    sent_ms: i64,
}

#[derive(Default)]
struct State {
    process: Option<Arc<Process>>,
    resumed: Option<String>,
    ready: bool,
    turn: Phase,
    stopping: Option<Instant>,
    sent: Option<Sent>,
    telling: Option<String>,
    reply: Reply,
    cards: HashMap<String, Card>,
    asked: HashMap<String, Sender<Result<(), String>>>,
    allowed: HashSet<String>,
    on: Running,
    unopened: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Awaited,
    Running,
}

#[derive(Clone)]
pub(crate) struct Sent {
    pub shown: String,
    pub words: String,
    pub signals: Option<Signals>,
}

enum Card {
    Permission {
        input: Value,
        grant: Option<asks::Grant>,
    },
    Question {
        input: Value,
    },
}

#[derive(Default)]
struct Reply {
    writing: String,
    say: Option<Say>,
    said: Vec<String>,
    accepted: Option<String>,
    waits_for_turn: bool,
    turns: HashSet<String>,
    maps: MapWrites,
    given: Vec<String>,
    worked: bool,
    sitting_ended: bool,
    error: Option<String>,
}

impl Reply {
    fn half(&self) -> Option<String> {
        let half = self.writing.trim();
        (self.say.is_some() && !half.is_empty()).then(|| half.to_owned())
    }
}

#[derive(Deserialize)]
struct TurnSaid {
    recorded: Option<Vec<Value>>,
    corrected: Option<Vec<Value>>,
    sitting_ended: Option<String>,
    planning: Option<Brief>,
}

#[derive(Deserialize)]
struct Brief {
    target: String,
    brief: String,
    by: Option<String>,
}

fn spoken<T: for<'a> Deserialize<'a>>(content: &Value) -> Option<T> {
    let text = match content {
        Value::Array(parts) => parts.first()?["text"].as_str()?,
        text => text.as_str()?,
    };
    serde_json::from_str(text).ok()
}

impl Lesson {
    pub(crate) fn new(
        desk: &Arc<Desk>,
        folder: PathBuf,
        id: Option<&str>,
        title: Option<String>,
    ) -> Result<Arc<Self>, String> {
        let provider = desk
            .provider_at(&folder, id)
            .ok_or("Choose an AI account first.")?;
        let root = study::enclosing_root(&folder);
        let state = State {
            on: desk.starts_on(&folder, id),
            unopened: id.is_none(),
            ..State::default()
        };
        Ok(Arc::new(Self {
            provider,
            id: id.map_or_else(OnceLock::new, |id| OnceLock::from(id.to_owned())),
            planning: desk.planning(&root),
            desk: Arc::clone(desk),
            on_page: Mutex::new(true),
            state: Mutex::new(state),
            starting: Mutex::default(),
            marks: Mutex::default(),
            folder,
            root,
            title,
        }))
    }

    pub(crate) fn id(&self) -> Option<&str> {
        self.id.get().map(String::as_str)
    }

    pub(crate) fn on(&self) -> Running {
        self.state().on.clone()
    }

    pub(crate) fn busy(&self) -> bool {
        self.state().turn != Phase::Idle
    }

    pub(crate) fn runs(&self) -> bool {
        self.state().process.is_some()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn process(&self) -> Result<Arc<Process>, String> {
        let process = self.state().process.clone();
        process.ok_or_else(|| NOT_RUNNING.to_owned())
    }

    fn emit(&self, event: AgentEvent) {
        let on_page = lock(&self.on_page);
        if *on_page {
            (self.desk.out)(event);
        }
    }

    fn notice(&self, (kind, text): Notice) {
        self.emit(AgentEvent::Notice { kind, text });
    }

    fn note(&self, change: impl FnOnce(&mut SessionNote)) {
        if let Some(id) = self.id() {
            self.desk.store.note(&self.folder, id, change);
        }
    }

    fn was_left(id: &str, note: &SessionNote) -> bool {
        note.over.as_deref() == Some(note.conversation(id))
    }

    fn is_quiet(&self, id: &str, note: &SessionNote) -> bool {
        let last = self.desk.store.last_turn_ms(&self.folder, id);
        let began = note.conversations.last().map_or(0, |later| later.began_ms);
        last.is_some_and(|last| now_ms() - last.max(began) >= self.desk.quiet_ms)
    }

    pub(crate) fn start(self: &Arc<Self>) -> Result<(), String> {
        self.start_it(&lock(&self.starting))
    }

    fn start_it(self: &Arc<Self>, _starting: &MutexGuard<()>) -> Result<(), String> {
        let agent = self.desk.agent(self.provider)?;
        let resumed = self.id().and_then(|id| {
            let note = self.desk.store.lesson(&self.folder, id);
            let goes_on = agent.provider == Provider::Claude
                && !Self::was_left(id, &note)
                && !self.is_quiet(id, &note);
            goes_on.then(|| note.conversation(id).to_owned())
        });
        let settings = self.desk.store.settings();
        self.desk.prepare(&self.root, self.provider);
        let start = claude::Start {
            folder: &self.folder,
            lesson: self.id.get(),
            resume: resumed.as_ref(),
            guidance: (agent.provider == Provider::Claude)
                .then(|| runtime::teaching(&self.folder))
                .flatten(),
            payment: settings.payment.unwrap_or_default(),
            permissions: settings.permissions,
            on: &self.on(),
        };
        let (process, out) = Process::start(agent.lesson(&start)?)
            .map_err(|e| format!("The window could not start the tutor: {e}."))?;
        let mut state = self.state();
        state.process = Some(Arc::clone(&process));
        state.resumed = resumed;
        state.ready = false;
        drop(state);
        let hooks = json!({"PostToolBatch": [{"hookCallbackIds": ["step"]}]});
        let _ = process.request("hello", &json!({"subtype": "initialize", "hooks": hooks}));
        let lesson = Arc::clone(self);
        thread::spawn(move || lesson.listen(&process, out));
        if *lock(&self.on_page) {
            return Ok(());
        }
        self.close();
        Err(NOT_RUNNING.to_owned())
    }

    fn is_running(&self, process: &Arc<Process>) -> bool {
        let state = self.state();
        state
            .process
            .as_ref()
            .is_some_and(|now| Arc::ptr_eq(now, process))
    }

    fn listen(self: &Arc<Self>, process: &Arc<Process>, out: ChildStdout) {
        for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
            if !self.is_running(process) {
                break;
            }
            if let Ok(line) = serde_json::from_slice(&line) {
                self.hear(process, line);
            }
        }
        self.gone(process);
    }

    fn gone(self: &Arc<Self>, process: &Arc<Process>) {
        let (status, complaints) = process.ended(Duration::from_secs(12));
        let starting = lock(&self.starting);
        if !self.is_running(process) {
            return;
        }
        let mut state = self.state();
        state.process = None;
        state.asked.clear();
        let stopped = state.stopping.is_some();
        let working = state.turn != Phase::Idle;
        let unheard = if state.ready {
            None
        } else {
            state.resumed.take()
        };
        drop(state);
        let signed_out = trouble::signed_out(&complaints);
        let goes_on = !stopped && !signed_out && *lock(&self.on_page);
        if let Some(conversation) = unheard.filter(|_| goes_on) {
            self.note(|note| note.over = Some(conversation));
            if self.start_it(&starting).is_ok() && self.hand_over_again().is_ok() {
                return;
            }
        }
        if !stopped && signed_out {
            self.notice((NoticeKind::SignIn, trouble::SIGN_IN.into()));
        }
        if working {
            let error = (!stopped).then(|| "The tutor stopped before it finished.".to_owned());
            self.turn_over(stopped, error);
        }
        let detail = match (paths::last_words(&complaints), status) {
            (Some(line), _) => clip(line, 300),
            (None, Some(status)) if !status.success() => format!("It ended with {status}."),
            _ => "It ended without saying why.".to_owned(),
        };
        self.emit(AgentEvent::Exited { detail });
    }

    fn hear(self: &Arc<Self>, process: &Arc<Process>, line: Line) {
        match line {
            Line::System(System::Init(init)) => self.on_init(&init),
            Line::System(System::ApiRetry { error, attempt }) => {
                self.notice(trouble::retrying(error.as_deref(), attempt.unwrap_or(1)));
            }
            Line::System(System::HookResponse {
                hook_event,
                outcome,
                exit_code,
                stderr,
            }) => {
                let failed =
                    outcome.as_deref() == Some("error") || exit_code.is_some_and(|code| code != 0);
                if failed && hook_event.as_deref() == Some("SessionStart") {
                    self.notice(trouble::hook_failed(&stderr));
                }
            }
            Line::StreamEvent { event } => self.on_stream(event),
            Line::Assistant {
                error,
                is_api_error_message,
                message,
            } => {
                if error.is_some() || is_api_error_message == Some(true) {
                    self.state().reply.error = error;
                } else {
                    message
                        .blocks()
                        .into_iter()
                        .for_each(|block| self.on_block(block));
                }
            }
            Line::User { message } => message
                .blocks()
                .into_iter()
                .filter(|block| matches!(block, Block::ToolResult { .. }))
                .for_each(|block| self.on_block(block)),
            Line::Result(ended) => self.on_result(&ended),
            Line::RateLimitEvent { rate_limit_info } => {
                if let Some(notice) = trouble::at_a_limit(&rate_limit_info) {
                    self.notice(notice);
                }
            }
            Line::ControlRequest {
                request_id,
                request,
            } => match request {
                Request::HookCallback { input } => {
                    process.respond(&request_id, &self.on_step(&input));
                }
                Request::CanUseTool(asked) => self.on_ask(process, request_id, asked),
                Request::Other => {
                    let error = "the Magnesium window does not handle this request";
                    let refused =
                        json!({"subtype": "error", "request_id": request_id, "error": error});
                    let _ = process.tell(&json!({"type": "control_response", "response": refused}));
                }
            },
            Line::ControlResponse { response } => self.on_answer(response),
            Line::ControlCancelRequest { request_id: id } => {
                let withdrawn = self.state().cards.remove(&id);
                if withdrawn.is_some() {
                    self.emit(AgentEvent::Withdrawn { id });
                }
            }
            Line::System(System::Other) | Line::Other => {}
        }
    }

    fn on_init(&self, init: &Init) {
        let mut state = self.state();
        if mem::replace(&mut state.ready, true) {
            drop(state);
            return self.leave_if_cleared(&init.session_id);
        }
        if let Some(model) = &init.model {
            state.on.model = Some(models::id_in(
                &self.desk.store.models(self.provider).models,
                model,
            ));
        }
        let Running { model, effort } = state.on.clone();
        drop(state);
        let id = self.id.get_or_init(|| init.session_id.clone());
        let provider = Some(self.provider);
        self.note(|note| {
            note.provider = provider;
            note.began(id, init.session_id.clone());
            note.opened_ms = Some(now_ms());
            note.title = note.title.take().or_else(|| self.title.clone());
            (note.model, note.effort) = (model, effort);
        });
        let claude = provider == Some(Provider::Claude);
        if claude {
            for notice in trouble::at_start(init, &self.desk.store.settings()) {
                self.notice(notice);
            }
        }
        self.emit(AgentEvent::Ready {
            session_id: id.clone(),
            problems: if claude {
                trouble::problems(init)
            } else {
                Vec::new()
            },
            plugin_missing: claude && trouble::plugin_missing(init),
            model: init.model.clone(),
        });
    }

    fn leave_if_cleared(&self, now: &str) {
        if let Some(id) = self.id() {
            let note = self.desk.store.lesson(&self.folder, id);
            let conversation = note.conversation(id);
            if conversation != now {
                self.note(|note| note.over = Some(conversation.to_owned()));
            }
        }
    }

    fn on_answer(&self, response: Answered) {
        let (id, said) = match response {
            Answered::Success {
                request_id,
                response,
            } => (request_id, Ok(response)),
            Answered::Error { request_id, error } => (
                request_id,
                Err(clip(error.as_deref().unwrap_or("it refused"), 300)),
            ),
        };
        if id == "hello" {
            let models = said.ok().and_then(|reply| models::parse(&reply));
            let known = |list: &Vec<_>, model: &String| models::find(list, model).is_some();
            let missing = self
                .on()
                .model
                .filter(|on| models.as_ref().is_some_and(|list| !known(list, on)));
            self.desk.store.received_models(self.provider, models);
            if let Some(model) = missing {
                self.notice(self.desk.not_offered(model));
            }
        } else if let Some(asked) = self.state().asked.remove(&id) {
            let _ = asked.send(said.map(drop));
        }
    }

    fn on_stream(&self, event: Stream) {
        match event {
            Stream::MessageStart => {
                self.drop_what_was_begun();
                let mut state = self.state();
                let before = mem::replace(&mut state.turn, Phase::Running);
                let heard = state.telling.take();
                drop(state);
                self.planning.heard(heard.as_ref());
                if before != Phase::Running {
                    self.emit(AgentEvent::TurnStarted);
                }
            }
            Stream::ContentBlockStart { content_block } => {
                let says =
                    matches!(&content_block, Block::ToolUse(call) if call.own() == Some("say"));
                self.state().reply.say = says.then(Say::default);
                match content_block {
                    Block::ToolUse(call) if !says => self.working(&call),
                    Block::Thinking | Block::RedactedThinking => {
                        self.emit(AgentEvent::Working {
                            doing: Some("thinking".into()),
                        });
                    }
                    _ => {}
                }
            }
            Stream::ContentBlockDelta {
                delta: Delta::Text { text },
            } => self.show(text),
            Stream::ContentBlockDelta {
                delta: Delta::Input { partial_json },
            } => {
                let more = self
                    .state()
                    .reply
                    .say
                    .as_mut()
                    .map(|say| say.more(&partial_json));
                self.show(more.unwrap_or_default());
            }
            Stream::ContentBlockDelta { .. } | Stream::Other => {}
        }
    }

    fn show(&self, text: String) {
        if !text.is_empty() {
            self.state().reply.writing.push_str(&text);
            self.emit(AgentEvent::TextDelta { text });
        }
    }

    fn drop_what_was_begun(&self) {
        let begun = mem::take(&mut self.state().reply.writing);
        if !begun.is_empty() {
            self.emit(AgentEvent::TextDropped);
        }
    }

    fn done(&self, text: String) {
        let mut state = self.state();
        state.reply.writing.clear();
        state.reply.said.push(text.clone());
        drop(state);
        self.emit(AgentEvent::TextDone { text });
    }

    fn working(&self, call: &Call) {
        let doing = trouble::doing(call, &self.folder);
        self.emit(AgentEvent::Working { doing });
    }

    fn on_block(self: &Arc<Self>, block: Block) {
        if self.state().reply.maps.landed(&block) && *lock(&self.on_page) {
            self.desk.map_written(&self.folder);
        }
        match block {
            Block::Text { text } if !text.trim().is_empty() => self.done(text),
            Block::ToolUse(call) if call.own() == Some("say") => {
                let mut state = self.state();
                state.reply.say = None;
                let whole = call.input["reply"].as_str().unwrap_or_default();
                let unseen = whole
                    .strip_prefix(&*state.reply.writing)
                    .unwrap_or_default()
                    .to_owned();
                drop(state);
                self.show(unseen);
            }
            Block::ToolUse(call) => {
                let mut state = self.state();
                state.reply.worked = true;
                state.unopened &= !matches!(call.own(), Some("turn" | "context"));
                if call.own() == Some("turn") {
                    state.reply.turns.insert(call.id.clone());
                }
                drop(state);
                self.working(&call);
            }
            Block::ToolResult {
                tool_use_id,
                content,
            } => {
                let of_a_turn = self.state().reply.turns.remove(&tool_use_id);
                if let Some(said) = spoken(&content).filter(|_| of_a_turn) {
                    self.on_turn_said(said);
                }
            }
            _ => {}
        }
    }

    fn on_turn_said(self: &Arc<Self>, said: TurnSaid) {
        self.state().reply.sitting_ended |= said.sitting_ended.is_some();
        if (said.recorded.is_some() || said.corrected.is_some())
            && let Some(rows) = runtime::marks(&self.folder)
        {
            self.compare(&mut lock(&self.marks), rows);
        }
        let wanted = said.planning.filter(|_| *lock(&self.on_page));
        if let Some(Brief { target, brief, by }) = wanted {
            self.plan(&target, &brief, by.as_deref() != Some("runtime"));
        }
    }

    fn plan(self: &Arc<Self>, target: &str, brief: &str, asked: bool) {
        let (Ok(agent), Some(runtime)) = (self.desk.agent(self.provider), runtime::program())
        else {
            return;
        };
        let run = Run {
            agent,
            runtime,
            folder: self.folder.clone(),
            root: self.root.clone(),
            payment: self.desk.store.settings().payment.unwrap_or_default(),
            on: self.on(),
            target: target.trim().to_owned(),
            asked,
            time: planner::PLAN_TIME,
        };
        let (desk, lesson) = (Arc::clone(&self.desk), Arc::clone(self));
        let mapped = move || desk.map_written(&lesson.folder);
        let lesson = Arc::clone(self);
        self.planning.begin(run, brief, mapped, move || {
            lesson.tell_what_was_unheard(&mut lock(&lesson.marks));
        });
    }

    fn tell_what_was_unheard(&self, marks: &mut Marks) -> bool {
        let Ok(_no_message_is_going) = self.starting.try_lock() else {
            return false;
        };
        let was_left = self
            .id()
            .is_some_and(|id| Self::was_left(id, &self.desk.store.lesson(&self.folder, id)));
        let on_page = lock(&self.on_page);
        let mut state = self.state();
        if was_left || !*on_page || !state.ready || state.turn != Phase::Idle {
            return false;
        }
        let sent_ms = now_ms();
        let report = lock(&self.planning.unheard).first().cloned();
        let process = state.process.as_ref();
        let told = report.filter(|report| process.is_some_and(|it| it.say(report).is_ok()));
        if told.is_none() {
            return false;
        }
        marks.sent_ms = sent_ms;
        state.telling = told;
        state.turn = Phase::Running;
        (self.desk.out)(AgentEvent::TurnStarted);
        true
    }

    fn on_step(&self, step: &Value) -> Value {
        let (mut turned, mut own, mut worked) = (false, true, true);
        for call in step["tool_calls"].as_array().into_iter().flatten() {
            let name = call["tool_name"].as_str().unwrap_or_default();
            let answer: Option<Value> = spoken(&call["tool_response"]);
            match (name.strip_prefix(OWN_TOOL), answer) {
                (Some("say"), Some(answer)) => {
                    let reply = call["tool_input"]["reply"].as_str().unwrap_or_default();
                    self.done(reply.to_owned());
                    let mut state = self.state();
                    state.reply.accepted = Some(reply.to_owned());
                    state.reply.waits_for_turn = answer["next"].is_string();
                }
                (Some("say"), None) => {
                    self.drop_what_was_begun();
                    worked = false;
                }
                (Some("turn"), Some(_)) => turned = true,
                (Some("turn"), None) => worked = false,
                _ => own = false,
            }
        }
        let mut state = self.state();
        let reply = &mut state.reply;
        reply.waits_for_turn &= !turned;
        reply.accepted.take_if(|_| !own);
        let ends = worked && !reply.waits_for_turn;
        let (accepted, said) = (reply.accepted.clone(), reply.said.clone());
        drop(state);
        let Some(accepted) = accepted.filter(|_| ends) else {
            return json!({});
        };
        let mut ending = step.clone();
        ending["hook_event_name"] = "Stop".into();
        ending["last_assistant_message"] = accepted.into();
        ending["said"] = said.into();
        runtime::keep_reply(&self.folder, self.id().unwrap_or_default(), &ending);
        json!({"continue": false, "stopReason": "The learner has your reply."})
    }

    fn on_result(&self, ended: &Ended) {
        let models = self.desk.store.models(self.provider).models;
        let mut state = self.state();
        let stopped = state.stopping.is_some();
        let ok = stopped || !ended.failed();
        let unopened = ok && !stopped && mem::take(&mut state.unopened);
        let code = state.reply.error.take().unwrap_or_default();
        drop(state);
        let error = match (!ok).then(|| trouble::of_a_turn(ended, &code, &models)) {
            Some(Ok(notice)) => {
                self.notice(notice);
                None
            }
            Some(Err(error)) => Some(error),
            None => None,
        };
        self.turn_over(ok, error);
        if unopened {
            self.notice(trouble::unopened(&self.on(), &models));
        }
    }

    fn turn_over(&self, ok: bool, error: Option<String>) {
        let mut marks = lock(&self.marks);
        let mut state = self.state();
        state.turn = Phase::Idle;
        let told = state.telling.take();
        state.cards.clear();
        let interrupted = state.stopping.take().is_some();
        let sent = state.sent.take();
        let half = state.reply.half();
        let written = &mut state.reply;
        let unfinished = mem::take(&mut written.writing);
        let tutor = mem::take(&mut written.said)
            .into_iter()
            .chain(iter::once(unfinished));
        let tutor: Vec<String> = tutor.filter(|part| !part.trim().is_empty()).collect();
        drop(state);
        self.planning
            .heard(told.as_ref().filter(|_| ok && !interrupted));
        self.keep_the_half(sent.as_ref(), half);
        self.emit(AgentEvent::TurnEnded {
            ok,
            interrupted,
            error,
        });
        let after = self.settle(&mut marks);
        let sent = sent.filter(|sent| !sent.shown.is_empty());
        let worth_keeping = !tutor.is_empty() || (sent.is_some() && ok);
        if let Some(id) = self.id().filter(|_| worth_keeping) {
            let (learner, signals) = sent
                .map(|sent| (sent.shown, sent.signals))
                .unwrap_or_default();
            let (session, tutor) = (id.to_owned(), tutor.join("\n\n"));
            let turn = Turn {
                session,
                ms: now_ms(),
                learner,
                tutor,
                interrupted,
                signals,
                after,
            };
            if let Err(why) = self.desk.store.append(&self.folder, &turn) {
                let text = format!(
                    "This turn could not be saved on this Mac, so it will not be here when you open the lesson again: {why}."
                );
                self.notice((NoticeKind::Other, text));
            }
        }
        let goes_on = ok && !interrupted && self.tell_what_was_unheard(&mut marks);
        if !goes_on {
            self.emit(AgentEvent::Settled);
        }
    }

    fn keep_the_half(&self, sent: Option<&Sent>, half: Option<String>) {
        let told = sent.is_some_and(|sent| sent.signals.is_some());
        if told || half.is_some() {
            self.note(|note| note.cut_off = half);
        }
    }

    fn settle(&self, marks: &mut Marks) -> AfterTurn {
        let mut after = AfterTurn::default();
        let found = self
            .id()
            .and_then(|id| runtime::after_reply(&self.folder, id));
        if let Some(found) = found {
            self.compare(marks, found.marks);
            if let Some(lesson) = found.lesson {
                let open = lesson.open_task;
                after.noted = true;
                after.posed = open
                    .as_ref()
                    .is_some_and(|task| task.posed_at_ms >= marks.sent_ms);
                after.check = open.as_ref().is_some_and(|task| task.check);
                after.task = open.map(|task| task.text);
                let (task, posed, check) = (after.task.clone(), after.posed, after.check);
                self.emit(AgentEvent::OpenTask { task, posed, check });
            }
        }
        let reply = mem::take(&mut self.state().reply);
        after.mark_ids = marks.known.is_some().then_some(reply.given);
        if reply.sitting_ended
            && let Some(lines) = runtime::closing(&self.folder)
        {
            after.closing = Some(lines.clone());
            self.emit(AgentEvent::Closing { lines });
        }
        if reply.worked {
            self.emit(AgentEvent::PlanChanged);
        }
        after
    }

    fn compare(&self, marks: &mut Marks, rows: Vec<Mark>) {
        let known = marks.known.get_or_insert_with(|| {
            let sent = clock::minute(marks.sent_ms);
            let earlier = rows.iter().filter(|mark| mark.at < sent);
            earlier
                .map(|mark| (mark.id.clone(), mark.clone()))
                .collect()
        });
        let held: HashSet<&String> = rows.iter().map(|mark| &mark.id).collect();
        for (id, _) in known.extract_if(|id, _| !held.contains(id)) {
            self.emit(AgentEvent::Unmarked { id });
        }
        for mark in rows {
            let was = known.insert(mark.id.clone(), mark.clone());
            if was.is_none() {
                self.state().reply.given.push(mark.id.clone());
            }
            if was.as_ref() != Some(&mark) {
                let quiet = was.is_some_and(|was| was.same_answer(&mark));
                self.emit(AgentEvent::Marked { mark, quiet });
            }
        }
    }

    fn on_ask(&self, process: &Process, id: String, asked: Asked) {
        if asked.tool == "AskUserQuestion" {
            let questions: Vec<Question> = asked.input["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|question| Question::deserialize(question).ok())
                .filter(|question| !question.question.trim().is_empty())
                .collect();
            if questions.is_empty() {
                let message = "The question had no text. Ask it in your reply.";
                return process.respond(&id, &json!({"behavior": "deny", "message": message}));
            }
            let card = Card::Question { input: asked.input };
            self.state().cards.insert(id.clone(), card);
            return self.emit(AgentEvent::Question { id, questions });
        }
        let ask = asks::describe(&asked, &self.folder);
        let grant = asks::grant(&asked, &self.folder);
        let always = grant.as_ref().map(|grant| grant.label.clone());
        let input = asked.input;
        let mut state = self.state();
        if let Some(grant) = &grant
            && state.allowed.contains(&grant.key())
        {
            return process.respond(&id, &allowed(&input, &grant.rules));
        }
        state
            .cards
            .insert(id.clone(), Card::Permission { input, grant });
        drop(state);
        let asks::Ask {
            title,
            detail,
            exact,
        } = ask;
        self.emit(AgentEvent::Permission {
            id,
            title,
            detail,
            exact,
            always,
        });
    }

    pub(crate) fn decide(&self, id: &str, decision: Decision) -> Result<(), String> {
        let process = self.process()?;
        let mut state = self.state();
        let Some(Card::Permission { input, grant }) = state.cards.remove(id) else {
            return Err(NO_LONGER.to_owned());
        };
        let response = match (decision, grant) {
            (Decision::Refuse, _) => json!({"behavior": "deny", "message": REFUSED}),
            (Decision::AllowAlways, Some(grant)) => {
                if !grant.lasting {
                    state.allowed.insert(grant.key());
                }
                allowed(&input, &grant.rules)
            }
            (Decision::AllowOnce | Decision::AllowAlways, _) => allowed(&input, &[]),
        };
        drop(state);
        process.respond(id, &response);
        Ok(())
    }

    pub(crate) fn answer(&self, id: &str, answers: Vec<Answer>) -> Result<(), String> {
        let process = self.process()?;
        let card = self.state().cards.remove(id);
        let Some(Card::Question { mut input }) = card else {
            return Err(NO_LONGER.to_owned());
        };
        let answers = answers.into_iter();
        input["answers"] = answers
            .map(|it| (it.question, Value::from(it.chosen.join(", "))))
            .collect();
        process.respond(id, &allowed(&input, &[]));
        Ok(())
    }

    fn is_due_a_clean_start(&self) -> bool {
        let state = self.state();
        let rests = state.ready && state.turn == Phase::Idle && state.cards.is_empty();
        drop(state);
        self.id().filter(|_| rests).is_some_and(|id| {
            let note = self.desk.store.lesson(&self.folder, id);
            Self::was_left(id, &note) || self.is_quiet(id, &note) && !self.planning.going()
        })
    }

    pub(crate) fn send(
        self: &Arc<Self>,
        shown: &str,
        words: String,
        signals: Option<Signals>,
    ) -> Result<(), String> {
        let starting = lock(&self.starting);
        if self.runs() && self.is_due_a_clean_start() {
            self.leave_the_process();
        }
        if !self.runs() {
            self.start_it(&starting)?;
        }
        let mut marks = lock(&self.marks);
        if marks.known.is_none() {
            let rows = runtime::marks(&self.folder).map(Vec::into_iter);
            marks.known = rows.map(|rows| rows.map(|mark| (mark.id.clone(), mark)).collect());
        }
        let sent_ms = now_ms();
        self.hand_over(Sent {
            shown: shown.to_owned(),
            words,
            signals,
        })?;
        marks.sent_ms = sent_ms;
        Ok(())
    }

    fn hand_over_again(&self) -> Result<(), String> {
        let mut state = self.state();
        state.turn = Phase::Idle;
        let sent = state.sent.take();
        drop(state);
        sent.map_or(Ok(()), |sent| self.hand_over(sent))
    }

    fn hand_over(&self, sent: Sent) -> Result<(), String> {
        let process = self.process()?;
        let words = sent.words.clone();
        let mut state = self.state();
        if state.turn != Phase::Idle {
            return Err(STILL_ANSWERING.to_owned());
        }
        state.sent = Some(sent);
        state.turn = Phase::Awaited;
        drop(state);
        process.say(&words).or_else(|why| {
            let mut state = self.state();
            if !state.ready && state.resumed.is_some() {
                return Ok(());
            }
            state.sent = None;
            state.turn = Phase::Idle;
            Err(why)
        })
    }

    pub(crate) fn send_from_the_line(
        self: &Arc<Self>,
        text: &str,
        signals: Option<Signals>,
    ) -> Result<(), String> {
        let text = text.trim();
        if signals.is_none() && text.starts_with('/') && !text.contains(WINDOW_SAYS) {
            return self.send(text, text.to_owned(), None);
        }
        let signals = signals.unwrap_or_default();
        let mut words = signals.after(text);
        let note = self.id().map(|id| self.desk.store.lesson(&self.folder, id));
        if let Some(half) = note.and_then(|note| note.cut_off) {
            words.push_str(&format!("\nReply cut off: {}", json!(half)));
        }
        self.send(text, words, Some(signals))
    }

    fn ask(&self, id: &str, request: &Value) -> Result<(), String> {
        let process = self.process()?;
        let (tell, told) = channel();
        self.state().asked.insert(id.to_owned(), tell);
        process.request(id, request)?;
        let answer = told.recv_timeout(Duration::from_secs(8));
        answer.unwrap_or_else(|_| Err("it did not answer".into()))
    }

    pub(crate) fn change_model(&self, pick: &Pick) -> Result<(), String> {
        if self.runs() {
            self.tell_the_model(pick)?;
        }
        self.state().on = Running {
            model: Some(pick.model.clone()),
            effort: pick.effort.clone(),
        };
        Ok(())
    }

    fn tell_the_model(&self, pick: &Pick) -> Result<(), String> {
        let model = json!({"subtype": "set_model", "model": pick.model});
        let effort =
            json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": pick.effort}});
        self.ask("model", &model)
            .map_err(|why| format!("The tutor did not change the model: {why}."))?;
        self.ask("effort", &effort)
            .map_err(|why| format!("The tutor did not change the effort: {why}."))
    }

    pub(crate) fn set_permissions(&self, permissions: Permissions) -> Result<(), String> {
        let mode = match permissions {
            Permissions::Auto => "auto",
            Permissions::Ask => "default",
        };
        self.ask(
            "permissions",
            &json!({"subtype": "set_permission_mode", "mode": mode}),
        )
        .map_err(|why| format!("The tutor did not change who decides: {why}."))
    }

    pub(crate) fn interrupt(self: &Arc<Self>) -> Result<(), String> {
        let process = self.process()?;
        let mut state = self.state();
        if state.turn == Phase::Idle {
            return Ok(());
        }
        let now = Some(Instant::now());
        state.stopping = now;
        drop(state);
        process
            .interrupt()
            .inspect_err(|_| self.state().stopping = None)?;
        let lesson = Arc::clone(self);
        process.end_in(Duration::from_secs(8), move || {
            lesson.state().stopping == now
        });
        Ok(())
    }

    fn leave_the_process(&self) {
        if let Some(process) = self.state().process.take() {
            process.hang_up();
            process.end_in(Duration::from_secs(6), || true);
        }
    }

    pub(crate) fn close(&self) {
        *lock(&self.on_page) = false;
        let mut state = self.state();
        let Some(process) = state.process.clone() else {
            return;
        };
        if state.turn != Phase::Idle {
            state.stopping = Some(Instant::now());
            let (sent, half) = (state.sent.clone(), state.reply.half());
            drop(state);
            let _ = process.interrupt();
            self.keep_the_half(sent.as_ref(), half);
        }
        process.hang_up();
        process.end_in(Duration::from_secs(6), || true);
    }
}

fn allowed(input: &Value, rules: &[Value]) -> Value {
    let mut allowed = json!({"behavior": "allow", "updatedInput": input});
    if !rules.is_empty() {
        allowed["updatedPermissions"] = rules.into();
    }
    allowed
}
