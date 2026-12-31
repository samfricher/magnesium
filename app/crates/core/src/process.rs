use std::fs::File;
use std::io::Write;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::agent::lock;
use crate::paths;

pub(crate) struct Process {
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    complaints: Mutex<File>,
}

impl Process {
    pub(crate) fn start(mut command: Command) -> std::io::Result<(Arc<Self>, ChildStdout)> {
        let complaints = tempfile::tempfile()?;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(complaints.try_clone()?)
            .spawn()?;
        let out = child.stdout.take();
        let out = out.ok_or_else(|| std::io::Error::other("it gave no output"))?;
        let process = Self {
            stdin: Mutex::new(child.stdin.take()),
            child: Mutex::new(child),
            complaints: Mutex::new(complaints),
        };
        Ok((Arc::new(process), out))
    }

    pub(crate) fn tell(&self, value: &Value) -> Result<(), String> {
        let mut stdin = lock(&self.stdin);
        let stdin = stdin.as_mut().ok_or("The tutor is not running.")?;
        stdin
            .write_all(format!("{value}\n").as_bytes())
            .map_err(|e| format!("The tutor stopped listening: {e}."))
    }

    pub(crate) fn say(&self, text: &str) -> Result<(), String> {
        self.tell(&json!({
            "type": "user",
            "message": {"role": "user", "content": text},
            "parent_tool_use_id": null,
            "session_id": "default",
        }))
    }

    pub(crate) fn request(&self, id: &str, request: &Value) -> Result<(), String> {
        self.tell(&json!({"type": "control_request", "request_id": id, "request": request}))
    }

    pub(crate) fn respond(&self, id: &str, response: &Value) {
        let answered = json!({"subtype": "success", "request_id": id, "response": response});
        let _ = self.tell(&json!({"type": "control_response", "response": answered}));
    }

    pub(crate) fn interrupt(&self) -> Result<(), String> {
        let request = json!({"subtype": "interrupt", "cancel_queued": true});
        self.request("interrupt", &request)
    }

    pub(crate) fn hang_up(&self) {
        *lock(&self.stdin) = None;
    }

    pub(crate) fn kill(&self) {
        let _ = lock(&self.child).kill();
    }

    pub(crate) fn end_in(
        self: &Arc<Self>,
        wait: Duration,
        still_wanted: impl Fn() -> bool + Send + 'static,
    ) {
        let process = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(wait);
            if still_wanted() {
                process.ask_to_end();
                thread::sleep(Duration::from_secs(5));
                process.kill();
            }
        });
    }

    fn ask_to_end(&self) {
        let mut child = lock(&self.child);
        if matches!(child.try_wait(), Ok(None)) {
            let id = child.id().to_string();
            let _ = Command::new("kill").args(["-TERM", &id]).status();
        }
    }

    pub(crate) fn ended(&self, wait: Duration) -> (Option<ExitStatus>, String) {
        self.hang_up();
        let status = paths::within(wait, || lock(&self.child).try_wait().ok().flatten());
        if status.is_none() {
            self.kill();
            let _ = lock(&self.child).wait();
        }
        let complaints = paths::written(&mut lock(&self.complaints));
        (status, complaints.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_process_that_is_being_waited_for_can_still_be_killed() {
        let mut command = Command::new("/bin/sleep");
        command.arg("60");
        let (process, _out) = Process::start(command).unwrap();
        let began = Instant::now();
        thread::scope(|all| {
            all.spawn(|| process.ended(Duration::from_secs(20)));
            thread::sleep(Duration::from_millis(300));
            process.kill();
        });
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}
