use std::path::Path;
use std::process::Command;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use mg_core::agent::AgentEvent;

pub fn executable(path: &Path, script: &str) {
    let written_outside_this_process = Command::new("/bin/sh")
        .args(["-c", r#"printf %s "$2" > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(script)
        .status()
        .unwrap();
    assert!(written_outside_this_process.success());
}

pub fn until(
    events: &Receiver<AgentEvent>,
    seen: &mut Vec<AgentEvent>,
    what: &str,
    matches: impl Fn(&AgentEvent) -> bool,
) -> AgentEvent {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = events
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("no {what} within 30 s; saw {seen:#?}"));
        seen.push(event.clone());
        if matches(&event) {
            return event;
        }
    }
}
