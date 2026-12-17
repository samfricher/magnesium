use std::time::Instant;

use mg_core::store::{Store, Turn};
use mg_core::workspace;

fn turn(session: &str, ms: i64, n: usize) -> Turn {
    let tutor = format!(
        "Good. Now take the sample mean of $n = {n}$ draws.\n\n{}",
        "The standard error is $\\sigma/\\sqrt{n}$, so with $\\sigma = 4$ and $n = 16$ it is $1$. Write the interval as $\\bar x \\pm 1.96 \\cdot \\mathrm{SE}$ and say what it covers. ".repeat(14)
    );
    serde_json::from_value(serde_json::json!({
        "session": session,
        "ms": ms,
        "learner": format!("I think it is about {n}, because the spread shrinks with the square root of n."),
        "tutor": tutor,
        "intent": "answer",
        "task": "Find the standard error of the mean.",
        "mark_ids": ["a1", "b2"],
    }))
    .unwrap()
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times[times.len() / 2]
}

#[test]
#[ignore = "a timing, run with --release --ignored --nocapture"]
fn listing_a_large_library() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::at(root.path().join("home"));
    let (spaces, sessions, per) = (6, 40, 40);
    for s in 0..spaces {
        let folder = root.path().join(format!("space-{s}"));
        std::fs::create_dir_all(&folder).unwrap();
        store.opened(&folder);
        for k in 0..sessions {
            for t in 0..per {
                let ms = 1_700_000_000_000 + (k * per + t) as i64 * 60_000;
                store.append_turn(&folder, &turn(&format!("sess-{s}-{k}"), ms, t));
            }
        }
    }
    let bytes: u64 = std::fs::read_dir(root.path().join("home/transcripts"))
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum();
    let folders: Vec<_> = (0..spaces)
        .map(|s| root.path().join(format!("space-{s}")))
        .collect();
    let time = |run: &dyn Fn() -> usize| {
        median(
            (0..7)
                .map(|_| {
                    let started = Instant::now();
                    std::hint::black_box(run());
                    started.elapsed().as_secs_f64() * 1000.0
                })
                .collect(),
        )
    };
    let listing = time(&|| workspace::workspaces(&store).len());
    let whole = time(&|| folders.iter().map(|f| store.all_turns(f).len()).sum());
    let heads = time(&|| folders.iter().map(|f| store.turn_heads(f).len()).sum());
    assert_eq!(workspace::workspaces(&store).len(), spaces);
    println!(
        "{spaces} spaces, {} turns, {:.1} MB of transcripts: workspaces {listing:.1} ms; every turn read whole {whole:.1} ms, read as heads {heads:.1} ms, one after another",
        spaces * sessions * per,
        bytes as f64 / 1e6
    );
}
