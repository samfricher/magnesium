use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notify::event::ModifyKind;
use notify::{Event, EventKind};

use pdf_extract::{Document, Object, Stream, content::Content, content::Operation, dictionary};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::{
    Applied, Job, Observed, Route, Shared, State, Watching, hook_applies, route, start, stop,
    wait_for, watching,
};
use crate::request::enter_request_cancellation;
use crate::retrieval::{
    FactsInterest, ManifestError, OperationCancellation, PreparationDisposition,
};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);
const PATIENCE: Duration = Duration::from_secs(120);

fn covers(workspace_root: &Path, patience: Duration) -> bool {
    watching(workspace_root, patience) == Watching::CaughtUp
}

struct Folder {
    root: PathBuf,
    outside: PathBuf,
}

impl Folder {
    fn new(name: &str) -> Self {
        let sequence = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("test clock after epoch")
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "magnesium-watch-{}-{name}-{nanos}-{sequence}",
            std::process::id()
        ));
        let control = base.join("study").join(crate::workspace::CONTROL_DIR);
        fs::create_dir_all(control.join("index")).expect("create study folder");
        fs::create_dir_all(base.join("outside")).expect("create outside folder");
        fs::write(
            control.join("config.toml"),
            format!("workspace_id = \"watch-{name}\"\n"),
        )
        .expect("write workspace identity");
        drop(
            crate::learner::LearnerStore::initialize(
                &control.join("state.sqlite"),
                &format!("watch-{name}"),
            )
            .expect("create learner store"),
        );
        let base = fs::canonicalize(base).expect("resolve test folder");
        drop(
            crate::retrieval::initialize_index(
                &crate::workspace::source_index_path(&base.join("study")),
                Duration::from_secs(2),
                &crate::retrieval::OperationCancellation::none(),
            )
            .expect("create source index"),
        );
        Self {
            root: base.join("study"),
            outside: base.join("outside"),
        }
    }

    fn index(&self) -> PathBuf {
        crate::workspace::source_index_path(&self.root)
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().expect("file parent")).expect("create parent");
        fs::write(path, contents).expect("write file");
    }

    fn watch(&self) {
        assert!(start(&self.root), "a watcher starts on an ordinary folder");
        self.scanned(1);
        self.write("settled.png", "every earlier event has been delivered\n");
        self.applied(0, "settled.png");
        self.scanned(1);
    }

    fn scanned(&self, scans: usize) {
        wait_for(&self.root, PATIENCE, |observed| {
            (observed.scans >= scans && observed.synced).then_some(())
        })
        .expect("the folder scan finishes");
        assert!(covers(&self.root, PATIENCE));
    }

    fn batches(&self) -> usize {
        wait_for(&self.root, PATIENCE, |observed| {
            Some(observed.applied.len())
        })
        .expect("watcher state")
    }

    fn applied(&self, after: usize, relative: &str) -> Applied {
        applied_in(&self.root, after, relative)
    }

    fn waiting_outside(&self, relative: &str, contents: &str) -> (PathBuf, PathBuf) {
        let outside = self
            .outside
            .join(Path::new(relative).file_name().expect("file name"));
        fs::write(&outside, contents).expect("write file outside the folder");
        (outside, self.root.join(relative))
    }

    fn search(&self, query: &str) -> Value {
        let request =
            serde_json::from_value(json!({ "query": query, "limit": 5 })).expect("search request");
        crate::adapter::handle_search(&self.root, &request).expect("search the folder")
    }

    fn found(&self, query: &str) -> Vec<String> {
        self.search(query)["hits"]
            .as_array()
            .expect("hits")
            .iter()
            .map(|hit| hit["path"].as_str().expect("hit path").to_owned())
            .collect()
    }

    fn scan_position(&self) -> (i64, i64, usize) {
        let position = Connection::open(self.index())
            .expect("open source index")
            .query_row(
                "SELECT generation, (SELECT count(*) FROM source_reconciliation_state)
                 FROM source_index_metadata",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read scan position");
        let scans =
            wait_for(&self.root, PATIENCE, |observed| Some(observed.scans)).unwrap_or_default();
        (position.0, position.1, scans)
    }

    fn rows(&self, like: &str) -> Vec<(String, String, i64, Option<String>)> {
        let connection = Connection::open(self.index()).expect("open source index");
        let mut statement = connection
            .prepare(
                "SELECT display_path, index_status, present, exclusion_reason
                 FROM source_manifest WHERE display_path LIKE ?1 ORDER BY display_path",
            )
            .expect("prepare manifest rows");
        statement
            .query_map([like], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("query manifest rows")
            .collect::<Result<Vec<_>, _>>()
            .expect("read manifest rows")
    }

    fn manifest_id(&self, relative: &str) -> i64 {
        Connection::open(self.index())
            .expect("open source index")
            .query_row(
                "SELECT manifest_id FROM source_manifest WHERE display_path = ?1 AND present = 1",
                [relative],
                |row| row.get(0),
            )
            .expect("read manifest id")
    }
}

fn applied_in(root: &Path, after: usize, relative: &str) -> Applied {
    wait_for(root, PATIENCE, |observed: &Observed| {
        observed.applied[after.min(observed.applied.len())..]
            .iter()
            .find(|batch| batch.paths.iter().any(|path| path == Path::new(relative)))
            .cloned()
    })
    .unwrap_or_else(|| panic!("the watcher applies the change to {relative}"))
}

impl Drop for Folder {
    fn drop(&mut self) {
        stop(&self.root);
        if let Some(base) = self.root.parent() {
            let _ = fs::remove_dir_all(base);
        }
    }
}

#[test]
fn events_inside_excluded_folders_never_reach_the_index() {
    for (path, structural, expected) in [
        ("notes/week1.md", false, Route::Apply),
        ("notes/week1.md", true, Route::Apply),
        ("notes", true, Route::Apply),
        (
            ".magnesium/index/source-search.sqlite-wal",
            false,
            Route::Ignore,
        ),
        (".magnesium/index", true, Route::Ignore),
        (".magnesium", true, Route::Ignore),
        (".magnesium/magnesiumignore", false, Route::Rescan),
        (".git/index.lock", true, Route::Ignore),
        (".git", true, Route::Ignore),
        ("node_modules/pkg/readme.md", true, Route::Ignore),
        ("course/.venv/lib/site.py", false, Route::Ignore),
        ("home/.ssh/config", true, Route::Ignore),
        ("course/.git", true, Route::Rescan),
        ("course/.git", false, Route::Ignore),
        ("course/.magnesium", true, Route::Rescan),
        (".magnesium-export", true, Route::Rescan),
        ("course/.magnesium-export", true, Route::Rescan),
        ("", true, Route::Rescan),
        ("", false, Route::Ignore),
        ("../outside.md", true, Route::Ignore),
    ] {
        assert_eq!(route(Path::new(path), structural), expected, "{path}");
    }
}

#[test]
fn a_change_waiting_to_be_read_or_being_read_is_not_covered() {
    let shared = Shared {
        state: Mutex::new(State {
            live: true,
            synced: true,
            ..State::default()
        }),
        wake: Condvar::new(),
        stopped: Arc::new(AtomicBool::new(false)),
    };
    assert!(shared.state().caught_up());

    let root = Path::new("/course");
    let edited = Event::new(EventKind::Modify(ModifyKind::Data(
        notify::event::DataChange::Content,
    )))
    .add_path(root.join("notes/week-1.md"));
    shared.record(root, Ok(edited));
    assert!(
        !shared.state().caught_up(),
        "an edit the watcher has heard of and not yet read"
    );

    let Job::Apply(batch, _) = shared.next() else {
        panic!("the quiet period closes on the edit");
    };
    assert_eq!(batch, [(PathBuf::from("notes/week-1.md"), false)]);
    assert!(
        !shared.state().caught_up(),
        "the edit is being read into the index"
    );
    shared.change(|state| state.applying = false);
    assert!(shared.state().caught_up());
}

#[test]
fn a_search_waits_for_a_change_the_watcher_is_holding_and_does_not_wait_out_the_quiet_period() {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            live: true,
            synced: true,
            ..State::default()
        }),
        wake: Condvar::new(),
        stopped: Arc::new(AtomicBool::new(false)),
    });
    let root = Path::new("/course");
    let edited = Event::new(EventKind::Modify(ModifyKind::Data(
        notify::event::DataChange::Content,
    )))
    .add_path(root.join("notes/week-1.md"));
    shared.record(root, Ok(edited));
    shared.change(|state| {
        let far = Instant::now() + PATIENCE;
        state.first = Some(far);
        state.last = Some(far);
    });
    assert_eq!(
        shared.settled(Duration::ZERO),
        Watching::Behind,
        "with no patience a waiting change is not covered"
    );

    let worker = {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            let asked = Instant::now();
            let Job::Apply(batch, _) = shared.next() else {
                panic!("the search hurries the edit along");
            };
            let waited = asked.elapsed();
            shared.change(|state| state.applying = false);
            (batch.len(), waited)
        })
    };
    assert_eq!(
        shared.settled(PATIENCE),
        Watching::CaughtUp,
        "the search goes on once the edit is read"
    );
    let (read, waited) = worker.join().unwrap();
    assert_eq!(read, 1);
    assert!(
        waited < PATIENCE / 2,
        "the edit was read when the search asked, not when its quiet period closed: {waited:?}"
    );
}

#[test]
fn a_folder_that_cannot_be_watched_is_left_to_the_scan() {
    let missing = std::env::temp_dir().join(format!(
        "magnesium-watch-{}-never-created",
        std::process::id()
    ));
    assert!(!start(&missing));
    assert!(!covers(&missing, Duration::ZERO));
}

#[test]
fn created_edited_renamed_and_deleted_files_reach_search_without_another_scan() {
    let folder = Folder::new("changes");
    folder.write("week1/notes.md", "# Week 1\n\nconsistency of estimators\n");
    folder.write("week1/extra.txt", "sufficiency\n");
    folder.watch();
    assert_eq!(folder.found("consistency"), ["week1/notes.md"]);
    let scanned = folder.scan_position();
    assert_eq!(scanned.1, 0);

    let before = folder.batches();
    folder.write("week1/lab.ipynb", "{\"cells\": [{\"cell_type\": \"markdown\", \"source\": [\"# Lab 2\\n\", \"bootstrap resampling\"]}]}\n");
    folder.applied(before, "week1/lab.ipynb");
    assert_eq!(folder.found("bootstrap"), ["week1/lab.ipynb"]);

    let before = folder.batches();
    folder.write("week1/notes.md", "# Week 1\n\nasymptotic normality\n");
    folder.applied(before, "week1/notes.md");
    assert_eq!(folder.found("asymptotic"), ["week1/notes.md"]);
    assert!(folder.found("consistency").is_empty());

    let identity = folder.manifest_id("week1/notes.md");
    let before = folder.batches();
    fs::rename(
        folder.root.join("week1/notes.md"),
        folder.root.join("week1/estimation.md"),
    )
    .expect("rename a source");
    folder.applied(before, "week1/estimation.md");
    assert_eq!(folder.found("asymptotic"), ["week1/estimation.md"]);
    assert_eq!(folder.manifest_id("week1/estimation.md"), identity);
    assert_eq!(
        folder.rows("week1/%"),
        [
            ("week1/estimation.md".into(), "indexed".into(), 1, None),
            ("week1/extra.txt".into(), "indexed".into(), 1, None),
            ("week1/lab.ipynb".into(), "indexed".into(), 1, None),
        ]
    );

    let before = folder.batches();
    fs::remove_file(folder.root.join("week1/extra.txt")).expect("delete a source");
    folder.applied(before, "week1/extra.txt");
    assert!(folder.found("sufficiency").is_empty());
    assert_eq!(
        folder.rows("week1/extra.txt"),
        [("week1/extra.txt".into(), "deleted".into(), 0, None)]
    );

    let before = folder.batches();
    folder.write(
        "week1/unread.md",
        "# Unread\n\nopened before it is searched\n",
    );
    let opened = crate::retrieval::prepare_explicit_source_within(
        &folder.root,
        Path::new("week1/unread.md"),
        crate::retrieval::FactsInterest::IdentityOnly,
        crate::retrieval::CoordinatorBudget {
            max_duration: Duration::from_secs(4),
            ..crate::retrieval::CoordinatorBudget::default()
        },
        &crate::retrieval::OperationCancellation::none(),
    )
    .expect("open one named source");
    assert!(matches!(
        opened.preparation,
        crate::retrieval::PreparationDisposition::Complete
    ));
    folder.applied(before, "week1/unread.md");
    assert_eq!(folder.found("unread"), ["week1/unread.md"]);

    assert_eq!(
        folder.scan_position(),
        scanned,
        "the watcher kept the index current without walking the folder again"
    );
    assert_eq!(folder.search("asymptotic")["coverage"], "complete");

    stop(&folder.root);
    assert!(!covers(&folder.root, Duration::ZERO));
    folder.write(
        "week1/later.md",
        "# Later\n\nwritten with nothing watching\n",
    );
    assert_eq!(folder.found("nothing watching"), ["week1/later.md"]);
    assert_eq!(
        folder.scan_position().0,
        scanned.0 + 1,
        "without a watcher a search walks the folder as it did before"
    );
}

fn once_at(
    checkpoint: &'static str,
    then: impl Fn() + Send + Sync + 'static,
) -> Arc<dyn Fn(&'static str) + Send + Sync> {
    let reached = AtomicBool::new(false);
    Arc::new(move |name| {
        if name == checkpoint && !reached.swap(true, Ordering::SeqCst) {
            then();
        }
    })
}

fn watcher_publishes_after_the_open_has_read(
    folder: &Folder,
    reading: Option<mpsc::Sender<()>>,
) -> mpsc::Sender<()> {
    let (read, read_by_open) = mpsc::channel();
    let read_by_open = Mutex::new(read_by_open);
    hook_applies(
        &folder.root,
        once_at("source_publication_before_lock", move || {
            if let Some(reading) = &reading {
                reading.send(()).expect("the test waits for the watcher");
            }
            read_by_open
                .lock()
                .expect("open's signal")
                .recv_timeout(PATIENCE)
                .expect("the open reads the same file before the watcher publishes it");
        }),
    );
    read
}

fn open_losing_to_the_watcher(
    folder: &Folder,
    before: usize,
    relative: &'static str,
    read: mpsc::Sender<()>,
    budget: Duration,
) {
    let root = folder.root.clone();
    let token = OperationCancellation::none().with_test_hook(once_at(
        "source_publication_before_lock",
        move || {
            read.send(()).expect("the watcher waits for the open");
            applied_in(&root, before, relative);
        },
    ));
    let scope = enter_request_cancellation(&token);
    let opened = crate::retrieval::prepare_explicit_source_within(
        &folder.root,
        Path::new(relative),
        FactsInterest::IdentityOnly,
        crate::retrieval::CoordinatorBudget {
            max_duration: budget,
            ..crate::retrieval::CoordinatorBudget::default()
        },
        &token,
    );
    drop(scope);
    let opened = match opened {
        Err(ManifestError::SourceSuperseded) => {
            panic!("the open failed because the watcher published {relative} first")
        }
        opened => opened.expect("open one named source"),
    };
    assert!(matches!(
        opened.preparation,
        PreparationDisposition::Complete
    ));
    let row = opened.row.expect("the named source has a row");
    let current = crate::retrieval::manifest_test_facts::read_manifest_row(
        &folder.index(),
        Path::new(relative),
    )
    .expect("read the current row")
    .expect("the named source is in the index");
    assert_eq!(
        (row.index_status.as_str(), row.present, row.source_revision),
        ("indexed", true, current.source_revision),
        "the open reports what the watcher published"
    );
}

#[test]
fn a_named_file_the_watcher_publishes_first_opens_with_what_the_watcher_published() {
    let folder = Folder::new("named-after");
    folder.write("week1/notes.md", "# Week 1\n\nconsistency of estimators\n");
    folder.watch();
    let scanned = folder.scan_position();
    let before = folder.batches();
    let read = watcher_publishes_after_the_open_has_read(&folder, None);
    let (outside, inside) = folder.waiting_outside(
        "week1/unread.md",
        "# Unread\n\nopened before it is searched\n",
    );
    let arrived = AtomicBool::new(false);
    let _arrives = super::super::coordinator::install_cursor_load_hook(
        &folder.index(),
        Arc::new(move |_, _, _| {
            if !arrived.swap(true, Ordering::SeqCst) {
                fs::rename(&outside, &inside).expect("the file arrives");
            }
        }),
    );

    open_losing_to_the_watcher(&folder, before, "week1/unread.md", read, PATIENCE);

    assert_eq!(folder.found("unread"), ["week1/unread.md"]);
    assert_eq!(folder.scan_position(), scanned);
}

#[test]
fn a_named_file_opened_while_the_watcher_is_still_reading_it_opens_without_a_folder_scan() {
    let folder = Folder::new("named-during");
    folder.write("week1/notes.md", "# Week 1\n\nconsistency of estimators\n");
    folder.watch();
    let scanned = folder.scan_position();
    let before = folder.batches();
    let (reading, watcher_reading) = mpsc::channel();
    let read = watcher_publishes_after_the_open_has_read(&folder, Some(reading));
    let (outside, inside) = folder.waiting_outside(
        "week1/unread.md",
        "# Unread\n\nopened before it is searched\n",
    );
    fs::rename(&outside, &inside).expect("the file arrives");
    watcher_reading
        .recv_timeout(PATIENCE)
        .expect("the watcher reads the new file");

    open_losing_to_the_watcher(
        &folder,
        before,
        "week1/unread.md",
        read,
        Duration::from_secs(4),
    );

    assert_eq!(folder.found("unread"), ["week1/unread.md"]);
    assert_eq!(
        folder.scan_position(),
        scanned,
        "an open the watcher was too busy to answer started no walk of the folder"
    );
    assert_eq!(folder.search("consistency")["coverage"], "complete");
}

fn search_while_the_watcher_reads(name: &str, notes: usize) {
    let folder = Folder::new(name);
    folder.write("week1/notes.md", "# Week 1\n\nconsistency of estimators\n");
    for note in 0..notes {
        folder.write(
            &format!("notes/note-{note:03}.md"),
            &format!("# Note {note}\n\nlecture {note} filler\n"),
        );
    }
    folder.watch();
    let scanned = folder.scan_position();
    let before = folder.batches();
    let (reading, watcher_reading) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    hook_applies(
        &folder.root,
        once_at("source_publication_before_lock", move || {
            let _ = reading.send(());
            let _ = released
                .lock()
                .expect("release signal")
                .recv_timeout(PATIENCE);
        }),
    );
    let (outside, inside) = folder.waiting_outside(
        "week1/unread.md",
        "# Unread\n\nwritten while the tutor searches\n",
    );
    fs::rename(&outside, &inside).expect("the file arrives");
    watcher_reading
        .recv_timeout(PATIENCE)
        .expect("the watcher reads the new file");

    let during = folder.search("consistency");
    let busy = watching(&folder.root, Duration::ZERO);
    let walked = folder.scan_position();
    release.send(()).expect("the watcher waits to be let go");
    folder.applied(before, "week1/unread.md");
    folder.scanned(scanned.2);

    assert_eq!(
        busy,
        Watching::Behind,
        "the search ran while the watcher was reading"
    );
    assert_eq!(
        during["hits"][0]["path"], "week1/notes.md",
        "the search answers while the watcher is busy"
    );
    assert_ne!(
        during["coverage"], "complete",
        "a search made while a file is still being read does not call the index complete"
    );
    assert_eq!(
        walked, scanned,
        "a search the watcher was too busy to answer started no walk of the folder"
    );
    let after = folder.search("consistency");
    assert_eq!(after["coverage"], "complete");
    assert_eq!(after["files"]["rechecking"], false);
    assert_eq!(folder.found("unread"), ["week1/unread.md"]);
    assert_eq!(folder.scan_position(), scanned);
}

#[test]
fn a_search_the_watcher_is_too_busy_to_answer_leaves_no_walk_of_the_folder_unfinished() {
    search_while_the_watcher_reads("search-during-large", 300);
}

#[test]
fn a_search_the_watcher_is_too_busy_to_answer_does_not_walk_a_small_folder() {
    search_while_the_watcher_reads("search-during-small", 0);
}

#[cfg(unix)]
#[test]
fn the_watcher_never_follows_a_link_or_indexes_an_excluded_path() {
    let folder = Folder::new("boundaries");
    fs::write(
        folder.outside.join("secret.md"),
        "# Outside\n\nzanzibar ledger\n",
    )
    .expect("write outside file");
    folder.write(".magnesium/magnesiumignore", "private/\n");
    folder.write("notes.md", "# Notes\n\nordinary words\n");
    folder.watch();
    let scanned = folder.scan_position();

    let before = folder.batches();
    std::os::unix::fs::symlink(
        folder.outside.join("secret.md"),
        folder.root.join("linked.md"),
    )
    .expect("link a file");
    std::os::unix::fs::symlink(&folder.outside, folder.root.join("linked")).expect("link a folder");
    fs::write(
        folder.root.join("linked/through.md"),
        "zanzibar through the link\n",
    )
    .expect("write through the link");
    fs::write(
        folder.outside.join("secret.md"),
        "# Outside\n\nzanzibar ledger, edited\n",
    )
    .expect("edit the link target");
    folder.write(
        ".magnesium/scratch/note.md",
        "zanzibar in the control folder\n",
    );
    folder.write("node_modules/pkg/readme.md", "zanzibar in a dependency\n");
    folder.write(".git/description.md", "zanzibar in the repository\n");
    folder.write("private/diary.md", "zanzibar in an ignored folder\n");
    folder.write(".ssh/config.md", "zanzibar beside the keys\n");
    folder.write("picture.png", "zanzibar in an unsupported file\n");
    folder.write("visible.md", "# Visible\n\nzanzibar in plain sight\n");
    folder.applied(before, "visible.md");

    assert_eq!(folder.found("zanzibar"), ["visible.md"]);
    assert_eq!(
        folder.rows("linked%"),
        [
            (
                "linked".into(),
                "excluded".into(),
                1,
                Some("symlink".into())
            ),
            (
                "linked.md".into(),
                "excluded".into(),
                1,
                Some("symlink".into())
            ),
        ]
    );
    for inside in [
        ".magnesium/%",
        "node_modules/%",
        ".git/%",
        "private/%",
        ".ssh/%",
        "%through.md",
    ] {
        assert_eq!(folder.rows(inside), [], "{inside}");
    }
    assert_eq!(
        folder.rows("picture.png"),
        [(
            "picture.png".into(),
            "excluded".into(),
            1,
            Some("unsupported".into())
        )]
    );
    let bodies: i64 = Connection::open(folder.index())
        .expect("open source index")
        .query_row(
            "SELECT count(*) FROM source_candidates
             WHERE body LIKE '%zanzibar%' AND body NOT LIKE '%plain sight%'",
            [],
            |row| row.get(0),
        )
        .expect("count indexed bodies");
    assert_eq!(bodies, 0);
    assert_eq!(folder.scan_position(), scanned);
}

#[test]
fn a_folder_moved_in_and_a_new_repository_boundary_are_settled_by_a_scan() {
    let folder = Folder::new("folders");
    folder.write("course/notes.md", "# Course\n\nmarkov chains\n");
    fs::create_dir_all(folder.outside.join("week9")).expect("create outside week");
    fs::write(
        folder.outside.join("week9/slides.md"),
        "# Week 9\n\nmartingale convergence\n",
    )
    .expect("write outside slides");
    folder.watch();
    assert_eq!(folder.found("markov"), ["course/notes.md"]);
    let scans = folder.scan_position().2;

    fs::rename(folder.outside.join("week9"), folder.root.join("week9")).expect("move a folder in");
    folder.scanned(scans + 1);
    assert_eq!(folder.found("martingale"), ["week9/slides.md"]);
    let scans = folder.scan_position().2;

    fs::create_dir(folder.root.join("course/.git")).expect("make the course a repository");
    folder.scanned(scans + 1);
    assert!(folder.found("markov").is_empty());
    assert_eq!(
        folder.rows("course/notes.md"),
        [("course/notes.md".into(), "deleted".into(), 0, None)]
    );
}

fn small_pdf(text: &str) -> Vec<u8> {
    let mut document = Document::with_version("1.5");
    let pages_id = document.new_object_id();
    let font_id = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = document.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let content = Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec![Object::Name(b"F1".to_vec()), 18.into()]),
            Operation::new("Tj", vec![Object::string_literal(text)]),
            Operation::new("ET", vec![]),
        ],
    };
    let content_id = document.add_object(Stream::new(
        dictionary! {},
        content.encode().expect("encode PDF fixture"),
    ));
    let page_id = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    });
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page_id)],
            "Count" => 1,
        }),
    );
    let catalog_id = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    document.trailer.set("Root", catalog_id);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).expect("serialize PDF fixture");
    bytes
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

#[test]
fn two_thousand_files_search_quickly_and_a_change_is_searchable_soon_after_the_quiet_period() {
    let folder = Folder::new("two-thousand");
    let topics = [
        "likelihood",
        "posterior",
        "gradient",
        "eigenvalue",
        "martingale",
        "entropy",
        "regression",
        "convolution",
    ];
    for number in 0..2_000 {
        let topic = topics[number % topics.len()];
        let week = number % 12 + 1;
        let prose = (0..12)
            .map(|line| {
                format!(
                    "Sentence {line} of file {number} discusses the {topic} of sample {line}.\n"
                )
            })
            .collect::<String>();
        match number % 100 {
            0..55 => folder.write(
                &format!("week-{week:02}/notes/note-{number:04}.md"),
                &format!("# Note {number}\n\n## The {topic}\n\n{prose}\n| n | value |\n|---|---|\n| 1 | {number} |\n\n$$\nx_{{{number}}} = {number}\n$$\n"),
            ),
            55..75 => folder.write(
                &format!("week-{week:02}/handouts/handout-{number:04}.txt"),
                &format!("Handout {number} on the {topic}\n\n{prose}"),
            ),
            75..89 => folder.write(
                &format!("week-{week:02}/notes/lecture-{number:04}.tex"),
                &format!("\\section{{Lecture {number}}}\n\\subsection{{The {topic}}}\n{prose}\\begin{{theorem}}\nFile {number} holds.\n\\end{{theorem}}\n\\begin{{align}}\na_{{{number}}} &= {number}\n\\end{{align}}\n"),
            ),
            89..99 => folder.write(
                &format!("week-{week:02}/labs/lab-{number:04}.ipynb"),
                &serde_json::to_string_pretty(&json!({
                    "cells": [
                        {"cell_type": "markdown", "metadata": {}, "source": [format!("# Lab {number}\n"), format!("The {topic} in practice.")]},
                        {"cell_type": "code", "execution_count": 1, "metadata": {}, "outputs": [{"name": "stdout", "output_type": "stream", "text": [format!("result {number}\n")]}], "source": [format!("print('result', {number})")]}
                    ],
                    "metadata": {}, "nbformat": 4, "nbformat_minor": 5
                }))
                .expect("notebook json"),
            ),
            _ => {
                let path = folder
                    .root
                    .join(format!("week-{week:02}/handouts/reading-{number:04}.pdf"));
                fs::create_dir_all(path.parent().expect("pdf parent")).expect("create pdf parent");
                fs::write(path, small_pdf(&format!("Reading {number} on the {topic}"))).expect("write pdf");
            }
        }
    }
    let indexing = Instant::now();
    folder.watch();
    let indexed = indexing.elapsed();
    let files = folder.search("likelihood")["files"].clone();
    let scanned = folder.scan_position();
    assert_eq!(scanned.1, 0);
    let sources: i64 = Connection::open(folder.index())
        .expect("open source index")
        .query_row(
            "SELECT count(*) FROM source_manifest WHERE present = 1 AND index_status = 'indexed'",
            [],
            |row| row.get(0),
        )
        .expect("count indexed sources");
    assert_eq!(sources, 2_000, "{files}");

    let mut latencies = Vec::new();
    for round in 0..120 {
        let query = match round % 3 {
            0 => topics[round % topics.len()].to_owned(),
            1 => format!(
                "file {} {}",
                round * 16,
                topics[(round * 16) % topics.len()]
            ),
            _ => format!("lecture {}", 75 + round * 100 / 3),
        };
        let started = Instant::now();
        let report = folder.search(&query);
        latencies.push(started.elapsed());
        assert_eq!(report["coverage"], "complete", "{query}");
        assert!(
            !report["hits"].as_array().expect("hits").is_empty(),
            "{query}"
        );
    }
    let slowest = latencies.iter().max().copied().expect("latencies");
    let typical = median(latencies);
    assert_eq!(
        folder.scan_position(),
        scanned,
        "searching never walked the folder"
    );

    let before = folder.batches();
    let written = Instant::now();
    folder.write(
        "week-03/notes/new-arrival.md",
        "# New arrival\n\nThe quokka lemma appears only here.\n",
    );
    let created = folder.applied(before, "week-03/notes/new-arrival.md");
    assert_eq!(folder.found("quokka"), ["week-03/notes/new-arrival.md"]);
    let created_after_close = Instant::now().saturating_duration_since(created.closed_at);
    let created_after_write = written.elapsed();

    let before = folder.batches();
    let written = Instant::now();
    folder.write(
        "week-01/notes/note-0000.md",
        "# Note 0\n\nThe numbat corollary replaces what was here.\n",
    );
    let edited = folder.applied(before, "week-01/notes/note-0000.md");
    assert_eq!(folder.found("numbat"), ["week-01/notes/note-0000.md"]);
    let edited_after_close = Instant::now().saturating_duration_since(edited.closed_at);
    let edited_after_write = written.elapsed();

    eprintln!(
        "two thousand files: first index {indexed:?}; search median {typical:?}, slowest {slowest:?}; \
         created file searchable {created_after_close:?} after the quiet period closed \
         ({created_after_write:?} after the write); edited file {edited_after_close:?} \
         ({edited_after_write:?} after the write)"
    );
    assert_eq!(
        folder.scan_position(),
        scanned,
        "neither change walked the folder"
    );
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 60 } else { 30 });
    assert!(
        typical < limit,
        "median search took {typical:?}, over {limit:?}"
    );
    assert!(
        created_after_close <= Duration::from_millis(500),
        "a new file took {created_after_close:?} after the quiet period closed"
    );
    assert!(
        edited_after_close <= Duration::from_millis(500),
        "an edited file took {edited_after_close:?} after the quiet period closed"
    );
}
