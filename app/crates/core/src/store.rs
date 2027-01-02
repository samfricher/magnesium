use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{Payment, Permissions, Signals, lock};
use crate::clock::now_ms;
use crate::models::{self, ModelOption, Pick, Running};
use crate::paths;
use crate::provider::Provider;
use crate::study::named;

const MOST_SPACES: usize = 24;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderState {
    pub opened_ms: Option<i64>,
    pub sessions: BTreeMap<String, SessionNote>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionNote {
    pub provider: Option<Provider>,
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
        self.conversations.last().map_or(lesson, |later| &later.id)
    }

    pub fn began(&mut self, lesson: &str, conversation: String) {
        if self.conversation(lesson) != conversation {
            let began_ms = now_ms();
            let id = conversation;
            self.conversations.push(LaterConversation { id, began_ms });
        }
    }

    pub(crate) fn running(self) -> Running {
        let Self { model, effort, .. } = self;
        Running { model, effort }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    recent: Vec<String>,
    folders: BTreeMap<String, FolderState>,
    catalogs: BTreeMap<Provider, ModelList>,
    #[serde(flatten)]
    settings: Settings,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub provider: Option<Provider>,
    pub providers: BTreeSet<Provider>,
    pub payment: Option<Payment>,
    pub permissions: Permissions,
    pub pick: Option<Pick>,
    pub window: Option<Value>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelList {
    pub models: Vec<ModelOption>,
    pub at_ms: Option<i64>,
    pub failed: bool,
}

#[derive(Serialize)]
pub struct NotedTask {
    pub task: Option<String>,
    pub check: bool,
}

#[derive(Serialize)]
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
    #[serde(rename = "learner")]
    _learner: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Turn {
    pub session: String,
    pub ms: i64,
    pub learner: String,
    pub tutor: String,
    pub interrupted: bool,
    pub signals: Option<Signals>,
    #[serde(flatten)]
    pub after: AfterTurn,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AfterTurn {
    pub task: Option<String>,
    pub posed: bool,
    pub noted: bool,
    pub check: bool,
    pub mark_ids: Option<Vec<String>>,
    pub closing: Option<Vec<String>>,
}

impl AfterTurn {
    fn add(&mut self, later: AfterTurn) {
        let was = std::mem::take(self);
        let task = if later.noted { &later } else { &was };
        *self = AfterTurn {
            task: task.task.clone(),
            posed: task.posed,
            noted: task.noted,
            check: task.check,
            mark_ids: later.mark_ids.or(was.mark_ids),
            closing: later.closing.or(was.closing),
        };
    }
}

pub struct Store {
    root: PathBuf,
    data: Mutex<Data>,
}

pub fn default_root() -> PathBuf {
    let usual = || paths::home().join("Library/Application Support/dev.magnesium.window");
    env::var_os("MAGNESIUM_APP_HOME").map_or_else(usual, PathBuf::from)
}

fn key(folder: &Path) -> String {
    let real = folder.canonicalize();
    let real = real.unwrap_or_else(|_| folder.to_path_buf());
    real.to_string_lossy().into_owned()
}

fn file_name(folder_key: &str) -> String {
    let hash = folder_key
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    let mut name = named(Path::new(folder_key));
    name.retain(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    name.truncate(32);
    format!("{name}-{hash:016x}.jsonl")
}

impl Store {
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
        let data = Mutex::new(data);
        Self { root, data }
    }

    fn change<T>(&self, change: impl FnOnce(&mut Data) -> T) -> T {
        let mut data = lock(&self.data);
        let changed = change(&mut data);
        if let Err(error) = self.save(&data) {
            eprintln!("the window's state was not saved: {error}");
        }
        changed
    }

    fn save(&self, data: &Data) -> io::Result<()> {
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
            data.recent.retain(|folder| Path::new(folder).is_dir());
            let mut new: Vec<String> = folders.iter().map(|folder| key(folder)).collect();
            new.retain(|key| !data.recent.contains(key));
            new.truncate(MOST_SPACES.saturating_sub(data.recent.len()));
            let added = new.len();
            data.recent.extend(new);
            added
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

    pub fn lesson(&self, folder: &Path, session: &str) -> SessionNote {
        let mut sessions = self.folder(folder).sessions;
        sessions.remove(session).unwrap_or_default()
    }

    pub fn note(&self, folder: &Path, session: &str, change: impl FnOnce(&mut SessionNote)) {
        self.change(|data| {
            let folder = data.folders.entry(key(folder)).or_default();
            change(folder.sessions.entry(session.to_owned()).or_default());
        });
    }

    pub fn settings(&self) -> Settings {
        lock(&self.data).settings.clone()
    }

    pub fn set(&self, change: impl FnOnce(&mut Settings)) {
        self.change(|data| change(&mut data.settings));
    }

    pub(crate) fn disconnect(&self, provider: Provider) {
        self.change(|data| {
            data.catalogs.remove(&provider);
            let s = &mut data.settings;
            s.providers.remove(&provider);
            if provider == Provider::Claude {
                s.payment = None;
            }
            if s.provider == Some(provider) {
                s.provider = s.providers.first().copied();
                s.pick = s
                    .provider
                    .and_then(|p| models::usual(&data.catalogs.get(&p)?.models));
            }
        });
    }

    pub fn models(&self, provider: Provider) -> ModelList {
        lock(&self.data)
            .catalogs
            .get(&provider)
            .cloned()
            .unwrap_or_default()
    }

    pub fn received_models(&self, provider: Provider, received: Option<Vec<ModelOption>>) {
        self.change(|data| {
            if !data.settings.providers.contains(&provider) {
                return;
            }
            let list = data.catalogs.entry(provider).or_default();
            list.failed = received.is_none();
            if let Some(models) = received {
                if data.settings.pick.is_none() && data.settings.provider == Some(provider) {
                    data.settings.pick = models::usual(&models);
                }
                list.models = models;
                list.at_ms = Some(now_ms());
            }
        });
    }

    pub fn transcript_file(&self, folder: &Path) -> PathBuf {
        self.root.join("transcripts").join(file_name(&key(folder)))
    }

    fn saved_lines(&self, folder: &Path) -> String {
        let saved = fs::read(self.transcript_file(folder)).unwrap_or_default();
        String::from_utf8_lossy(&saved).into_owned()
    }

    pub fn append(&self, folder: &Path, said: &impl Serialize) -> io::Result<()> {
        fs::create_dir_all(self.root.join("transcripts"))?;
        let mut file = File::options()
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

    pub fn turn_heads(&self, folder: &Path) -> Vec<TurnHead> {
        let saved = self.saved_lines(folder);
        let heads = saved.lines().map(serde_json::from_str);
        heads.filter_map(Result::ok).collect()
    }

    pub fn latest_heads(&self, folder: &Path, session: Option<&str>) -> io::Result<Vec<TurnHead>> {
        let mut file = File::open(self.transcript_file(folder))?;
        let size = file.metadata()?.len();
        let mut tail = 16 * 1024;
        loop {
            let from = size.saturating_sub(tail);
            file.seek(SeekFrom::Start(from))?;
            let mut saved = Vec::new();
            file.read_to_end(&mut saved)?;
            let heads: Vec<TurnHead> = String::from_utf8_lossy(&saved)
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
        let saved = self.saved_lines(folder);
        for line in saved.lines().filter(|line| line.contains(session)) {
            match serde_json::from_str::<Turn>(line) {
                Ok(said) if said.session != session => {}
                Ok(said) if line.contains("\"learner\":") => turns.push(said),
                Ok(said) => {
                    if let Some(turn) = turns.iter_mut().rfind(|turn| turn.ms == said.ms) {
                        turn.after.add(said.after);
                    }
                }
                Err(_) => {}
            }
        }
        turns
    }

    pub fn page(
        &self,
        folder: &Path,
        session: &str,
        before: Option<i64>,
        most: usize,
    ) -> LessonPage {
        let mut turns = self.turns(folder, session);
        let end = before.and_then(|ms| turns.iter().position(|turn| turn.ms >= ms));
        let end = end.unwrap_or(turns.len());
        let from = end.saturating_sub(most);
        let noted = |turns: &[Turn]| {
            let after = &turns.iter().rfind(|turn| turn.after.noted)?.after;
            let (task, check) = (after.task.clone(), after.check);
            Some(NotedTask { task, check })
        };
        LessonPage {
            from,
            before_ms: from.checked_sub(1).map(|at| turns[at].ms),
            open_task: noted(&turns[..from]).and_then(|noted| noted.task),
            last_noted: noted(&turns),
            turns: turns.drain(from..end).collect(),
        }
    }
}
