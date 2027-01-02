use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use super::Result;
use super::index::{Index, State, Unread};
use super::policy::Policy;
use crate::request::OperationCancellation;
use crate::sql::Sql;
use crate::workspace::{open_private_lock, reject_symlink_components, source_index_path};

const BACKGROUND_INDEX_OFF: &str = "MAGNESIUM_NO_BACKGROUND_INDEX";
const READERS: usize = 3;
const LONGEST_WAIT: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_millis(5);
const TURN_WAIT: Duration = Duration::from_millis(200);

pub(crate) fn background_indexing_on() -> bool {
    std::env::var_os(BACKGROUND_INDEX_OFF).is_none_or(|value| value != "1")
}

pub(crate) fn start_background_index(root: &Path) -> bool {
    let start = |program: PathBuf| {
        let mut command = Command::new(program);
        command
            .args(["_internal", "index"])
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command.spawn()
    };
    background_indexing_on() && std::env::current_exe().and_then(start).is_ok()
}

pub(crate) fn run_index() -> ExitCode {
    crate::record::by_hand(|workspace, _| {
        let settled = read_waiting(workspace.root(), true).map_err(|error| error.to_string())?;
        Ok(json!({"outcome": if settled { "settled" } else { "already_running" }}))
    })
}

pub(crate) fn wake(root: &Path) {
    static WORKER: Mutex<Option<SyncSender<()>>> = Mutex::new(None);
    let mut worker = WORKER.lock().unwrap_or_else(PoisonError::into_inner);
    let worker = worker.get_or_insert_with(|| {
        let (sender, woken) = sync_channel(1);
        let root = root.to_path_buf();
        thread::spawn(move || {
            let mut first = true;
            for () in woken {
                while matches!(read_waiting(&root, first), Ok(false)) {
                    thread::sleep(TURN_WAIT);
                }
                first = false;
            }
        });
        sender
    });
    let _ = worker.try_send(());
}

pub(crate) fn catch_up(root: &Path, path: Option<&str>) -> Result<()> {
    let ends = Instant::now() + LONGEST_WAIT;
    let policy = Policy::read(root)?;
    Index::with(&source_index_path(root), |index| {
        index.look(&policy)?;
        let waiting = || -> rusqlite::Result<bool> {
            index.value(
                "SELECT EXISTS(SELECT 1 FROM files WHERE state = ?1 AND path = coalesce(?2, path))",
                (State::Waiting, path),
            )
        };
        if waiting()? {
            wake(root);
        }
        while waiting()? && Instant::now() < ends && !OperationCancellation::none().is_cancelled() {
            let notes_first: Option<Unread> = index.row(
                "SELECT path, size, modified FROM files
                 WHERE state = ?1 AND path NOT LIKE '%.pdf'
                 ORDER BY path IS ?2 DESC, modified DESC LIMIT 1",
                (State::Waiting, path),
            )?;
            match notes_first {
                Some(note) => index.read_file(&policy, &note)?,
                None => thread::sleep(TICK),
            }
        }
        Ok(())
    })
}

fn read_waiting(root: &Path, retry_failed: bool) -> Result<bool> {
    let path = source_index_path(root);
    let lock = path.with_file_name("indexer.lock");
    reject_symlink_components(&lock, root)?;
    let lock = open_private_lock(&lock)?;
    if lock.try_lock().is_err() {
        return Ok(false);
    }
    let policy = Policy::read(root)?;
    Index::with(&path, |index| {
        index.look(&policy)?;
        if retry_failed {
            let again = "UPDATE files SET state = ?1 WHERE state LIKE '{\"failed\"%'";
            index.execute(again, [State::Waiting])?;
        }
        let waiting: Vec<Unread> = index.rows(
            "SELECT path, size, modified FROM files WHERE state = ?1 ORDER BY size DESC",
            [State::Waiting],
        )?;
        let queue = Mutex::new(waiting);
        let next = || queue.lock().unwrap_or_else(PoisonError::into_inner).pop();
        let reader = || {
            let index = Index::open(&path)?;
            while let Some(unread) = next() {
                index.read_file(&policy, &unread)?;
            }
            Ok(())
        };
        thread::scope(|scope| {
            let readers = [(); READERS].map(|()| scope.spawn(reader));
            let done = readers.map(|reader| reader.join().unwrap_or(Ok(())));
            done.into_iter().collect::<Result<()>>()
        })
    })?;
    Ok(true)
}
