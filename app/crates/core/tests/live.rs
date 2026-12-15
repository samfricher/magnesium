use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mg_core::agent::{AgentEvent, Answer, Decision, Signals, Sureness};
use mg_core::claude::ClaudeCode;
use mg_core::{Manager, Store, runtime};

struct Live {
    manager: Manager,
    events: Receiver<AgentEvent>,
}

#[derive(Default, Debug)]
struct TurnReport {
    text: String,
    deltas: usize,
    permissions: Vec<String>,
    questions: usize,
    notices: Vec<String>,
    problems: Option<Vec<String>>,
    ok: bool,
    interrupted: bool,
    error: Option<String>,
    first_piece_ms: Option<u128>,
    first_block_ms: Option<u128>,
    doing: Vec<String>,
}

impl Live {
    fn new(folder: &Path, home: &Path) -> Self {
        let (sender, events) = channel();
        let sender = Mutex::new(sender);
        let manager = Manager::new(
            Arc::new(Store::at(home.to_path_buf())),
            Arc::new(ClaudeCode::new()),
            Arc::new(move |event| {
                let _ = sender.lock().unwrap().send(event);
            }),
        );
        manager.open_folder(folder).expect("the folder opens");
        Self { manager, events }
    }

    fn turn(&self, limit: Duration, interrupt_after: Option<usize>) -> TurnReport {
        let started = Instant::now();
        let deadline = started + limit;
        let mut report = TurnReport::default();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self.events.recv_timeout(left).unwrap_or_else(|_| {
                panic!("the turn did not end within {limit:?}; so far: {report:#?}")
            });
            match event {
                AgentEvent::Ready { problems, .. } => report.problems = Some(problems),
                AgentEvent::TextDelta { .. } => {
                    report.deltas += 1;
                    report
                        .first_piece_ms
                        .get_or_insert(started.elapsed().as_millis());
                    if interrupt_after == Some(report.deltas) {
                        self.manager.interrupt().expect("the interrupt is sent");
                    }
                }
                AgentEvent::Working { doing: Some(doing) }
                    if report.doing.last() != Some(&doing) =>
                {
                    report.doing.push(doing);
                }
                AgentEvent::TextDone { text } => {
                    report
                        .first_block_ms
                        .get_or_insert(started.elapsed().as_millis());
                    if !report.text.is_empty() {
                        report.text.push_str("\n\n");
                    }
                    report.text.push_str(&text);
                }
                AgentEvent::Permission {
                    id, title, detail, ..
                } => {
                    report.permissions.push(format!("{title}: {detail}"));
                    self.manager
                        .decide(&id, Decision::AllowOnce)
                        .expect("the answer is sent");
                }
                AgentEvent::Question { id, questions } => {
                    report.questions += questions.len();
                    let answers: Vec<Answer> = questions
                        .iter()
                        .map(|q| Answer {
                            question: q.question.clone(),
                            chosen: q
                                .options
                                .first()
                                .map(|o| vec![o.label.clone()])
                                .unwrap_or_default(),
                        })
                        .collect();
                    self.manager
                        .answer(&id, &answers)
                        .expect("the answer is sent");
                }
                AgentEvent::Notice { text, .. } => report.notices.push(text),
                AgentEvent::TurnEnded {
                    ok,
                    interrupted,
                    error,
                } => {
                    report.ok = ok;
                    report.interrupted = interrupted;
                    report.error = error;
                    return report;
                }
                AgentEvent::Exited { expected, detail } => {
                    panic!(
                        "the agent ended (expected: {expected}): {detail:?}; so far: {report:#?}"
                    )
                }
                _ => {}
            }
        }
    }
}

impl Live {
    fn stop_during_reply(&self, limit: Duration, after: usize, line: &str) -> TurnReport {
        let deadline = Instant::now() + limit;
        let mut report = TurnReport::default();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(AgentEvent::TextDelta { .. }) => {
                    report.deltas += 1;
                    if report.deltas == after {
                        self.manager
                            .stop(Some(line))
                            .expect("Stop closes the lesson");
                        return report;
                    }
                }
                Ok(AgentEvent::TurnEnded { ok, .. }) => {
                    panic!(
                        "the reply ended (ok: {ok}) before Stop was pressed; so far: {report:#?}"
                    )
                }
                Ok(_) => {}
                Err(_) => panic!("no reply within {limit:?}; so far: {report:#?}"),
            }
        }
    }
}

fn show(title: &str, report: &TurnReport) {
    println!("\n== {title} ==");
    println!(
        "ended well: {}   interrupted: {}   pieces of text: {}",
        report.ok, report.interrupted, report.deltas
    );
    if let Some(error) = &report.error {
        println!("error: {error}");
    }
    if let (Some(piece), Some(block)) = (report.first_piece_ms, report.first_block_ms) {
        println!("first words after {piece} ms, first finished block after {block} ms");
    }
    if !report.doing.is_empty() {
        println!("working lines: {:?}", report.doing);
    }
    for line in &report.permissions {
        println!("asked permission: {line}");
    }
    if report.questions > 0 {
        println!("asked {} question(s)", report.questions);
    }
    for line in &report.notices {
        println!("notice: {line}");
    }
    let shown: String = report.text.chars().take(700).collect();
    println!("tutor said:\n{shown}");
}

#[test]
#[ignore = "starts Claude Code on your own subscription; run scripts/live-check.sh yourself"]
fn the_real_agent_holds_a_lesson_through_the_pipe() {
    let scratch =
        std::env::temp_dir().join(format!("magnesium-window-live-{}", std::process::id()));
    let folder = std::env::var_os("MAGNESIUM_LIVE_FOLDER")
        .map(PathBuf::from)
        .unwrap_or_else(|| scratch.join("Live-Check"));
    let home = scratch.join("window");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    println!("study folder: {}", folder.display());
    if let Some(trace) = std::env::var_os(mg_core::claude::TRACE_ENV) {
        println!(
            "every line to and from the agent is kept in: {}",
            PathBuf::from(trace).display()
        );
    }
    println!(
        "runtime: {:?}, version {:?}",
        runtime::program(),
        runtime::version()
    );

    runtime::init(&folder).expect("magnesium sets the folder up");

    let minutes = |n: u64| Duration::from_secs(60 * n);
    let live = Live::new(&folder, &home);
    live.manager
        .open_session(false)
        .expect("Claude Code starts");

    live.manager
        .send_new_lesson(
            "Teach me what a prime number is. One short step, then one task. No plan files.",
        )
        .unwrap();
    let first = live.turn(minutes(10), None);
    show("1. a new lesson", &first);
    let problems = first
        .problems
        .clone()
        .expect("the agent reported what it loaded");
    assert!(
        problems.is_empty(),
        "the plugin or its tool server is missing: {problems:#?}"
    );
    assert!(
        first.ok && !first.text.trim().is_empty(),
        "the first reply is empty or failed"
    );
    assert!(first.deltas > 1, "the reply did not arrive piece by piece");

    live.manager.send("2, 3, 5 and 7").unwrap();
    let second = live.turn(minutes(10), None);
    show("2. the same process, a second turn", &second);
    assert!(second.ok && !second.text.trim().is_empty());

    live.manager
        .send("Explain in about 300 words why there are infinitely many primes.")
        .unwrap();
    let third = live.turn(minutes(10), Some(3));
    show("3. a reply interrupted after its first words", &third);
    assert!(third.interrupted, "the interrupt did not end the reply");

    live.manager
        .send("One more time, in about 300 words: why are there infinitely many primes?")
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    live.manager.interrupt().expect("the interrupt is sent");
    let early = live.turn(minutes(2), None);
    show("3b. a reply interrupted before its first word", &early);
    assert!(
        early.interrupted,
        "an interrupt sent before the first word did not end the turn"
    );

    live.manager
        .send("In about 400 words, explain how the sieve of Eratosthenes finds primes.")
        .unwrap();
    let stopped = live.stop_during_reply(
        minutes(10),
        3,
        "primes: the proof that there are infinitely many",
    );
    show("3c. Stop pressed during a reply", &stopped);
    let before_stop = live.events.try_iter().count();
    println!("events that reached the page before Stop, still queued: {before_stop}");
    let after_stop = live.events.recv_timeout(Duration::from_secs(15));
    assert!(
        after_stop.is_err(),
        "the stopped conversation still reached the page: {after_stop:?}"
    );
    drop(live);

    let again = Live::new(&folder, &home);
    let opened = again
        .manager
        .open_session(true)
        .expect("the lesson resumes");
    assert!(
        opened.resumed,
        "the window did not remember the conversation"
    );
    println!("\nearlier turns kept by the window: {}", opened.turns.len());
    again
        .manager
        .send("I'm back. In one line: which four numbers did I give you earlier?")
        .unwrap();
    let fourth = again.turn(minutes(10), None);
    show("4. the same lesson, resumed", &fourth);
    assert!(fourth.ok);
    assert!(
        fourth.text.contains('7') && fourth.text.contains('5'),
        "the resumed conversation did not remember the earlier answer"
    );
    again.manager.stop(None).unwrap();

    let digest = runtime::digest(&folder).expect("the digest reads");
    let sessions = digest["record"]["sessions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    println!("\n== the record ==");
    println!(
        "{}",
        serde_json::to_string_pretty(&digest["record"]).unwrap()
    );
    match runtime::attempts(&folder) {
        Some(attempts) => println!("attempts recorded: {}", attempts.len()),
        None => println!("attempts: this runtime has no `attempts` command"),
    }
    assert!(
        !sessions.is_empty(),
        "no lesson was recorded, so Magnesium's hooks or tool server did not run as they do in a terminal"
    );
    println!("\nAll five parts passed. Look in: {}", folder.display());
}

fn delivered(folder: &Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(folder.join(".magnesium/state.sqlite")).unwrap();
    let mut statement = conn
        .prepare("SELECT text FROM learning_events WHERE speaker='tutor' AND kind='delivery' ORDER BY event_no")
        .unwrap();
    statement
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn gives_away(line: &str) -> bool {
    let lower = line.to_lowercase();
    [
        "mcp",
        "bash",
        "read(",
        "write(",
        "learning_step",
        "search_sources",
        "latexmk",
        "tectonic",
        "/",
        "\\",
        "--",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

#[test]
#[ignore = "starts Claude Code on your own subscription, for half an hour; run it yourself"]
fn a_window_lesson_streams_its_reply_names_its_work_and_builds_a_paper() {
    let scratch =
        std::env::temp_dir().join(format!("magnesium-window-live-48-{}", std::process::id()));
    let folder = scratch.join("Calculus");
    let home = scratch.join("window");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    println!("study folder: {}", folder.display());
    runtime::init(&folder).expect("magnesium sets the folder up");
    let minutes = |n: u64| Duration::from_secs(60 * n);

    let live = Live::new(&folder, &home);
    live.manager
        .open_session(false)
        .expect("Claude Code starts");
    live.manager
        .send_new_lesson("derivatives with the power rule, starting from where I am")
        .unwrap();
    let first = live.turn(minutes(10), None);
    show("1. a new lesson", &first);
    assert_eq!(
        first.problems.as_deref(),
        Some(&[][..]),
        "what the agent loaded"
    );
    assert!(first.ok && first.deltas > 1, "{first:#?}");

    live.manager
        .send("Before the next question: explain in about 200 words what a derivative measures, then give me one task.")
        .unwrap();
    let long = live.turn(minutes(10), None);
    show("2. a long reply", &long);
    let words = long.text.split_whitespace().count();
    let (piece, block) = (long.first_piece_ms.unwrap(), long.first_block_ms.unwrap());
    assert!(words >= 100, "{words} words");
    assert!(
        piece + 1000 < block,
        "first words at {piece} ms, the whole reply at {block} ms"
    );

    let kept = delivered(&folder);
    assert!(
        kept.iter().any(|reply| reply.trim() == long.text.trim()),
        "shown: {:?}\nkept: {kept:#?}",
        long.text
    );

    live.manager
        .send("I think it's 2x, because the power comes down and drops by one.")
        .unwrap();
    let third = live.turn(minutes(10), None);
    show("3. an answer", &third);
    let steps = mg_core::plan::goal_steps(&folder);
    println!("goal steps: {steps:?}");
    assert!(!steps.is_empty(), "the tutor saved no steps for the goal");
    drop(live);
    let home_now = mg_core::study::home(&folder, &mg_core::Store::at(home.clone()));
    let up_next = home_now
        .last
        .as_ref()
        .and_then(|last| last.next_action.clone());
    println!(
        "Up next after the window closed: {up_next:?}\nthe last reply: {}",
        third.text
    );
    assert!(up_next.is_some(), "the course page has no Up next");

    let papers = Live::new(&folder, &home);
    papers
        .manager
        .open_session(false)
        .expect("Claude Code starts");
    let request = "I have a short quiz on the power rule in two days. Build me one 10-minute practice paper of three questions, with its key, as Markdown. Keep it short and do not ask me questions first.";
    papers
        .manager
        .send_shown(request, &format!("/magnesium:papers {request}"))
        .unwrap();
    let built = papers.turn(minutes(40), None);
    show("4. a paper built", &built);
    assert!(built.ok, "{built:#?}");
    assert!(
        built
            .doing
            .iter()
            .any(|line| line.contains("paper") || line.contains("writing")),
        "no line named the paper being written: {:?}",
        built.doing
    );
    for line in &built.doing {
        assert!(
            !gives_away(line),
            "a working line gives a tool away: {line}"
        );
    }
    let work = folder.join("my-answers.md");
    std::fs::write(&work, "Q1: 3x^2\nQ2: 10x^4 - 2\nQ3: ?\n").unwrap();
    let mark = format!(
        "Mark my practice paper. I used 9 of 10 minutes. My work: {}",
        work.display()
    );
    papers
        .manager
        .send_shown(&mark, &format!("/magnesium:papers {mark}"))
        .unwrap();
    let marked = papers.turn(minutes(30), None);
    show("5. the paper marked", &marked);
    assert!(marked.ok);
    for line in &marked.doing {
        assert!(
            !gives_away(line),
            "a working line gives a tool away: {line}"
        );
    }
    papers.manager.stop(None).unwrap();
    match runtime::attempts(&folder) {
        Some(attempts) => println!("attempts recorded: {}", attempts.len()),
        None => println!("attempts: this runtime has no `attempts` command"),
    }
    println!("\nLook in: {}", folder.display());
}

fn saved_state(folder: &Path) -> (i64, i64) {
    let conn = rusqlite::Connection::open(folder.join(".magnesium/state.sqlite")).unwrap();
    let session: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(revision),0) FROM learning_sessions",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let memories: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(revision),0) FROM learner_memories",
            [],
            |r| r.get(0),
        )
        .unwrap();
    (session, memories)
}

#[test]
#[ignore = "starts Claude Code on your own subscription; run it yourself"]
fn a_window_lesson_starts_with_the_record_and_its_notes_save_survives_a_close() {
    let source =
        PathBuf::from(std::env::var_os("MAGNESIUM_LIVE_FOLDER").expect("a folder with a record"));
    let scratch =
        std::env::temp_dir().join(format!("magnesium-window-live-48b-{}", std::process::id()));
    let folder = scratch.join("Course");
    let home = scratch.join("window");
    std::fs::create_dir_all(&home).unwrap();
    assert!(
        std::process::Command::new("cp")
            .arg("-R")
            .arg(&source)
            .arg(&folder)
            .status()
            .unwrap()
            .success()
    );
    println!("study folder: {}", folder.display());
    assert!(
        std::process::Command::new("magnesium")
            .args(["init", "--upgrade-instructions"])
            .current_dir(&folder)
            .status()
            .unwrap()
            .success()
    );
    let minutes = |n: u64| Duration::from_secs(60 * n);
    let live = Live::new(&folder, &home);
    live.manager
        .open_session(false)
        .expect("Claude Code starts");
    for n in 0..5 {
        if n == 0 {
            live.manager
                .send_new_lesson("solving quadratics with the formula")
                .unwrap();
        } else {
            live.manager
                .send("I moved everything to one side and read a, b and c off it, but I took b without its minus sign, as I usually do. Is that where I go wrong?")
                .unwrap();
        }
        let started = Instant::now();
        let mut replied = false;
        let mut text = String::new();
        loop {
            match live
                .events
                .recv_timeout(minutes(10))
                .expect("the turn goes on")
            {
                AgentEvent::TextDone { text: done } => {
                    replied = true;
                    text = done;
                }
                AgentEvent::Working { doing: Some(doing) }
                    if replied && doing.contains("saving") =>
                {
                    println!(
                        "\n== {} . notes being saved after the reply, at {} ms; closing the lesson ==",
                        n + 2,
                        started.elapsed().as_millis()
                    );
                    println!("reply: {}", text.chars().take(300).collect::<String>());
                    let before = saved_state(&folder);
                    live.manager.stop(None).unwrap();
                    let deadline = Instant::now() + Duration::from_secs(45);
                    while Instant::now() < deadline && saved_state(&folder) == before {
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    let after = saved_state(&folder);
                    println!(
                        "session and memory revisions before {before:?}, 45 s after the close {after:?}"
                    );
                    assert_ne!(
                        after, before,
                        "the save in flight was lost when the lesson closed"
                    );
                    println!("\nLook in: {}", folder.display());
                    return;
                }
                AgentEvent::TurnEnded { ok, .. } => {
                    println!(
                        "\n== {} . a turn that ended with no save after its reply (ok: {ok}), at {} ms ==",
                        n + 2,
                        started.elapsed().as_millis()
                    );
                    println!("reply: {}", text.chars().take(300).collect::<String>());
                    break;
                }
                AgentEvent::Exited { detail, .. } => panic!("the agent ended: {detail:?}"),
                _ => {}
            }
        }
    }
    panic!("no turn saved its notes after its reply in five turns");
}

impl Live {
    fn settled(&self, limit: Duration) -> (Option<(Option<String>, bool)>, Vec<String>) {
        let deadline = Instant::now() + limit;
        let (mut task, mut marks) = (None, Vec::new());
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left).expect("the turn settles") {
                AgentEvent::OpenTask {
                    task: open, posed, ..
                } => task = Some((open, posed)),
                AgentEvent::Marked { mark, .. } => {
                    marks.push(format!("{} {}", mark.mark, mark.label))
                }
                AgentEvent::Settled => return (task, marks),
                _ => {}
            }
        }
    }
}

#[test]
#[ignore = "starts Claude Code on your own subscription; run it yourself"]
fn on_claude_code_the_open_task_comes_from_the_record_and_talk_is_not_marked() {
    let scratch =
        std::env::temp_dir().join(format!("magnesium-window-live-66-{}", std::process::id()));
    let folder = scratch.join("Factorising");
    let home = scratch.join("window");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    println!("study folder: {}", folder.display());
    println!(
        "runtime: {:?}, version {:?}",
        runtime::program(),
        runtime::version()
    );
    runtime::init(&folder).expect("magnesium sets the folder up");
    let minutes = |n: u64| Duration::from_secs(60 * n);
    let live = Live::new(&folder, &home);
    if let Some(model) = std::env::var_os("MAGNESIUM_LIVE_MODEL") {
        live.manager.store().set_pick(mg_core::models::Pick {
            model: model.to_string_lossy().into_owned(),
            name: None,
            effort: Some("medium".into()),
        });
    }
    live.manager
        .open_session(false)
        .expect("Claude Code starts");

    live.manager
        .send_new_lesson("Factorising quadratics like x² + 5x + 6. Teach one short idea, then set me x² + 7x + 12 to factorise. Write the problem as a plain sentence, with no bold heading or label.")
        .unwrap();
    let report = live.turn(minutes(10), None);
    println!("\n== 1. the lesson starts ==\n{}", report.text);
    let (task, marks) = live.settled(minutes(2));
    println!("open task from the record: {task:?}; marks: {marks:?}");
    println!(
        "lesson: {:?}",
        runtime::lesson(
            &folder,
            live.manager.store().folder(&folder).session_id.as_deref()
        )
    );
    let Some((Some(posed), true)) = task.clone() else {
        panic!("the record names no task posed by this reply: {task:?}")
    };

    live.manager
        .send("Before I try: why do we look for two numbers that multiply to the last term?")
        .unwrap();
    let report = live.turn(minutes(10), None);
    println!("\n== 2. talk ==\n{}", report.text);
    let (task, marks) = live.settled(minutes(2));
    println!("open task from the record: {task:?}; marks: {marks:?}");
    assert!(marks.is_empty(), "talk was marked: {marks:?}");
    assert_eq!(
        task.and_then(|(open, _)| open).as_deref(),
        Some(posed.as_str()),
        "talk closed the task"
    );

    live.manager
        .send("The numbers are 3 and 4, so x² + 7x + 12 = (x + 3)(x + 4).")
        .unwrap();
    let report = live.turn(minutes(10), None);
    println!("\n== 3. the answer ==\n{}", report.text);
    let (task, marks) = live.settled(minutes(2));
    println!("open task from the record: {task:?}; marks: {marks:?}");
    assert!(!marks.is_empty(), "the answer was not marked");
    assert_ne!(
        task.and_then(|(open, _)| open).as_deref(),
        Some(posed.as_str()),
        "the answered task is still open"
    );
    println!("\nLook in: {}", folder.display());
}

#[test]
#[ignore = "starts Claude Code on your own subscription; run it yourself"]
fn a_window_lesson_writes_its_mathematics_in_tex() {
    let scratch =
        std::env::temp_dir().join(format!("magnesium-window-live-tex-{}", std::process::id()));
    let folder = scratch.join("Logistic-Regression");
    let home = scratch.join("window");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    println!("study folder: {}", folder.display());
    runtime::init(&folder).expect("magnesium sets the folder up");
    let live = Live::new(&folder, &home);
    if let Some(model) = std::env::var_os("MAGNESIUM_LIVE_MODEL") {
        live.manager.store().set_pick(mg_core::models::Pick {
            model: model.to_string_lossy().into_owned(),
            name: None,
            effort: Some("medium".into()),
        });
    }
    live.manager
        .open_session(false)
        .expect("Claude Code starts");
    live.manager
        .send_new_lesson("The logistic sigmoid and its derivative. Show me the function, then set me one short task on it.")
        .unwrap();
    let report = live.turn(Duration::from_secs(600), None);
    println!("\n== the reply ==\n{}", report.text);
    let tex = report.text.contains('$') || report.text.contains("\\(");
    let plain = plain_fractions(&report.text);
    println!("TeX: {tex}; plain-text fractions: {plain:?}");
    assert!(tex, "the reply holds no TeX");
    assert!(
        plain.is_empty(),
        "the reply writes fractions as plain text: {plain:?}"
    );
}

fn plain_fractions(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut in_math = false;
    let chars: Vec<char> = text.chars().collect();
    for (at, c) in chars.iter().enumerate() {
        if *c == '$' {
            in_math = !in_math;
            continue;
        }
        if in_math || *c != '/' {
            continue;
        }
        let before = chars[..at].iter().rev().find(|c| **c != ' ');
        let after = chars[at + 1..].iter().find(|c| **c != ' ');
        if before.is_some_and(|c| c.is_alphanumeric() || *c == ')') && after == Some(&'(') {
            found.push(
                chars[at.saturating_sub(8)..(at + 12).min(chars.len())]
                    .iter()
                    .collect(),
            );
        }
    }
    found
}

#[test]
#[ignore = "starts Claude Code on your own subscription; run it yourself"]
fn a_window_lessons_skill_names_stay_in_words() {
    let lessons = [
        (
            "Logistic-Regression",
            "The logistic sigmoid and its derivative. Show me the function and its derivative, then set me this task: give sigma(0) and sigma'(0), and say what sigma(s) tends to as s grows large, with a reason.",
            "sigma(0) = 1/2 and sigma'(0) = sigma(0)(1 - sigma(0)) = 1/4. As s grows, e^(-s) goes to 0, so sigma(s) tends to 1.",
        ),
        (
            "Quadratics",
            "The quadratic formula. Show it to me, then set me this task: solve x^2 - 5x + 6 = 0 with the formula and give both roots.",
            "a = 1, b = -5, c = 6, so the discriminant is 25 - 24 = 1 and x = (5 ± 1)/2, which gives x = 3 and x = 2.",
        ),
    ];
    let scratch = std::env::temp_dir().join(format!(
        "magnesium-window-live-names-{}",
        std::process::id()
    ));
    let mut found = Vec::new();
    for (name, start, answer) in lessons {
        let folder = scratch.join(name);
        let home = scratch.join(format!("window-{name}"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        println!("\nstudy folder: {}", folder.display());
        runtime::init(&folder).expect("magnesium sets the folder up");
        let live = Live::new(&folder, &home);
        if let Some(model) = std::env::var_os("MAGNESIUM_LIVE_MODEL") {
            live.manager.store().set_pick(mg_core::models::Pick {
                model: model.to_string_lossy().into_owned(),
                name: None,
                effort: Some("medium".into()),
            });
        }
        live.manager
            .open_session(false)
            .expect("Claude Code starts");
        live.manager.send_new_lesson(start).unwrap();
        let report = live.turn(Duration::from_secs(600), None);
        println!("== the lesson starts ==\n{}", report.text);
        let (task, _) = live.settled(Duration::from_secs(120));
        println!("open task: {task:?}");
        live.manager.send(answer).unwrap();
        let report = live.turn(Duration::from_secs(600), None);
        println!("== the answer's reply ==\n{}", report.text);
        let (task, marks) = live.settled(Duration::from_secs(120));
        println!("open task: {task:?}\nmarks: {marks:?}");
        let session = live.manager.store().folder(&folder).session_id;
        println!("lesson: {:?}", runtime::lesson(&folder, session.as_deref()));
        let saved = runtime::marks(&folder).unwrap_or_default();
        for mark in &saved {
            println!("saved skill: {:?}", mark.label);
            if mark.label.contains('$') || mark.label.contains('\\') {
                found.push(mark.label.clone());
            }
        }
        assert!(!saved.is_empty(), "the answer was not marked in {name}");
    }
    assert!(found.is_empty(), "skill names saved in TeX: {found:?}");
}

#[test]
#[ignore = "starts Claude Code on your own subscription; run it yourself"]
fn a_window_lessons_first_call_starts_the_lesson() {
    let trace = PathBuf::from(
        std::env::var_os(mg_core::claude::TRACE_ENV).expect("a new file in MAGNESIUM_APP_TRACE"),
    );
    let scratch = std::env::temp_dir().join(format!(
        "magnesium-window-live-start-{}",
        std::process::id()
    ));
    let folder = scratch.join("Intro-Statistics");
    let home = scratch.join("window");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    println!("study folder: {}", folder.display());
    runtime::init(&folder).expect("magnesium sets the folder up");
    let live = Live::new(&folder, &home);
    if let Some(model) = std::env::var_os("MAGNESIUM_LIVE_MODEL") {
        live.manager.store().set_pick(mg_core::models::Pick {
            model: model.to_string_lossy().into_owned(),
            name: None,
            effort: Some("medium".into()),
        });
    }
    live.manager
        .open_session(false)
        .expect("Claude Code starts");
    live.manager
        .send_new_lesson("Let's work on sampling distributions.")
        .unwrap();
    let report = live.turn(Duration::from_secs(600), None);
    println!("\n== the reply ==\n{}", report.text);
    let calls = learning_steps(&trace);
    for (input, result) in &calls {
        let shown: String = result.chars().take(200).collect();
        println!("learning_step {input}\n  -> {shown}");
    }
    let (input, result) = calls.first().expect("the tutor called learning_step");
    assert!(
        !result.starts_with("{\"error\""),
        "the first call was refused: {input}\n{result}"
    );
}

fn learning_steps(trace: &Path) -> Vec<(serde_json::Value, String)> {
    let text = std::fs::read_to_string(trace).unwrap_or_default();
    let mut calls: Vec<(String, serde_json::Value, String)> = Vec::new();
    for line in text.lines() {
        let Some(json) = line.strip_prefix("< ").and_then(|l| l.split_once(' ')) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json.1) else {
            continue;
        };
        let Some(blocks) = value["message"]["content"].as_array() else {
            continue;
        };
        for block in blocks {
            let id = |key: &str| block[key].as_str().unwrap_or_default().to_owned();
            match block["type"].as_str() {
                Some("tool_use")
                    if block["name"]
                        .as_str()
                        .is_some_and(|n| n.ends_with("__learning_step"))
                        && !calls.iter().any(|(seen, ..)| *seen == id("id")) =>
                {
                    calls.push((id("id"), block["input"].clone(), String::new()));
                }
                Some("tool_result") => {
                    if let Some(call) = calls
                        .iter_mut()
                        .find(|(seen, ..)| *seen == id("tool_use_id"))
                    {
                        call.2 = match &block["content"] {
                            serde_json::Value::String(text) => text.clone(),
                            parts => parts
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|part| part["text"].as_str())
                                .collect(),
                        };
                    }
                }
                _ => {}
            }
        }
    }
    calls
        .into_iter()
        .map(|(_, input, result)| (input, result))
        .collect()
}

#[test]
#[ignore = "starts Claude Code on your own subscription; run it yourself"]
fn questions_work_and_a_dispute_are_judged_with_no_label() {
    let scratch =
        std::env::temp_dir().join(format!("magnesium-window-live-card-{}", std::process::id()));
    let folder = scratch.join("Statistics");
    let home = scratch.join("window");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    println!("study folder: {}", folder.display());
    runtime::init(&folder).expect("magnesium sets the folder up");
    let limit = Duration::from_secs(600);
    let live = Live::new(&folder, &home);
    live.manager
        .set_pick(
            &std::env::var("MAGNESIUM_LIVE_MODEL").unwrap_or_else(|_| "opus".into()),
            Some("medium"),
        )
        .expect("the model is picked");
    let marks = || {
        runtime::marks(&folder)
            .unwrap_or_default()
            .into_iter()
            .filter(|mark| mark.record)
            .collect::<Vec<_>>()
    };
    let answers = || {
        marks()
            .iter()
            .map(|mark| mark.id.split(':').next().unwrap().to_owned())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let told = |title: &str, words: &str, signals: Option<Signals>| {
        println!("\n>> learner: {words}\n   beside it: {signals:?}");
        live.manager.send_beside(words, signals).unwrap();
        let report = live.turn(limit, None);
        show(title, &report);
        let (task, marked) = live.settled(Duration::from_secs(60));
        println!(
            "open task: {task:?}\nmarked: {marked:?}\nanswers on the record: {}",
            answers().len()
        );
        assert!(report.ok, "{title}: the turn failed");
        task
    };

    live.manager
        .open_session(false)
        .expect("Claude Code starts");
    live.manager
        .send_new_lesson("the standard error of a mean, from scratch: one short step, then one small task with numbers for me to work out")
        .unwrap();
    let opening = live.turn(limit, None);
    show("1. the lesson opens with a task", &opening);
    let (task, _) = live.settled(Duration::from_secs(60));
    println!("open task: {task:?}");
    let open = task
        .and_then(|(task, _)| task)
        .expect("the tutor set a task");

    let task = told(
        "2. a question on the line while the task is open",
        "wait, why is it the square root of n and not n?",
        Some(Signals::default()),
    );
    assert_eq!(answers().len(), 0, "a question was marked as an answer");
    let still = task.and_then(|(task, _)| task);
    println!(
        "the same task still open: {}",
        still.as_deref() == Some(open.as_str())
    );
    assert!(still.is_some(), "the question closed the task");

    let _ = told(
        "3. an answer from the card, the wrong way round",
        "I divided the standard deviation by n itself, so whatever s over n comes to",
        Some(Signals {
            answer: true,
            confidence: Some(Sureness::Sure),
            ..Signals::default()
        }),
    );
    assert_eq!(
        answers().len(),
        1,
        "the answer from the card was not recorded once"
    );

    let mark = marks().pop().unwrap();
    let _ = told(
        "4. the mark looked at again",
        &format!("I think this mark is wrong: {}.", mark.label),
        Some(Signals {
            dispute: Some(mark.id.clone()),
            ..Signals::default()
        }),
    );
    println!(
        "the mark before: {}, after: {:?}",
        mark.mark,
        marks().iter().map(|m| &m.mark).collect::<Vec<_>>()
    );
    assert_eq!(answers().len(), 1, "the dispute recorded another answer");
    live.manager.stop(None).unwrap();

    live.manager
        .open_session(false)
        .expect("a second lesson starts");
    let before = answers().len();
    let _ = told(
        "5. work handed in with no task open",
        "I did this one on paper last night without my notes. A sample of 36 jars has s = 12 grams, find the standard error of the mean. I got 12 / sqrt(36) = 2 grams. Can you check it?",
        Some(Signals::default()),
    );
    println!(
        "answers recorded for the work handed in: {}",
        answers().len() - before
    );
    live.manager.stop(None).unwrap();
    println!("\nLook in: {}", folder.display());
}
