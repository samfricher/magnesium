use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::request::OperationCancellation;
use crate::workspace::{GlobalPaths, Workspace, create_private_dir_all, os_random_hex};

const MAX_CODE_BYTES: usize = 16 * 1024;
const MAX_OUTPUT_BYTES: usize = 16 * 1024;
const MAX_DRAIN_BYTES: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const PYTHON_ENV_OVERRIDE: &str = "MAGNESIUM_COMPUTE_PYTHON";
const MATH_LIBS: [&str; 4] = ["sympy", "mpmath", "numpy", "scipy"];

const PROBE: &str = r#"import importlib.util, json, os, sys
roots = []
for p in (sys.prefix, sys.base_prefix, sys.exec_prefix, sys.base_exec_prefix, *sys.path):
    if p and os.path.exists(p):
        roots.append(os.path.realpath(p))
libs = [name for name in ("sympy", "mpmath", "numpy", "scipy") if importlib.util.find_spec(name) is not None]
print(json.dumps({
    "executable": sys.executable,
    "real_exec": os.path.realpath(sys.executable),
    "roots": sorted(set(roots)),
    "libraries": libs,
}))
"#;

const BOOTSTRAP: &str = r#"def _magnesium_boot():
    import os, sys
    try:
        import resource
        resource.setrlimit(resource.RLIMIT_CPU, (5, 5))
        resource.setrlimit(resource.RLIMIT_FSIZE, (1048576, 1048576))
    except Exception:
        pass
    code = sys.stdin.read()
    sys.stdin.close()
    real = os.path.realpath
    fspath = os.fspath
    fsdecode = os.fsdecode
    sep = os.sep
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
            "/Library/Frameworks/Python.framework",
            "/dev/null",
            "/dev/urandom",
            "/etc/localtime",
            "/private/etc/localtime",
            "/usr/share/zoneinfo",
            *sys.path,
        )
        if p and os.path.exists(p)
    }))
    def under(path, roots):
        try:
            p = real(fsdecode(fspath(path)))
        except Exception:
            return False
        return any(p == r or p.startswith(r + sep) for r in roots)
    blocked = frozenset({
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
    })
    mutates = frozenset({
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
    })
    blocked_syms = frozenset({
        "system",
        "popen",
        "fork",
        "vfork",
        "execl",
        "execle",
        "execlp",
        "execv",
        "execve",
        "execvp",
        "execvpe",
        "posix_spawn",
        "posix_spawnp",
        "open",
        "openat",
        "fopen",
        "freopen",
        "creat",
        "opendir",
        "stat",
        "lstat",
        "fstatat",
        "access",
        "faccessat",
        "unlink",
        "unlinkat",
        "rename",
        "chmod",
        "chown",
        "mkdir",
        "rmdir",
        "symlink",
        "link",
        "socket",
        "connect",
        "bind",
        "kill",
    })
    o_write = os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC | os.O_APPEND
    def audit(event, args):
        if event in blocked or event.startswith(("subprocess.", "socket.connect", "socket.bind", "urllib.", "http.client.", "ftplib.", "smtplib.")):
            raise PermissionError(f"blocked in compute: {event}")
        if event == "ctypes.dlopen":
            target = args[0] if args else None
            if target is not None and not under(target, read_roots):
                raise PermissionError("loading dynamic libraries outside Python runtime is blocked")
        elif event in ("ctypes.dlsym", "ctypes.dlsym/handle"):
            sym = fsdecode(args[1]) if len(args) > 1 and args[1] is not None else ""
            if sym in blocked_syms:
                raise PermissionError(f"blocked C symbol in compute: {sym}")
        elif event == "sqlite3.connect":
            target = args[0] if args else None
            if target not in (":memory:", b":memory:") and (target is None or not under(target, (temp,))):
                raise PermissionError("sqlite3 outside compute scratch is blocked")
        elif event == "open":
            path, mode, flags = args
            if isinstance(path, int):
                return
            writing = (
                (isinstance(mode, str) and any(ch in mode for ch in ("w", "a", "x", "+")))
                or (isinstance(flags, int) and bool(flags & o_write))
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
        elif event in ("os.listdir", "os.scandir", "os.stat", "os.lstat"):
            if args and args[0] is not None and not isinstance(args[0], int) and not under(args[0], read_roots):
                raise PermissionError(f"access outside Python runtime is blocked: {event}")
    def equiv(a, b, tol=1e-9):
        try:
            import sympy as _sp
            ea = _sp.sympify(a)
            eb = _sp.sympify(b)
            diff = _sp.simplify(ea - eb)
            if diff == 0:
                return True
            if not diff.free_symbols:
                return abs(complex(diff.evalf())) <= tol
            return False
        except Exception:
            try:
                return abs(complex(a) - complex(b)) <= tol
            except Exception:
                return a == b
    sys.addaudithook(audit)
    return code, equiv
_code, _equiv = _magnesium_boot()
del _magnesium_boot
_ns = {"__name__": "__main__", "equiv": _equiv}
del _equiv
exec(compile(_code, "<compute>", "exec"), _ns)
"#;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComputeRequest {
    #[schemars(
        description = "Short Python 3 snippet (max 16 KiB) for deterministic verification; equiv(a, b) is preloaded. Print results to stdout."
    )]
    pub(crate) code: String,
}

#[derive(Clone, Debug)]
struct PythonEnv {
    real_exec: PathBuf,
    roots: Vec<PathBuf>,
    libraries: Vec<String>,
}

#[derive(Deserialize)]
struct ProbeOutput {
    real_exec: String,
    roots: Vec<String>,
    libraries: Vec<String>,
}

struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn new() -> io::Result<Self> {
        let suffix = os_random_hex(16)?;
        let raw = env::temp_dir().join(format!("magnesium-compute-{suffix}"));
        create_private_dir_all(&raw)?;
        let path = fs::canonicalize(&raw).unwrap_or(raw);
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

static DISCOVERED_PYTHON: OnceLock<Result<PythonEnv, String>> = OnceLock::new();

pub(crate) fn available_libraries() -> Vec<String> {
    resolve_python()
        .map(|env| env.libraries)
        .unwrap_or_default()
}

fn resolve_python() -> Result<PythonEnv, String> {
    if let Some(override_path) = env::var_os(PYTHON_ENV_OVERRIDE) {
        let path = PathBuf::from(&override_path);
        if !path.is_file() {
            return Err(format!(
                "compute: {PYTHON_ENV_OVERRIDE} points to missing binary {}",
                path.display()
            ));
        }
        return probe_python(&path).ok_or_else(|| {
            format!(
                "compute: {PYTHON_ENV_OVERRIDE} ({}) failed to start",
                path.display()
            )
        });
    }
    DISCOVERED_PYTHON.get_or_init(discover_best_python).clone()
}

fn candidate_pythons() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |path: PathBuf| {
        if !path.is_file() {
            return;
        }
        let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if seen.insert(canonical.clone()) {
            candidates.push(canonical);
        }
    };
    if let Ok(global) = GlobalPaths::resolve() {
        push(global.compute_venv_python());
    }
    #[cfg(unix)]
    for preferred in [
        "/usr/local/bin/python3",
        "/opt/homebrew/bin/python3",
        "/usr/bin/python3",
    ] {
        push(PathBuf::from(preferred));
    }
    let names: &[&str] = if cfg!(windows) {
        &["python3.exe", "python.exe"]
    } else {
        &["python3"]
    };
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            for name in names {
                push(dir.join(name));
            }
        }
    }
    candidates
}

fn discover_best_python() -> Result<PythonEnv, String> {
    let mut best: Option<(usize, PythonEnv)> = None;
    for candidate in candidate_pythons() {
        let Some(probed) = probe_python(&candidate) else {
            continue;
        };
        let score = probed.libraries.len();
        if score == MATH_LIBS.len() {
            return Ok(probed);
        }
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, probed));
        }
    }
    best.map(|(_, env)| env)
        .ok_or_else(|| "compute: python3 is not available".to_owned())
}

fn probe_python(candidate: &Path) -> Option<PythonEnv> {
    let mut child = Command::new(candidate)
        .args(["-I", "-B", "-c", PROBE])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait().ok()? {
            Some(status) => break status,
            None if started.elapsed() >= PROBE_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    };
    if !status.success() {
        return None;
    }
    let mut stdout = String::new();
    child.stdout.take()?.read_to_string(&mut stdout).ok()?;
    let parsed: ProbeOutput = serde_json::from_str(stdout.trim()).ok()?;
    let real_exec = fs::canonicalize(&parsed.real_exec).unwrap_or_else(|_| candidate.to_path_buf());
    let mut root_set = BTreeSet::new();
    for root in parsed.roots {
        let path = PathBuf::from(root);
        if path.exists() {
            root_set.insert(fs::canonicalize(&path).unwrap_or(path));
        }
    }
    if let Some(parent) = real_exec.parent() {
        root_set.insert(parent.to_path_buf());
    }
    for container in [
        "/Library/Frameworks/Python.framework",
        "/opt/homebrew/Cellar",
        "/opt/homebrew/opt",
    ] {
        let container_path = Path::new(container);
        if container_path.exists()
            && (real_exec.starts_with(container_path)
                || root_set.iter().any(|r| r.starts_with(container_path)))
        {
            root_set.insert(
                fs::canonicalize(container_path).unwrap_or_else(|_| container_path.to_path_buf()),
            );
        }
    }
    Some(PythonEnv {
        real_exec,
        roots: root_set.into_iter().collect(),
        libraries: parsed.libraries,
    })
}

#[cfg(target_os = "macos")]
fn sbpl_escape(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

#[cfg(target_os = "macos")]
fn macos_seatbelt_profile(python: &PythonEnv, scratch: &Path) -> String {
    let mut exec_roots = BTreeSet::new();
    exec_roots.insert(python.real_exec.clone());
    for root in &python.roots {
        exec_roots.insert(root.clone());
    }

    let system_exec = [
        "/usr/lib",
        "/System/Library",
        "/System/Cryptexes",
        "/System/Volumes/Preboot",
    ];
    let system_read = [
        "/usr/lib",
        "/System/Library",
        "/System/Cryptexes",
        "/System/Volumes/Preboot",
        "/private/var/db",
        "/usr/share/zoneinfo",
    ];

    let mut ancestors = BTreeSet::new();
    ancestors.insert(PathBuf::from("/"));
    for path in std::iter::once(scratch.to_path_buf())
        .chain(exec_roots.iter().cloned())
        .chain(system_read.iter().map(PathBuf::from))
        .chain(
            ["/private/etc/localtime", "/dev/null"]
                .iter()
                .map(PathBuf::from),
        )
    {
        for ancestor in path.ancestors() {
            ancestors.insert(ancestor.to_path_buf());
        }
    }

    let mut profile = String::from(
        "(version 1)\n(deny default)\n(allow process-info* (target self))\n(allow sysctl-read)\n",
    );
    profile.push_str("(allow process-exec\n");
    profile.push_str(&format!(
        "  (literal \"{}\")\n",
        sbpl_escape(&python.real_exec)
    ));
    for root in &python.roots {
        profile.push_str(&format!("  (subpath \"{}\")\n", sbpl_escape(root)));
    }
    profile.push_str(")\n(allow file-map-executable\n");
    for root in &python.roots {
        profile.push_str(&format!("  (subpath \"{}\")\n", sbpl_escape(root)));
    }
    for dir in system_exec {
        profile.push_str(&format!("  (subpath \"{dir}\")\n"));
    }
    profile.push_str(")\n(allow file-read-metadata\n");
    for ancestor in &ancestors {
        profile.push_str(&format!("  (literal \"{}\")\n", sbpl_escape(ancestor)));
    }
    profile.push_str(&format!("  (subpath \"{}\")\n", sbpl_escape(scratch)));
    for root in &python.roots {
        profile.push_str(&format!("  (subpath \"{}\")\n", sbpl_escape(root)));
    }
    for dir in system_read {
        profile.push_str(&format!("  (subpath \"{dir}\")\n"));
    }
    profile.push_str(")\n(allow file-read*\n  (literal \"/\")\n");
    profile.push_str(&format!("  (subpath \"{}\")\n", sbpl_escape(scratch)));
    for root in &python.roots {
        profile.push_str(&format!("  (subpath \"{}\")\n", sbpl_escape(root)));
    }
    for dir in system_read {
        profile.push_str(&format!("  (subpath \"{dir}\")\n"));
    }
    profile.push_str(
        "  (literal \"/dev/null\")\n  (literal \"/dev/urandom\")\n  (literal \"/dev/random\")\n  (literal \"/private/etc/localtime\")\n  (literal \"/etc/localtime\")\n)\n",
    );
    profile.push_str(&format!(
        "(allow file-write*\n  (subpath \"{}\")\n  (literal \"/dev/null\")\n)\n",
        sbpl_escape(scratch)
    ));
    profile
}

#[cfg(target_os = "macos")]
fn sandboxed_command(python: &PythonEnv, scratch: &Path) -> Result<Command, String> {
    let sandbox_exec = Path::new("/usr/bin/sandbox-exec");
    if !sandbox_exec.is_file() {
        return Err("compute: macOS /usr/bin/sandbox-exec is required for isolation".into());
    }
    let profile = macos_seatbelt_profile(python, scratch);
    let mut command = Command::new(sandbox_exec);
    command.args(["-p", &profile]).arg(&python.real_exec);
    Ok(command)
}

#[cfg(target_os = "linux")]
fn find_bwrap() -> Option<PathBuf> {
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join("bwrap");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let fallback = PathBuf::from("/usr/bin/bwrap");
    fallback.is_file().then_some(fallback)
}

#[cfg(target_os = "linux")]
fn sandboxed_command(python: &PythonEnv, scratch: &Path) -> Result<Command, String> {
    let bwrap = find_bwrap().ok_or_else(|| {
        "compute: bubblewrap (bwrap) is required for OS isolation on Linux".to_owned()
    })?;
    let mut command = Command::new(bwrap);
    command.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
    ]);
    let mut ro_binds = BTreeSet::new();
    for dir in ["/usr", "/lib", "/lib64", "/etc/localtime"] {
        let path = Path::new(dir);
        if path.exists() {
            ro_binds.insert(path.to_path_buf());
        }
    }
    for root in &python.roots {
        if root.exists() {
            ro_binds.insert(root.clone());
        }
    }
    for bind in ro_binds {
        command.arg("--ro-bind").arg(&bind).arg(&bind);
    }
    command
        .arg("--bind")
        .arg(scratch)
        .arg(scratch)
        .arg("--chdir")
        .arg(scratch)
        .arg("--")
        .arg(&python.real_exec);
    Ok(command)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn sandboxed_command(_python: &PythonEnv, _scratch: &Path) -> Result<Command, String> {
    Err("compute: OS sandbox isolation is supported only on macOS and Linux".into())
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

pub(crate) fn handle_in(cwd: &Path, request: ComputeRequest) -> Result<Value, String> {
    let mut result = run_with_timeout(request, TIMEOUT)?;
    if result["ok"] == true
        && let Ok(Some(workspace)) = Workspace::discover(cwd)
    {
        let receipt = format!(
            "cmp_{}",
            os_random_hex(8).map_err(|e| format!("compute: receipt entropy failed: {e}"))?
        );
        let now_ms = crate::learner::store::now_ms();
        crate::record::store::record_compute_receipt(&workspace, &receipt, now_ms)?;
        result["receipt"] = Value::String(receipt);
    }
    Ok(result)
}

#[cfg(test)]
pub(crate) fn handle(request: ComputeRequest) -> Result<Value, String> {
    run_with_timeout(request, TIMEOUT)
}

pub(crate) fn run_harness(code: String) -> Result<Value, String> {
    run_code(code, TIMEOUT)
}

fn run_with_timeout(request: ComputeRequest, timeout: Duration) -> Result<Value, String> {
    if request.code.trim().is_empty() {
        return Err("compute: code must not be empty".into());
    }
    if request.code.len() > MAX_CODE_BYTES {
        return Err(format!("compute: code exceeds {MAX_CODE_BYTES} bytes"));
    }
    run_code(request.code, timeout)
}

fn run_code(code: String, timeout: Duration) -> Result<Value, String> {
    let python = resolve_python()?;
    let scratch = ScratchDir::new().map_err(|e| format!("compute: scratch dir failed: {e}"))?;
    let mut command = sandboxed_command(&python, scratch.path())?;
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
        .map_err(|e| format!("compute: could not start sandboxed python3: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let code = code.into_bytes();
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
        "libraries": python.libraries,
    }))
}

#[cfg(test)]
mod tests;
