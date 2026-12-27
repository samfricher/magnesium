use std::fmt::Display;
use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::SourceError;
use crate::request::OperationCancellation;

const TICK: Duration = Duration::from_millis(10);

pub(super) fn failed(detail: impl Display) -> SourceError {
    SourceError::Invalid(format!("private PDF extractor failed: {detail}"))
}

pub(super) fn run(
    mut command: Command,
    output_limit: usize,
    deadline: Duration,
    cancellation: &OperationCancellation,
) -> Result<Vec<u8>, SourceError> {
    let ends = Instant::now() + deadline;
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|error| SourceError::NotStarted(error.to_string()))?;
    let output = wait(&mut child, output_limit, ends, cancellation);
    if output.is_err() {
        stop(&mut child);
    }
    output
}

fn wait(
    child: &mut Child,
    output_limit: usize,
    ends: Instant,
    cancellation: &OperationCancellation,
) -> Result<Vec<u8>, SourceError> {
    let stdout = child.stdout.take().expect("the output is piped");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let read = stdout
            .take(output_limit as u64 + 1)
            .read_to_end(&mut output);
        let _ = sender.send(read.map(|_| output));
    });
    let output = loop {
        cancellation.check()?;
        if Instant::now() >= ends {
            return Err(SourceError::PdfTimeout);
        }
        if let Ok(output) = receiver.recv_timeout(TICK) {
            break output.map_err(failed)?;
        }
    };
    if output.len() > output_limit {
        return Err(failed("its output is too long"));
    }
    let status = child.wait().map_err(failed)?;
    if was_cut_short(status) {
        return Err(SourceError::PdfTimeout);
    }
    if !status.success() {
        return Err(failed(format!("it ended with {status}")));
    }
    Ok(output)
}

#[cfg(unix)]
fn was_cut_short(status: ExitStatus) -> bool {
    use rustix::process::Signal;
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    signal.is_some_and(|signal| {
        [Signal::XCPU, Signal::KILL, Signal::TERM]
            .map(Signal::as_raw)
            .contains(&signal)
    })
}

#[cfg(not(unix))]
fn was_cut_short(_: ExitStatus) -> bool {
    false
}

fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}
