use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use super::SourceError;
use super::index::Index;
use super::policy::{Policy, is_excluded_directory, is_private_directory};
use super::readers::read_all_waiting;
use super::refresh::refresh_folder;
use crate::request::OperationCancellation;
use crate::workspace::{
    CONTROL_DIR, open_private_lock, reject_symlink_components, source_index_path,
};

const QUIET: Duration = Duration::from_millis(100);
const LONGEST_HOLD: Duration = Duration::from_secs(1);
const FIRST_RETRY: Duration = Duration::from_millis(250);
const LAST_RETRY: Duration = Duration::from_secs(30);
const REST_PER_WALK: u32 = 4;
const SHUTDOWN_WAIT: Duration = Duration::from_millis(500);
const SHUTDOWN_POLL: Duration = Duration::from_millis(5);
const SETTLE_PAUSE: Duration = Duration::from_millis(200);
const MOST_PASSES: usize = 25;

fn index_lock(root: &Path) -> Option<fs::File> {
    let control = root.join(CONTROL_DIR);
    let path = control.join("index").join("indexer.lock");
    reject_symlink_components(&path, &control).ok()?;
    let file = open_private_lock(&path).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

fn catch_up(
    root: &Path,
    first: bool,
    cancellation: &OperationCancellation,
) -> Result<bool, SourceError> {
    let policy = Policy::read(root)?;
    let path = source_index_path(&policy.root);
    Index::check_once(&path, cancellation)?;
    let index = Index::open(&path, cancellation)?;
    let walked = refresh_folder(&policy, &index, cancellation)?;
    let settled = read_all_waiting(&policy, &index, first, cancellation)?;
    Ok(walked && settled)
}

pub(crate) fn index_folder(root: &Path, limit: Duration) -> Result<&'static str, SourceError> {
    let Some(_lock) = index_lock(root) else {
        return Ok("already_running");
    };
    let cancellation = OperationCancellation::until(Instant::now() + limit);
    for pass in 0..MOST_PASSES {
        match catch_up(root, pass == 0, &cancellation) {
            Ok(true) => return Ok("settled"),
            Ok(false) => thread::sleep(SETTLE_PAUSE),
            Err(SourceError::Cancelled) => break,
            Err(error) => return Err(error),
        }
    }
    Ok("out_of_time")
}

struct State {
    due: Option<Instant>,
    news_since: Option<Instant>,
    rest_until: Instant,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    stopped: Arc<AtomicBool>,
    been_through: AtomicBool,
}

impl Shared {
    fn new() -> Self {
        Self {
            state: Mutex::new(State {
                due: None,
                news_since: None,
                rest_until: Instant::now(),
            }),
            wake: Condvar::new(),
            stopped: Arc::default(),
            been_through: AtomicBool::new(false),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work_after(&self, quiet: Duration) {
        let now = Instant::now();
        let mut state = self.state();
        let hold_ends = *state.news_since.get_or_insert(now) + LONGEST_HOLD;
        state.due = Some((now + quiet).min(hold_ends));
        drop(state);
        self.wake.notify_all();
    }

    fn wait_for_work(&self) -> bool {
        let mut state = self.state();
        loop {
            if self.stopped.load(Ordering::Relaxed) {
                return false;
            }
            let now = Instant::now();
            let due = state.due.map(|due| due.max(state.rest_until));
            if due.is_some_and(|due| due <= now) {
                state.due = None;
                state.news_since = None;
                return true;
            }
            let wait = due.map_or(LAST_RETRY, |due| due - now);
            state = self
                .wake
                .wait_timeout(state, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        drop(self.state());
        self.wake.notify_all();
    }

    fn work(&self, root: &Path) {
        let cancellation = OperationCancellation::with_flag(Arc::clone(&self.stopped));
        let mut retry = FIRST_RETRY;
        while self.wait_for_work() {
            let started = Instant::now();
            let first = !self.been_through.load(Ordering::Relaxed);
            let caught_up = index_lock(root).map(|_lock| catch_up(root, first, &cancellation));
            if matches!(caught_up, Some(Ok(_))) {
                self.been_through.store(true, Ordering::Relaxed);
            }
            let now = Instant::now();
            let mut state = self.state();
            state.rest_until = now + started.elapsed().min(QUIET) * REST_PER_WALK;
            if matches!(caught_up, Some(Ok(true))) {
                retry = FIRST_RETRY;
            } else {
                state.due.get_or_insert(now + retry);
                retry = (retry * 2).min(LAST_RETRY);
            }
        }
    }
}

struct Worker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
    watcher: Option<RecommendedWatcher>,
}

struct Server {
    stopped: bool,
    worker: Option<Worker>,
}

static SERVER: Mutex<Server> = Mutex::new(Server {
    stopped: false,
    worker: None,
});

fn with_worker(root: &Path, use_it: impl FnOnce(&mut Worker)) {
    let mut server = SERVER.lock().unwrap_or_else(PoisonError::into_inner);
    if server.stopped {
        return;
    }
    if server.worker.is_none() {
        let shared = Arc::new(Shared::new());
        let spawned = thread::Builder::new()
            .name("magnesium-index".to_owned())
            .spawn({
                let shared = Arc::clone(&shared);
                let root = root.to_path_buf();
                move || shared.work(&root)
            });
        let Ok(thread) = spawned else {
            return;
        };
        server.worker = Some(Worker {
            shared,
            thread,
            watcher: None,
        });
    }
    if let Some(worker) = &mut server.worker {
        use_it(worker);
    }
}

pub(super) fn is_on_its_first_way_through() -> bool {
    let server = SERVER.lock().unwrap_or_else(PoisonError::into_inner);
    let worker = server.worker.as_ref();
    worker.is_some_and(|worker| !worker.shared.been_through.load(Ordering::Relaxed))
}

pub(crate) fn start(root: &Path) {
    with_worker(root, |worker| {
        if worker.watcher.is_none() {
            worker.watcher = watch(root, &worker.shared).ok();
        }
        worker.shared.work_after(Duration::ZERO);
    });
}

pub(crate) fn schedule(root: &Path) {
    with_worker(root, |worker| {
        if worker.watcher.is_none() {
            worker.shared.work_after(Duration::ZERO);
        }
    });
}

fn watch(root: &Path, shared: &Arc<Shared>) -> notify::Result<RecommendedWatcher> {
    let handler = {
        let shared = Arc::clone(shared);
        let root = root.to_path_buf();
        move |event: notify::Result<Event>| {
            if event.is_ok_and(|event| !matters(&root, &event)) {
                return;
            }
            shared.work_after(QUIET);
        }
    };
    let config = Config::default()
        .with_follow_symlinks(false)
        .with_event_kinds(EventKindMask::CORE);
    let mut watcher = RecommendedWatcher::new(handler, config)?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    Ok(watcher)
}

fn matters(root: &Path, event: &Event) -> bool {
    event.need_rescan()
        || event
            .paths
            .iter()
            .any(|path| path.strip_prefix(root).is_ok_and(can_change_what_is_read))
}

fn can_change_what_is_read(relative: &Path) -> bool {
    let names = relative.iter().collect::<Vec<&OsStr>>();
    let control = OsStr::new(CONTROL_DIR);
    match names.as_slice() {
        [folder, file] if *folder == control => *file == "magnesiumignore",
        [name] => *name != control && *name != ".git",
        [folders @ .., _] => !folders
            .iter()
            .any(|name| is_excluded_directory(name) || is_private_directory(name)),
        [] => true,
    }
}

pub(crate) fn shutdown() {
    let stopping = {
        let mut server = SERVER.lock().unwrap_or_else(PoisonError::into_inner);
        server.stopped = true;
        server.worker.take()
    };
    let Some(worker) = stopping else {
        return;
    };
    worker.shared.stop();
    let deadline = Instant::now() + SHUTDOWN_WAIT;
    while !worker.thread.is_finished() && Instant::now() < deadline {
        thread::sleep(SHUTDOWN_POLL);
    }
}
