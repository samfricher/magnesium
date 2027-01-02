use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{env, fs};

use serde::Serialize;

use crate::account::Account;
use crate::agent::{AgentEvent, EventSink, NoticeKind, Payment, Permissions, lock};
use crate::claude::PROGRAM_ENV;
use crate::clock::now_ms;
use crate::lesson::{Lesson, NOT_RUNNING};
use crate::planner::Planning;
use crate::provider::{Agent, Provider};
use crate::store::Store;
use crate::study::{self, Home};
use crate::trouble::Notice;
use crate::{files, plan, runtime};

const AN_HOUR_MS: i64 = 60 * 60 * 1000;

pub(crate) struct Desk {
    pub store: Store,
    pub out: EventSink,
    pub quiet_ms: i64,
    claude: Option<PathBuf>,
    planning: Mutex<HashMap<PathBuf, Arc<Planning>>>,
    prepared: Mutex<HashSet<(PathBuf, Provider)>>,
}

pub struct Manager {
    pub(crate) desk: Arc<Desk>,
    current: Mutex<Option<Arc<Lesson>>>,
    logins: Mutex<HashMap<Provider, crate::account::Login>>,
    pub(crate) opening: Mutex<()>,
    pub(crate) asking_models: Mutex<()>,
}

#[derive(Serialize)]
pub struct Setup {
    pub runtime: runtime::Installed,
    pub accounts: BTreeMap<Provider, Account>,
    pub payment: Payment,
    pub permissions: Permissions,
}

impl Desk {
    pub(crate) fn provider(&self) -> Option<Provider> {
        self.store.settings().provider
    }

    pub(crate) fn provider_at(&self, folder: &Path, session: Option<&str>) -> Option<Provider> {
        match session {
            Some(id) => Some(
                self.store
                    .lesson(folder, id)
                    .provider
                    .unwrap_or(Provider::Claude),
            ),
            None => self.provider(),
        }
    }

    pub(crate) fn agent(&self, provider: Provider) -> Result<Agent, String> {
        if !self.store.settings().providers.contains(&provider) {
            return Err(
                "That account was removed. Choose a model or reconnect in Settings.".into(),
            );
        }
        self.find(provider)
    }

    fn find(&self, provider: Provider) -> Result<Agent, String> {
        let named = self
            .claude
            .clone()
            .or_else(|| env::var_os(PROGRAM_ENV).map(PathBuf::from));
        provider.find(named)
    }

    pub(crate) fn init(root: &Path, provider: Option<Provider>) -> Result<(), String> {
        if provider == Some(Provider::Claude) {
            runtime::init(root)
        } else {
            runtime::init_without_plugin(root)
        }
    }

    pub(crate) fn planning(&self, root: &Path) -> Arc<Planning> {
        Arc::clone(lock(&self.planning).entry(root.into()).or_default())
    }

    pub(crate) fn prepare(&self, root: &Path, provider: Provider) {
        let key = (root.to_owned(), provider);
        let mut prepared = lock(&self.prepared);
        if root.join(".magnesium").is_dir()
            && !prepared.contains(&key)
            && Self::init(root, Some(provider)).is_ok()
        {
            prepared.insert(key);
        }
    }

    pub(crate) fn map_written(&self, folder: &Path) {
        if plan::read(folder).is_ok_and(|plan| !plan.items.is_empty()) {
            (self.out)(AgentEvent::PlanChanged);
        }
    }

    pub(crate) fn not_offered(&self, model: String) -> Notice {
        let pick = self.store.settings().pick;
        let pick = pick.filter(|pick| pick.model == model);
        let name = pick.and_then(|pick| pick.name).unwrap_or(model);
        (
            NoticeKind::Other,
            format!(
                "{name} is not offered on your account now, so this lesson may not start. Start a new session and pick another model on its first line."
            ),
        )
    }

    pub(crate) fn payment(&self) -> Payment {
        self.store.settings().payment.unwrap_or_default()
    }
}

pub(crate) fn at(folder: &Path) -> Result<PathBuf, String> {
    let real = folder.canonicalize().ok().filter(|real| real.is_dir());
    real.ok_or_else(|| "That folder is not there any more.".to_owned())
}

impl Manager {
    pub fn new(store: Store, out: EventSink) -> Self {
        Self::with(store, out, None, AN_HOUR_MS)
    }

    pub fn with(store: Store, out: EventSink, claude: Option<PathBuf>, quiet_ms: i64) -> Self {
        let settings = store.settings();
        if settings.providers.is_empty()
            && (claude.is_some()
                || env::var_os(PROGRAM_ENV).is_some()
                || settings.payment.is_some()
                || settings.pick.is_some())
        {
            store.set(|s| {
                s.providers.insert(Provider::Claude);
                s.provider = Some(Provider::Claude);
            });
        }
        let desk = Desk {
            store,
            out,
            quiet_ms,
            claude,
            planning: Mutex::default(),
            prepared: Mutex::default(),
        };
        Self {
            desk: Arc::new(desk),
            current: Mutex::default(),
            logins: Mutex::default(),
            opening: Mutex::default(),
            asking_models: Mutex::default(),
        }
    }

    pub fn store(&self) -> &Store {
        &self.desk.store
    }

    pub fn shareable_at(&self, folder: &Path, path: &str) -> Result<PathBuf, String> {
        files::shareable(&study::enclosing_root(&at(folder)?), path)
    }

    pub fn visit_folder(&self, path: &Path) -> Result<Home, String> {
        let folder = at(path)?;
        self.store().opened(&folder);
        Ok(study::home(&folder))
    }

    pub fn touch_session(&self, folder: &Path, session: &str) {
        self.store().opened(folder);
        let opened_ms = Some(now_ms());
        self.store()
            .note(folder, session, |note| note.opened_ms = opened_ms);
    }

    pub fn forget_folder(&self, path: &Path) {
        let folder = path.canonicalize().unwrap_or_else(|_| path.into());
        let mut current = lock(&self.current);
        if let Some(lesson) = current.take_if(|lesson| lesson.folder == folder) {
            lesson.close();
        }
        self.store().forget(&folder);
    }

    pub fn new_folder(&self, path: &Path) -> Result<Home, String> {
        if path.exists() {
            return Err("A file or folder with that name is already there.".to_owned());
        }
        fs::create_dir_all(path).map_err(|e| format!("The folder could not be made: {e}."))?;
        self.visit_folder(path)
    }

    pub fn setup(&self) -> Setup {
        let settings = self.store().settings();
        let accounts = settings
            .providers
            .iter()
            .map(|&p| (p, self.account(p)))
            .collect();
        Setup {
            runtime: runtime::installed(),
            accounts,
            payment: self.desk.payment(),
            permissions: settings.permissions,
        }
    }

    pub fn account(&self, provider: Provider) -> Account {
        self.desk.find(provider).map_or_else(
            |why| Account {
                problem: Some(why),
                ..Account::default()
            },
            |agent| agent.account(self.desk.payment()),
        )
    }

    pub fn connect(&self, provider: Provider) -> Account {
        let account = self.account(provider);
        if account.signed_in {
            self.store().set(|s| {
                s.providers.insert(provider);
                s.provider.get_or_insert(provider);
            });
        }
        account
    }

    pub fn disconnect(&self, provider: Provider) -> bool {
        let _opening = lock(&self.opening);
        self.cancel_sign_in(provider);
        self.store().disconnect(provider);
        let lesson = lock(&self.current).take_if(|l| l.provider == provider);
        if let Some(lesson) = &lesson {
            lesson.close();
        }
        for planning in lock(&self.desk.planning).values() {
            planning.stop_for(provider);
        }
        lesson.is_some()
    }

    pub fn set_payment(&self, payment: Payment) -> Account {
        self.store().set(|all| all.payment = Some(payment));
        self.connect(Provider::Claude)
    }

    pub fn sign_in(&self, provider: Provider) -> Result<(), String> {
        self.cancel_sign_in(provider);
        let login = self.desk.find(provider)?.sign_in(self.desk.payment())?;
        lock(&self.logins).insert(provider, login);
        Ok(())
    }

    pub fn cancel_sign_in(&self, provider: Provider) {
        lock(&self.logins).remove(&provider);
    }

    pub fn set_permissions(&self, permissions: Permissions) -> Result<(), String> {
        self.store().set(|all| all.permissions = permissions);
        let lesson = lock(&self.current).clone();
        let lesson = lesson.filter(|lesson| lesson.runs() && lesson.provider == Provider::Claude);
        lesson.map_or(Ok(()), |lesson| lesson.set_permissions(permissions))
    }

    pub fn open_session(
        &self,
        folder: &Path,
        resume: bool,
        session: Option<&str>,
        title: Option<&str>,
    ) -> Result<(), String> {
        let folder = at(folder)?;
        let session = session.filter(|_| resume);
        let title: String = title.unwrap_or_default().trim().chars().take(200).collect();
        let title = Some(title).filter(|title| !title.is_empty());
        self.store().opened(&folder);
        if let Some(id) = session {
            self.store().note(&folder, id, |note| {
                note.opened_ms = Some(now_ms());
                note.title = note.title.take().or_else(|| title.clone());
            });
        }
        let _one_at_a_time = lock(&self.opening);
        let current = lock(&self.current).clone();
        let goes_on = current.as_ref().is_some_and(|lesson| {
            let same = session.is_none_or(|id| lesson.id() == Some(id));
            same && lesson.folder == folder && lesson.runs()
        });
        if resume && goes_on {
            return Ok(());
        }
        let lesson = Lesson::new(&self.desk, folder, session, title)?;
        let earlier = lock(&self.current).replace(Arc::clone(&lesson));
        if let Some(earlier) = earlier {
            earlier.close();
        }
        lesson.start()
    }

    pub(crate) fn lesson_at(
        &self,
        folder: &Path,
        session: Option<&str>,
        live: bool,
    ) -> Option<Arc<Lesson>> {
        let lesson = lock(&self.current).clone()?;
        let ours = session.map_or(live, |id| lesson.id() == Some(id));
        (ours && lesson.folder == folder).then_some(lesson)
    }

    pub(crate) fn lesson(&self) -> Result<Arc<Lesson>, String> {
        let lesson = lock(&self.current).clone();
        lesson.ok_or_else(|| NOT_RUNNING.to_owned())
    }

    pub fn shut_down(&self) {
        if let Some(lesson) = lock(&self.current).take() {
            lesson.close();
        }
    }

    pub fn quit(&self) {
        lock(&self.logins).clear();
        self.shut_down();
        for planning in lock(&self.desk.planning).values() {
            planning.stop();
        }
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        self.quit();
    }
}
