use std::fmt::Display;
use std::io::Read;
use std::process::{Child, Command, Stdio};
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
        .map_err(|error| failed(format!("it did not start: {error}")))?;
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
    if !status.success() {
        return Err(failed(format!("it ended with {status}")));
    }
    Ok(output)
}

fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        let group = nix::unistd::Pid::from_raw(child.id() as i32);
        let _ = nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}
