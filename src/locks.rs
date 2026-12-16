use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rusqlite::Connection;

const PAUSES_MS: [u64; 8] = [1, 2, 5, 10, 15, 20, 25, 50];

static GIVE_UP: OnceLock<Instant> = OnceLock::new();

pub(crate) fn wait_at_most(all_together: Duration) {
    let _ = GIVE_UP.set(Instant::now() + all_together);
}

pub(crate) fn at_most(usual: Duration) -> Duration {
    GIVE_UP.get().map_or(usual, |until| {
        usual.min(until.saturating_duration_since(Instant::now()) / 2)
    })
}

pub(crate) fn wait(conn: &Connection, usual: Duration) -> rusqlite::Result<()> {
    if GIVE_UP.get().is_some() {
        conn.busy_handler(Some(until_given_up))
    } else {
        conn.busy_timeout(usual)
    }
}

fn until_given_up(tries: i32) -> bool {
    let tries = usize::try_from(tries).unwrap_or_default();
    let pause = Duration::from_millis(PAUSES_MS[tries.min(PAUSES_MS.len() - 1)]);
    let goes_on = GIVE_UP
        .get()
        .is_some_and(|until| Instant::now() + pause < *until);
    if goes_on {
        std::thread::sleep(pause);
    }
    goes_on
}
