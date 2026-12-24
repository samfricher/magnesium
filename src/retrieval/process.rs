use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::request::OperationCancellation;

const TICK: Duration = Duration::from_millis(10);
const EXIT_TICK: Duration = Duration::from_millis(1);

pub(super) enum Ended {
    Output(Vec<u8>),
    Failed(String),
    Timeout,
    Cancelled,
}

pub(super) fn run(
    mut command: Command,
    input: Option<&[u8]>,
    output_limit: usize,
    deadline: Duration,
    cancellation: &OperationCancellation,
) -> Ended {
    let started = Instant::now();
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return Ended::Failed(format!("it did not start: {error}")),
    };
    let sent = match (child.stdin.take(), input) {
        (Some(mut stdin), Some(input)) => stdin.write_all(input),
        _ => Ok(()),
    };
    let ended = match sent {
        Ok(()) => wait(&mut child, output_limit, started, deadline, cancellation),
        Err(error) => Err(Ended::Failed(format!("it took no input: {error}"))),
    };
    match ended {
        Ok(output) => Ended::Output(output),
        Err(ended) => {
            stop(&mut child);
            ended
        }
    }
}

fn wait(
    child: &mut Child,
    output_limit: usize,
    started: Instant,
    deadline: Duration,
    cancellation: &OperationCancellation,
) -> Result<Vec<u8>, Ended> {
    let failed = |error: io::Error| Ended::Failed(error.to_string());
    let stdout = child.stdout.take().expect("the output is piped");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let read = stdout
            .take(output_limit as u64 + 1)
            .read_to_end(&mut output);
        let _ = sender.send(read.map(|_| output));
    });
    let mut output = None;
    loop {
        if output.is_none() {
            output = receiver.recv_timeout(TICK).ok();
        } else {
            thread::sleep(EXIT_TICK);
        }
        if cancellation.is_cancelled() {
            return Err(Ended::Cancelled);
        }
        if started.elapsed() >= deadline {
            return Err(Ended::Timeout);
        }
        if output.is_some()
            && let Some(status) = child.try_wait().map_err(failed)?
        {
            let output = output.take().unwrap_or(Ok(Vec::new())).map_err(failed)?;
            return if !status.success() {
                Err(Ended::Failed(format!("it ended with {status}")))
            } else if output.len() > output_limit {
                Err(Ended::Failed("its output is too long".to_owned()))
            } else {
                Ok(output)
            };
        }
    }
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
