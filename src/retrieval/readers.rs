use std::sync::{Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

use super::SourceError;
use super::error::GIVEN_UP;
use super::facts::page_code_folder;
use super::index::Index;
use super::pdf::{FIRST_TRY, LAST_TRY};
use super::policy::Policy;
use super::read::{Reading, WAITING_SQL, Waiting, read, store_read};
use crate::request::OperationCancellation;
use crate::sql::Sql;

const MOST_READERS: usize = 3;
const MOST_BYTES_OPEN: i64 = 14 * 1024 * 1024;

struct Queue {
    files: Vec<Waiting>,
    bytes_open: i64,
}

struct Readers {
    queue: Mutex<Queue>,
    closed: Condvar,
}

struct Open<'a> {
    readers: &'a Readers,
    bytes: i64,
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.readers.queue().bytes_open -= self.bytes;
        self.readers.closed.notify_all();
    }
}

impl Readers {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> Option<(Waiting, Open<'_>)> {
        let mut queue = self.queue();
        while !queue.files.is_empty() {
            let open = queue.bytes_open;
            let fits = |file: &Waiting| open == 0 || open + file.size <= MOST_BYTES_OPEN;
            if let Some(place) = queue.files.iter().position(fits) {
                let file = queue.files.remove(place);
                let bytes = file.size;
                queue.bytes_open += bytes;
                let readers = self;
                return Some((file, Open { readers, bytes }));
            }
            queue = self
                .closed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
        None
    }
}

pub(super) fn read_all_waiting(
    policy: &Policy,
    index: &Index,
    first_pass: bool,
    cancellation: &OperationCancellation,
) -> Result<bool, SourceError> {
    let mut files: Vec<Waiting> = index.rows(
        &format!(
            "{WAITING_SQL} WHERE index_status = 'pending'
                 OR (?1 AND index_status = 'failed' AND last_error LIKE ?2)
             ORDER BY file_size DESC"
        ),
        (first_pass, format!("{GIVEN_UP}%")),
    )?;
    files.sort_by_key(|file| {
        let is_page_code = page_code_folder(&file.relative.to_string_lossy()).is_some();
        (file.given_up, is_page_code)
    });
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let count = (cores / 2).clamp(1, MOST_READERS).min(files.len());
    let seconds = if first_pass { FIRST_TRY } else { LAST_TRY };
    let readers = Readers {
        queue: Mutex::new(Queue {
            files,
            bytes_open: 0,
        }),
        closed: Condvar::new(),
    };
    let (sender, receiver) = mpsc::sync_channel(0);
    thread::scope(|scope| {
        let receiver = receiver;
        for _ in 0..count {
            let (sender, readers) = (sender.clone(), &readers);
            scope.spawn(move || {
                while let Some((file, _open)) = readers.next() {
                    if sender
                        .send(read(policy, file, seconds, cancellation))
                        .is_err()
                    {
                        readers.queue().files.clear();
                    }
                }
            });
        }
        drop(sender);
        let mut settled = true;
        for read in receiver {
            let Some(read) = read? else {
                settled = false;
                continue;
            };
            if first_pass && read.was_cut_short() {
                settled &= read.waiting.given_up;
                continue;
            }
            let transaction = index.write()?;
            settled &= !matches!(store_read(policy, &transaction, read)?, Reading::Changing);
            transaction.commit()?;
        }
        Ok(settled)
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::read::read_file;
    use super::super::refresh::refresh_folder;
    use super::*;
    use crate::workspace::source_index_path;

    #[test]
    fn a_reading_is_not_kept_when_its_file_was_read_again_in_the_meantime() {
        let root = std::env::temp_dir().join(crate::ids::new_id("readers-test").unwrap());
        fs::create_dir_all(root.join(".magnesium/index")).unwrap();
        let none = OperationCancellation::none();
        let policy = Policy::read(&root).unwrap();
        let index = Index::open(&source_index_path(&policy.root), &none).unwrap();
        let note = root.join("note.md");
        let write = |text: &str| {
            fs::write(&note, text).unwrap();
            refresh_folder(&policy, &index, &none).unwrap();
        };
        let claim = || {
            let sql = format!("{WAITING_SQL} WHERE index_status = 'pending'");
            let waiting: Option<Waiting> = index.row(&sql, []).unwrap();
            waiting.unwrap()
        };
        write("an otter\n");
        assert!(read_all_waiting(&policy, &index, true, &none).unwrap());
        write("a beaver was here\n");
        let claimed = claim();
        read_file(&policy, &index, "note.md".as_ref(), &none).unwrap();
        write("an otter\n");
        let read = read(&policy, claimed, FIRST_TRY, &none).unwrap().unwrap();
        let transaction = index.write().unwrap();
        let kept = store_read(&policy, &transaction, read).unwrap();
        transaction.commit().unwrap();
        assert!(matches!(kept, Reading::Changing));
        assert!(read_all_waiting(&policy, &index, false, &none).unwrap());
        let body: String = index
            .value("SELECT body FROM source_candidates", [])
            .unwrap();
        assert!(body.contains("otter"), "{body}");
        fs::remove_dir_all(root).unwrap();
    }
}
