use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::request::OperationCancellation;
use crate::workspace::{create_private_dir_all, os_random_hex};

const MAX_CODE_BYTES: usize = 16 * 1024;
const MAX_OUTPUT_BYTES: usize = 16 * 1024;
const MAX_DRAIN_BYTES: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

const BOOTSTRAP: &str = r#"import os, sys
try:
    import resource
    resource.setrlimit(resource.RLIMIT_CPU, (5, 5))
    resource.setrlimit(resource.RLIMIT_FSIZE, (1048576, 1048576))
except Exception:
    pass
code = sys.stdin.read()
sys.stdin.close()
real = os.path.realpath
temp = real(os.getcwd())
read_roots = tuple(sorted({
    real(p)
    for p in (
        temp,
        sys.prefix,
        sys.base_prefix,
        sys.exec_prefix,
        sys.base_exec_prefix,
        "/usr/lib",
        "/System/Library",
        "/Library/Frameworks",
        "/opt/homebrew",
        "/usr/local",
        "/lib",
        "/lib64",
        "/dev/null",
        "/dev/urandom",
        "/etc/localtime",
        "/usr/share/zoneinfo",
        *sys.path,
    )
    if p and os.path.exists(p)
}))
def under(path, roots):
    try:
        p = real(os.fspath(path))
    except Exception:
        return False
    return any(p == r or p.startswith(r + os.sep) for r in roots)
blocked = {
    "os.system",
    "os.posix_spawn",
    "os.fork",
    "os.forkpty",
    "os.exec",
    "os.kill",
    "os.killpg",
    "os.spawn",
    "pty.fork",
    "subprocess.Popen",
    "socket.connect",
    "socket.bind",
    "socket.sendto",
    "socket.sendmsg",
    "socket.getaddrinfo",
    "socket.getnameinfo",
    "socket.gethostbyname",
    "urllib.Request",
    "http.client.connect",
    "http.client.send",
    "ftplib.connect",
    "smtplib.connect",
    "webbrowser.open",
}
mutates = {
    "os.remove",
    "os.rmdir",
    "os.mkdir",
    "os.chmod",
    "os.chown",
    "os.symlink",
    "os.link",
    "os.truncate",
    "os.utime",
    "shutil.rmtree",
}
def audit(event, args):
    if event in blocked or event.startswith(("subprocess.", "socket.connect", "socket.bind", "urllib.", "http.client.", "ftplib.", "smtplib.")):
        raise PermissionError(f"blocked in compute: {event}")
    if event == "ctypes.dlopen":
        if args and args[0] is not None and not under(args[0], read_roots):
            raise PermissionError("loading libraries outside Python runtime is blocked")
    elif event == "open":
        path, mode, flags = args
        if isinstance(path, int):
            return
        writing = (
            (isinstance(mode, str) and any(ch in mode for ch in ("w", "a", "x", "+")))
            or (isinstance(flags, int) and bool(flags & (os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC | os.O_APPEND)))
        )
        if writing:
            if not under(path, (temp,)):
                raise PermissionError("write outside compute scratch is blocked")
        elif not under(path, read_roots):
            raise PermissionError("read outside Python runtime is blocked")
    elif event in mutates:
        if not args or not under(args[0], (temp,)):
            raise PermissionError(f"mutation outside compute scratch is blocked: {event}")
    elif event in ("os.rename", "os.replace"):
        if len(args) < 2 or not (under(args[0], (temp,)) and under(args[1], (temp,))):
            raise PermissionError(f"rename outside compute scratch is blocked: {event}")
    elif event in ("os.listdir", "os.scandir"):
        if args and args[0] is not None and not under(args[0], read_roots):
            raise PermissionError("listing outside Python runtime is blocked")
sys.addaudithook(audit)
exec(compile(code, "<compute>", "exec"), {"__name__": "__main__"})
"#;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComputeRequest {
    #[schemars(
        description = "Short Python 3 snippet to run for deterministic math, symbolic, or algorithmic verification (max 16 KiB). Print the result to stdout."
    )]
    pub(crate) code: String,
}

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new() -> io::Result<Self> {
        let suffix = os_random_hex(16)?;
        let path = env::temp_dir().join(format!("magnesium-compute-{suffix}"));
        create_private_dir_all(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn find_python() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["python3.exe", "python.exe"]
    } else {
        &["python3"]
    };
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    #[cfg(unix)]
    for fallback in [
        "/opt/homebrew/bin/python3",
        "/usr/local/bin/python3",
        "/usr/bin/python3",
    ] {
        let candidate = PathBuf::from(fallback);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn read_bounded(mut reader: impl Read, flood: Arc<AtomicBool>) -> (String, bool) {
    let mut kept = Vec::new();
    let mut truncated = false;
    let mut total = 0usize;
    let mut chunk = [0u8; 4096];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                total = total.saturating_add(n);
                if kept.len() < MAX_OUTPUT_BYTES {
                    let room = MAX_OUTPUT_BYTES - kept.len();
                    let take = n.min(room);
                    kept.extend_from_slice(&chunk[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
                if total > MAX_DRAIN_BYTES {
                    flood.store(true, Ordering::Relaxed);
                    break;
                }
            }
        }
    }
    (String::from_utf8_lossy(&kept).into_owned(), truncated)
}

pub(crate) fn handle(request: ComputeRequest) -> Result<Value, String> {
    run_with_timeout(request, TIMEOUT)
}

fn run_with_timeout(request: ComputeRequest, timeout: Duration) -> Result<Value, String> {
    if request.code.trim().is_empty() {
        return Err("compute: code must not be empty".into());
    }
    if request.code.len() > MAX_CODE_BYTES {
        return Err(format!("compute: code exceeds {MAX_CODE_BYTES} bytes"));
    }
    let python = find_python().ok_or_else(|| "compute: python3 is not available".to_owned())?;
    let scratch = ScratchDir::new().map_err(|e| format!("compute: scratch dir failed: {e}"))?;
    let mut command = Command::new(&python);
    command
        .args(["-I", "-B", "-c", BOOTSTRAP])
        .current_dir(scratch.path())
        .env_clear()
        .env("HOME", scratch.path())
        .env("TMPDIR", scratch.path())
        .env("TEMP", scratch.path())
        .env("TMP", scratch.path())
        .env("LC_ALL", "C.UTF-8")
        .env("LANG", "C.UTF-8")
        .env("PYTHONHASHSEED", "0")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("PYTHONNOUSERSITE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("compute: could not start python3: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let code = request.code.into_bytes();
        thread::spawn(move || {
            let _ = stdin.write_all(&code);
        });
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "compute: missing stdout pipe".to_owned())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "compute: missing stderr pipe".to_owned())?;
    let flood = Arc::new(AtomicBool::new(false));
    let out_flood = Arc::clone(&flood);
    let err_flood = Arc::clone(&flood);
    let out_thread = thread::spawn(move || read_bounded(stdout, out_flood));
    let err_thread = thread::spawn(move || read_bounded(stderr, err_flood));

    let started = Instant::now();
    let cancellation = OperationCancellation::none();
    let mut timed_out = false;
    let mut flooded = false;
    let exit_code = loop {
        if cancellation.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_thread.join();
            let _ = err_thread.join();
            return Err("request_cancelled: compute was cancelled".into());
        }
        if flood.load(Ordering::Relaxed) {
            flooded = true;
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if started.elapsed() >= timeout => {
                timed_out = true;
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err(format!("compute: failed waiting for python3: {e}"));
            }
        }
    };
    let (stdout, out_truncated) = out_thread.join().unwrap_or_default();
    let (mut stderr, err_truncated) = err_thread.join().unwrap_or_default();
    let truncated = out_truncated || err_truncated || flooded;
    if timed_out && stderr.trim().is_empty() {
        stderr = format!("timed out after {} seconds", timeout.as_secs());
    } else if flooded && stderr.trim().is_empty() {
        stderr = format!("output exceeded {MAX_DRAIN_BYTES} bytes");
    }
    let ok = exit_code == Some(0) && !timed_out && !flooded;
    Ok(json!({
        "ok": ok,
        "exit_code": exit_code,
        "stdout": stdout,
        "stderr": stderr,
        "timed_out": timed_out,
        "truncated": truncated,
    }))
}

#[cfg(test)]
mod tests;
