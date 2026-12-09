use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{Config, Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use super::catch_up::{Skipped, full_scan};
use super::coordinator::apply_changed_paths;
use super::{
    EXPORT_BOUNDARY_MARKER, ManifestError, OperationCancellation, classify_sensitive_directory,
    is_excluded_directory,
};
use crate::request::enter_request_cancellation;

pub(crate) const QUIET: Duration = Duration::from_millis(100);
const LONGEST_HOLD: Duration = Duration::from_secs(1);
const MOST_QUEUED: usize = 2_048;
const FIRST_RETRY: Duration = Duration::from_millis(250);
const LAST_RETRY: Duration = Duration::from_secs(30);

type Batch = Vec<(PathBuf, bool)>;

#[derive(Debug, Eq, PartialEq)]
enum Route {
    Ignore,
    Rescan,
    Apply,
}

fn route(relative: &Path, structural: bool) -> Route {
    let mut names = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => names.push(name),
            _ => return Route::Ignore,
        }
    }
    let Some((last, parents)) = names.split_last() else {
        return if structural {
            Route::Rescan
        } else {
            Route::Ignore
        };
    };
    let control = OsStr::new(crate::workspace::CONTROL_DIR);
    if parents == [control] && *last == "magnesiumignore" {
        return Route::Rescan;
    }
    if parents
        .iter()
        .any(|name| is_excluded_directory(name) || classify_sensitive_directory(name).is_some())
    {
        return Route::Ignore;
    }
    let boundary = if *last == EXPORT_BOUNDARY_MARKER {
        true
    } else if *last == control || *last == ".git" {
        if parents.is_empty() {
            return Route::Ignore;
        }
        true
    } else {
        false
    };
    match (boundary, structural) {
        (true, true) => Route::Rescan,
        (true, false) => Route::Ignore,
        (false, _) => Route::Apply,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Watching {
    Absent,
    Behind,
    CaughtUp,
}

#[derive(Default)]
struct State {
    queued: HashMap<PathBuf, bool>,
    first: Option<Instant>,
    last: Option<Instant>,
    rescan: bool,
    retry_at: Option<Instant>,
    live: bool,
    synced: bool,
    applying: bool,
    hurried: bool,
    watched_from: Option<(i64, bool)>,
    #[cfg(test)]
    observed: Observed,
    #[cfg(test)]
    apply_hook: Option<Arc<dyn Fn(&'static str) + Send + Sync>>,
}

impl State {
    fn caught_up(&self) -> bool {
        self.live && self.synced && self.queued.is_empty() && !self.applying
    }
}

#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(crate) struct Observed {
    pub(crate) scans: usize,
    pub(crate) applied: Vec<Applied>,
    pub(crate) synced: bool,
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct Applied {
    pub(crate) closed_at: Instant,
    pub(crate) paths: Vec<PathBuf>,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    stopped: Arc<AtomicBool>,
}

enum Job {
    Stop,
    Scan,
    Apply(Batch, Instant),
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, root: &Path, event: notify::Result<Event>) {
        let mut changed = Vec::new();
        let mut rescan = match event {
            Err(_) => true,
            Ok(event) if matches!(event.kind, EventKind::Access(_)) => return,
            Ok(event) => {
                let structural = !matches!(
                    event.kind,
                    EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_))
                );
                let mut rescan = event.need_rescan();
                for path in &event.paths {
                    let Ok(relative) = path.strip_prefix(root) else {
                        continue;
                    };
                    match route(relative, structural) {
                        Route::Ignore => {}
                        Route::Rescan => rescan = true,
                        Route::Apply => changed.push((relative.to_path_buf(), structural)),
                    }
                }
                rescan
            }
        };
        if !rescan && changed.is_empty() {
            return;
        }
        let mut state = self.state();
        if !changed.is_empty() {
            let now = Instant::now();
            state.first.get_or_insert(now);
            state.last = Some(now);
            for (relative, structural) in changed {
                *state.queued.entry(relative).or_default() |= structural;
            }
            if state.queued.len() > MOST_QUEUED {
                state.queued.clear();
                state.first = None;
                state.last = None;
                rescan = true;
            }
        }
        if rescan {
            state.rescan = true;
            state.synced = false;
            state.watched_from = None;
        }
        drop(state);
        self.wake.notify_all();
    }

    fn next(&self) -> Job {
        let mut state = self.state();
        loop {
            if self.stopped.load(Ordering::Relaxed) {
                return Job::Stop;
            }
            let now = Instant::now();
            let mut wait = None;
            if let (Some(first), Some(last)) = (state.first, state.last) {
                let closes = if state.hurried {
                    now
                } else {
                    (last + QUIET).min(first + LONGEST_HOLD)
                };
                if now >= closes {
                    state.first = None;
                    state.last = None;
                    state.hurried = false;
                    state.applying = true;
                    return Job::Apply(state.queued.drain().collect(), closes);
                }
                wait = Some(closes);
            }
            if state.rescan {
                match state.retry_at {
                    Some(retry) if now < retry => {
                        wait = Some(wait.map_or(retry, |closes: Instant| closes.min(retry)));
                    }
                    _ => {
                        state.rescan = false;
                        state.retry_at = None;
                        return Job::Scan;
                    }
                }
            }
            state = match wait {
                Some(until) => {
                    self.wake
                        .wait_timeout(state, until.saturating_duration_since(now))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    fn settled(&self, patience: Duration) -> Watching {
        let deadline = Instant::now() + patience;
        let mut state = self.state();
        loop {
            if state.caught_up() {
                return Watching::CaughtUp;
            }
            if !(state.live && state.synced) {
                return Watching::Absent;
            }
            if !state.queued.is_empty() && !state.hurried {
                state.hurried = true;
                self.wake.notify_all();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Watching::Behind;
            }
            state = self
                .wake
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        change(&mut state);
        drop(state);
        self.wake.notify_all();
    }

    fn rescan_after(&self, wait: Option<Duration>) {
        self.change(|state| {
            state.rescan = true;
            state.synced = false;
            state.watched_from = None;
            state.retry_at = wait.map(|wait| Instant::now() + wait);
        });
    }

    fn scan_again_after(&self, wait: Duration) {
        self.change(|state| {
            state.rescan = true;
            state.synced = false;
            state.retry_at = Some(Instant::now() + wait);
        });
    }
}

struct Retired(Arc<Shared>);

impl Drop for Retired {
    fn drop(&mut self) {
        self.0.change(|state| {
            state.live = false;
            state.synced = false;
        });
    }
}

fn work(shared: Arc<Shared>, root: PathBuf) {
    let _retired = Retired(Arc::clone(&shared));
    let cancellation = OperationCancellation::with_flag(Arc::clone(&shared.stopped));
    let _scope = enter_request_cancellation(&cancellation);
    let index_path = crate::workspace::source_index_path(&root);
    let mut skipped = Skipped::new();
    let mut retry = FIRST_RETRY;
    loop {
        match shared.next() {
            Job::Stop => return,
            Job::Scan => {
                let watched_from = shared.state().watched_from;
                match full_scan(&root, &cancellation, &mut skipped, watched_from) {
                    Ok(true) => {
                        retry = FIRST_RETRY;
                        shared.change(|state| {
                            state.synced = !state.rescan;
                            state.watched_from = None;
                            #[cfg(test)]
                            {
                                state.observed.scans += 1;
                            }
                        });
                    }
                    Ok(false) | Err(_) => {
                        shared.scan_again_after(retry);
                        retry = (retry * 2).min(LAST_RETRY);
                    }
                }
            }
            Job::Apply(batch, closed_at) => {
                #[cfg(test)]
                let hooked = shared
                    .state()
                    .apply_hook
                    .clone()
                    .map(|hook| cancellation.clone().with_test_hook(hook));
                #[cfg(test)]
                let _hooked = hooked.as_ref().map(enter_request_cancellation);
                match apply_changed_paths(&root, &index_path, &batch, &cancellation) {
                    Ok(false) => {}
                    Ok(true) => shared.rescan_after(None),
                    Err(ManifestError::SourceSuperseded) => shared.change(|state| {
                        let now = Instant::now();
                        state.first.get_or_insert(now);
                        state.last = Some(now);
                        for (relative, structural) in &batch {
                            *state.queued.entry(relative.clone()).or_default() |= *structural;
                        }
                    }),
                    Err(_) => shared.rescan_after(Some(retry)),
                }
                #[cfg(not(test))]
                let _ = closed_at;
                shared.change(|state| {
                    state.applying = false;
                    #[cfg(test)]
                    state.observed.applied.push(Applied {
                        closed_at,
                        paths: batch.iter().map(|(relative, _)| relative.clone()).collect(),
                    });
                });
            }
        }
    }
}

struct Running {
    shared: Arc<Shared>,
    watcher: RecommendedWatcher,
    worker: JoinHandle<()>,
}

fn running() -> MutexGuard<'static, HashMap<PathBuf, Running>> {
    static RUNNING: OnceLock<Mutex<HashMap<PathBuf, Running>>> = OnceLock::new();
    RUNNING
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn start(workspace_root: &Path) -> bool {
    let Ok(root) = fs::canonicalize(workspace_root) else {
        return false;
    };
    if running()
        .get(&root)
        .is_some_and(|existing| existing.shared.state().live)
    {
        return true;
    }
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            rescan: true,
            live: true,
            ..State::default()
        }),
        wake: Condvar::new(),
        stopped: Arc::default(),
    });
    let handler = {
        let shared = Arc::clone(&shared);
        let root = root.clone();
        move |event: notify::Result<Event>| shared.record(&root, event)
    };
    let config = Config::default()
        .with_follow_symlinks(false)
        .with_event_kinds(EventKindMask::CORE);
    let Ok(mut watcher) = RecommendedWatcher::new(handler, config) else {
        return false;
    };
    if watcher.watch(&root, RecursiveMode::Recursive).is_err() {
        return false;
    }
    shared.state().watched_from =
        super::manifest::status::scan_position(&crate::workspace::source_index_path(&root)).ok();
    let spawned = thread::Builder::new()
        .name("magnesium-watch".to_owned())
        .spawn({
            let shared = Arc::clone(&shared);
            let root = root.clone();
            move || work(shared, root)
        });
    let Ok(worker) = spawned else {
        return false;
    };
    let replaced = running().insert(
        root,
        Running {
            shared,
            watcher,
            worker,
        },
    );
    if let Some(replaced) = replaced {
        drop(retire(replaced));
    }
    true
}

pub(crate) fn watching(workspace_root: &Path, patience: Duration) -> Watching {
    let shared = {
        let running = running();
        if running.is_empty() {
            return Watching::Absent;
        }
        let Ok(root) = fs::canonicalize(workspace_root) else {
            return Watching::Absent;
        };
        match running.get(&root) {
            Some(watching) => Arc::clone(&watching.shared),
            None => return Watching::Absent,
        }
    };
    shared.settled(patience)
}

fn retire(watching: Running) -> JoinHandle<()> {
    watching.shared.stopped.store(true, Ordering::Relaxed);
    watching.shared.change(|_| {});
    drop(watching.watcher);
    watching.worker
}

pub(crate) fn stop_all() -> Vec<JoinHandle<()>> {
    let stopping = std::mem::take(&mut *running());
    stopping.into_values().map(retire).collect()
}

#[cfg(test)]
pub(crate) fn stop(workspace_root: &Path) {
    let root = fs::canonicalize(workspace_root).expect("resolve watched folder");
    let stopping = running().remove(&root);
    if let Some(watching) = stopping {
        retire(watching).join().expect("join folder watcher");
    }
}

#[cfg(test)]
pub(crate) fn hook_applies(workspace_root: &Path, hook: Arc<dyn Fn(&'static str) + Send + Sync>) {
    let root = fs::canonicalize(workspace_root).expect("resolve watched folder");
    let shared = Arc::clone(&running().get(&root).expect("a running watcher").shared);
    shared.change(|state| state.apply_hook = Some(hook));
}

#[cfg(test)]
pub(crate) fn wait_for<T>(
    workspace_root: &Path,
    limit: Duration,
    found: impl Fn(&Observed) -> Option<T>,
) -> Option<T> {
    let root = fs::canonicalize(workspace_root).expect("resolve watched folder");
    let shared = Arc::clone(&running().get(&root)?.shared);
    let deadline = Instant::now() + limit;
    let mut state = shared.state();
    loop {
        state.observed.synced = state.caught_up();
        if let Some(value) = found(&state.observed) {
            return Some(value);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        state = shared
            .wake
            .wait_timeout(state, remaining)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

#[cfg(test)]
mod tests;
