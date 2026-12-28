use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{Payment, Permissions, Signals, lock};
use crate::clock::now_ms;
use crate::models::{self, ModelOption, Pick};
use crate::paths;

const MOST_SPACES: usize = 24;

pub const HOME_ENV: &str = "MAGNESIUM_APP_HOME";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderState {
    pub session_id: Option<String>,
    pub prepared_by: Option<String>,
    pub opened_ms: Option<i64>,
    pub sessions: BTreeMap<String, SessionNote>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionNote {
    pub title: Option<String>,
    pub opened_ms: Option<i64>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub conversations: Vec<LaterConversation>,
    pub over: Option<String>,
    pub cut_off: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaterConversation {
    pub id: String,
    pub began_ms: i64,
}

impl SessionNote {
    pub fn conversation<'a>(&'a self, lesson: &'a str) -> &'a str {
        self.conversations
            .last()
            .map_or(lesson, |later| later.id.as_str())
    }

    pub fn began(&mut self, lesson: &str, conversation: &str) {
        if self.conversation(lesson) != conversation {
            self.conversations.push(LaterConversation {
                id: conversation.to_owned(),
                began_ms: now_ms(),
            });
        }
    }

    pub fn is_over(&self, lesson: &str, last_turn_ms: Option<i64>, quiet_ms: i64) -> bool {
        let began = self.conversations.last().map_or(0, |later| later.began_ms);
        self.over.as_deref() == Some(self.conversation(lesson))
            || last_turn_ms.is_some_and(|last| now_ms() - last.max(began) >= quiet_ms)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    recent: Vec<String>,
    folders: BTreeMap<String, FolderState>,
    models: ModelList,
    #[serde(flatten)]
    settings: Settings,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub payment: Option<Payment>,
    pub permissions: Permissions,
    pub pick: Option<Pick>,
    pub window: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelList {
    pub models: Vec<ModelOption>,
    pub at_ms: Option<i64>,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NotedTask {
    pub task: Option<String>,
    pub check: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct LessonPage {
    pub from: usize,
    pub turns: Vec<Turn>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_task: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_noted: Option<NotedTask>,
}

#[derive(Deserialize)]
pub struct TurnHead {
    pub session: String,
    pub ms: i64,
    pub learner: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Turn {
    pub session: String,
    pub ms: i64,
    pub learner: String,
    pub tutor: String,
    pub interrupted: bool,
    pub signals: Option<Signals>,
    pub task: Option<String>,
    pub posed: bool,
    pub noted: bool,
    pub check: bool,
    pub mark_ids: Option<Vec<String>>,
    pub closing: Option<Vec<String>>,
}

impl Turn {
    fn add(&mut self, found: Turn) {
        if found.noted {
            self.noted = true;
            self.task = found.task;
            self.posed = found.posed;
            self.check = found.check;
        }
        self.mark_ids = found.mark_ids.or(self.mark_ids.take());
        self.closing = found.closing.or(self.closing.take());
    }
}

pub struct Store {
    root: PathBuf,
    data: Mutex<Data>,
}

pub fn default_root() -> PathBuf {
    let named = |name| env::var_os(name).filter(|v| !v.is_empty());
    if let Some(root) = named(HOME_ENV) {
        return PathBuf::from(root);
    }
    let home = paths::home();
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/dev.magnesium.window")
    } else {
        named("XDG_DATA_HOME")
            .map_or_else(|| home.join(".local/share"), PathBuf::from)
            .join("magnesium-window")
    }
}

fn key(folder: &Path) -> String {
    folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn file_name(folder_key: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in folder_key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let name: String = crate::study::named(Path::new(folder_key))
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    format!("{name}-{hash:016x}.jsonl")
}

impl Store {
    pub fn open() -> Self {
        Self::at(default_root())
    }

    pub fn at(root: PathBuf) -> Self {
        let file = root.join("state.json");
        let read = fs::read(&file).and_then(|text| Ok(serde_json::from_slice(&text)?));
        let data = read.unwrap_or_else(|error| {
            if error.kind() != ErrorKind::NotFound {
                eprintln!("the window's state could not be read and was set aside: {error}");
                let _ = fs::rename(&file, root.join("state.unreadable.json"));
            }
            Data::default()
        });
        Self {
            root,
            data: Mutex::new(data),
        }
    }

    fn change<T>(&self, change: impl FnOnce(&mut Data) -> T) -> T {
        let mut data = lock(&self.data);
        let changed = change(&mut data);
        if let Err(error) = self.save(&data) {
            eprintln!("the window's state was not saved: {error}");
        }
        changed
    }

    fn save(&self, data: &Data) -> std::io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let temp = self.root.join("state.json.tmp");
        fs::write(&temp, serde_json::to_string_pretty(data)?)?;
        fs::rename(&temp, self.root.join("state.json"))
    }

    pub fn recent(&self) -> Vec<String> {
        let mut recent = lock(&self.data).recent.clone();
        recent.retain(|folder| Path::new(folder).is_dir());
        recent
    }

    pub fn opened(&self, folder: &Path) {
        let key = key(folder);
        self.change(|data| {
            data.recent.retain(|other| other != &key);
            data.recent.insert(0, key.clone());
            data.recent.truncate(MOST_SPACES);
            data.folders.entry(key).or_default().opened_ms = Some(now_ms());
        });
    }

    pub fn add_folders(&self, folders: &[PathBuf]) -> usize {
        self.change(|data| {
            if data.recent.len() + folders.len() > MOST_SPACES {
                data.recent.retain(|folder| Path::new(folder).is_dir());
            }
            let before = data.recent.len();
            for key in folders.iter().map(|folder| key(folder)) {
                if data.recent.len() < MOST_SPACES && !data.recent.contains(&key) {
                    data.recent.push(key);
                }
            }
            data.recent.len() - before
        })
    }

    pub fn forget(&self, folder: &Path) {
        let key = key(folder);
        self.change(|data| data.recent.retain(|other| other != &key));
    }

    pub fn folder(&self, folder: &Path) -> FolderState {
        let data = lock(&self.data);
        data.folders.get(&key(folder)).cloned().unwrap_or_default()
    }

    pub fn update(&self, folder: &Path, change: impl FnOnce(&mut FolderState)) {
        self.change(|data| change(data.folders.entry(key(folder)).or_default()));
    }

    pub fn note_session(
        &self,
        folder: &Path,
        session: &str,
        change: impl FnOnce(&mut SessionNote),
    ) {
        self.update(folder, |state| {
            change(state.sessions.entry(session.to_owned()).or_default());
        });
    }

    pub fn conversation_over(&self, folder: &Path, session: &str, conversation: &str) {
        self.note_session(folder, session, |note| {
            if note.conversation(session) == conversation {
                note.over = Some(conversation.to_owned());
            }
        });
    }

    pub fn settings(&self) -> Settings {
        lock(&self.data).settings.clone()
    }

    pub fn set(&self, change: impl FnOnce(&mut Settings)) {
        self.change(|data| change(&mut data.settings));
    }

    pub fn models(&self) -> ModelList {
        lock(&self.data).models.clone()
    }

    pub fn received_models(&self, received: Option<Vec<ModelOption>>) {
        self.change(|data| {
            let Some(models) = received else {
                data.models.failed = true;
                return;
            };
            if data.settings.pick.is_none()
                && let Some(default) = models::default_of(&models)
            {
                let shown = models::find(&models, default.id()).unwrap_or(default);
                data.settings.pick = Some(Pick {
                    model: default.id().to_owned(),
                    name: Some(shown.name.clone()),
                    effort: None,
                });
            }
            data.models = ModelList {
                models,
                at_ms: Some(now_ms()),
                failed: false,
            };
        });
    }

    pub fn transcript_file(&self, folder: &Path) -> PathBuf {
        self.root.join("transcripts").join(file_name(&key(folder)))
    }

    fn saved_lines(&self, folder: &Path) -> String {
        let saved = fs::read(self.transcript_file(folder)).unwrap_or_default();
        String::from_utf8_lossy(&saved).into_owned()
    }

    pub fn append(&self, folder: &Path, said: &impl Serialize) -> std::io::Result<()> {
        fs::create_dir_all(self.root.join("transcripts"))?;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(self.transcript_file(folder))?;
        let mut last = [b'\n'];
        if file.seek(SeekFrom::End(-1)).is_ok() {
            file.read_exact(&mut last)?;
        }
        let cut_short = if last == [b'\n'] { "" } else { "\n" };
        let line = serde_json::to_string(said)?;
        file.write_all(format!("{cut_short}{line}\n").as_bytes())
    }

    pub fn note_turn(&self, folder: &Path, session: &str, ms: i64, mut found: Value) {
        found["session"] = session.into();
        found["ms"] = ms.into();
        if let Err(error) = self.append(folder, &found) {
            eprintln!("what followed a turn was not saved: {error}");
        }
    }

    pub fn turn_heads(&self, folder: &Path) -> Vec<TurnHead> {
        self.saved_lines(folder)
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    pub fn latest_heads(
        &self,
        folder: &Path,
        session: Option<&str>,
    ) -> std::io::Result<Vec<TurnHead>> {
        let mut file = fs::File::open(self.transcript_file(folder))?;
        let size = file.metadata()?.len();
        let mut tail = 16 * 1024;
        loop {
            let from = size.saturating_sub(tail);
            file.seek(SeekFrom::Start(from))?;
            let mut saved = Vec::new();
            file.read_to_end(&mut saved)?;
            let saved = String::from_utf8_lossy(&saved);
            let heads: Vec<TurnHead> = saved
                .lines()
                .skip(usize::from(from > 0))
                .filter(|line| session.is_none_or(|id| line.contains(id)))
                .filter_map(|line| serde_json::from_str(line).ok())
                .filter(|turn: &TurnHead| session.is_none_or(|id| turn.session == id))
                .collect();
            if from == 0 || !heads.is_empty() {
                return Ok(heads);
            }
            tail *= 8;
        }
    }

    pub fn last_turn_ms(&self, folder: &Path, session: &str) -> Option<i64> {
        let heads = self.latest_heads(folder, Some(session)).ok()?;
        heads.iter().map(|turn| turn.ms).max()
    }

    pub fn turns(&self, folder: &Path, session: &str) -> Vec<Turn> {
        let mut turns: Vec<Turn> = Vec::new();
        for line in self.saved_lines(folder).lines() {
            if !line.contains(session) {
                continue;
            }
            let Ok(said) = serde_json::from_str::<Turn>(line) else {
                continue;
            };
            if said.session != session {
                continue;
            }
            if line.contains("\"learner\":") {
                turns.push(said);
            } else if let Some(turn) = turns.iter_mut().rfind(|turn| turn.ms == said.ms) {
                turn.add(said);
            }
        }
        turns
    }

    pub fn page(
        &self,
        folder: &Path,
        session: &str,
        before: Option<i64>,
        limit: usize,
    ) -> LessonPage {
        let mut turns = self.turns(folder, session);
        let end = before
            .and_then(|ms| turns.iter().position(|turn| turn.ms >= ms))
            .unwrap_or(turns.len());
        let from = end.saturating_sub(limit);
        let last_noted = turns.iter().rfind(|turn| turn.noted);
        let noted_before = turns[..from].iter().rfind(|turn| turn.noted);
        LessonPage {
            from,
            before_ms: from.checked_sub(1).map(|at| turns[at].ms),
            open_task: noted_before.and_then(|turn| turn.task.clone()),
            last_noted: last_noted.map(|turn| NotedTask {
                task: turn.task.clone(),
                check: turn.check,
            }),
            turns: turns.drain(from..end).collect(),
        }
    }
}
