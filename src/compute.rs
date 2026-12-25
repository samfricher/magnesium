use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::OnceLock;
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
const PYTHON_ENV_OVERRIDE: &str = "MAGNESIUM_COMPUTE_PYTHON";
const MATH_LIBS: usize = 4;
const ONE_THREAD_EACH: [&str; 4] = [
    "OPENBLAS_NUM_THREADS",
    "OMP_NUM_THREADS",
    "MKL_NUM_THREADS",
    "VECLIB_MAXIMUM_THREADS",
];

const PROBE: &str = r#"import importlib.util, json, os, sys
roots = (sys.prefix, sys.base_prefix, sys.exec_prefix, sys.base_exec_prefix, *sys.path)
print(json.dumps({
    "real_exec": os.path.realpath(sys.executable),
    "roots": [os.path.realpath(p) for p in roots if p and os.path.exists(p)],
    "libraries": [name for name in ("sympy", "mpmath", "numpy", "scipy") if importlib.util.find_spec(name)],
}))
"#;

const BOOTSTRAP: &str = r#"def _magnesium_boot():
    import resource, sys
    resource.setrlimit(resource.RLIMIT_CPU, (60, 60))
    resource.setrlimit(resource.RLIMIT_FSIZE, (1048576, 1048576))
    code = sys.stdin.read()
    sys.stdin.close()
    starts_a_process = ("subprocess.", "os.system", "os.exec", "os.fork", "os.posix_spawn", "os.spawn", "pty.")
    c_names = {"system", "popen", "fork", "vfork", "posix_spawn", "posix_spawnp", "execv", "execve", "execvp"}
    def audit(event, args):
        if event.startswith(starts_a_process) or (event == "ctypes.dlsym" and args[1] in c_names):
            raise PermissionError(f"blocked in compute: {event}")
    def equiv(a, b, tol=None):
        def near(gap, size):
            return gap <= (max(1e-15, 1e-9 * min(1, size())) if tol is None else tol)
        def turned(x):
            return x.reversed if x.func in (sympy.Lt, sympy.Le) else x
        def read(v):
            if isinstance(v, (list, tuple)):
                return [read(part) for part in v]
            if isinstance(v, str) and ("==" in v or "!=" in v):
                left, sign, right = re.split("(==|!=)", v)
                return (sympy.Eq if sign == "==" else sympy.Ne)(*map(sympy.sympify, (left, right)), evaluate=False)
            return sympy.sympify(v)
        def same(x, y):
            x, y = (v.tolist() if hasattr(v, "tolist") else v for v in (x, y))
            lists = [isinstance(v, (list, tuple, sympy.Tuple)) for v in (x, y)]
            if any(lists):
                return all(lists) and len(x) == len(y) and all(map(same, x, y))
            if x == y:
                return not sympy.sympify(x).has(sympy.nan, sympy.zoo)
            if isinstance(x, sympy.core.relational.Relational) and isinstance(y, sympy.core.relational.Relational):
                x, y = turned(x), turned(y)
                if x.func != y.func:
                    return False
                if same(x.lhs, y.lhs) and same(x.rhs, y.rhs):
                    return True
                if x.func in (sympy.Eq, sympy.Ne) and same(x.lhs, y.rhs) and same(x.rhs, y.lhs):
                    return True
                ratio = sympy.simplify((x.lhs - x.rhs) / (y.lhs - y.rhs))
                if x.func in (sympy.Gt, sympy.Ge):
                    return bool(ratio.is_positive)
                return bool(ratio.is_number and ratio.is_nonzero)
            diff = sympy.simplify(x - y)
            if diff == 0:
                return True
            if diff.free_symbols:
                return False
            size = lambda: 1 if x.free_symbols or y.free_symbols else max(abs(complex(v.evalf())) for v in (x, y))
            return near(abs(complex(diff.evalf())), size)
        try:
            import re, sympy
            return same(read(a), read(b))
        except Exception:
            try:
                a, b = complex(a), complex(b)
                return near(abs(a - b), lambda: max(abs(a), abs(b)))
            except Exception:
                return a == b
    sys.addaudithook(audit)
    return code, equiv
_code, _equiv = _magnesium_boot()
exec(compile(_code, "<compute>", "exec"), {"__name__": "__main__", "equiv": _equiv})
"#;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComputeRequest {
    #[schemars(
        description = "Short Python 3 snippet (max 16 KiB) for deterministic verification; equiv(a, b) is preloaded. Print results to stdout."
    )]
    pub(crate) code: String,
}

#[derive(Clone, Deserialize)]
struct Python {
    real_exec: PathBuf,
    roots: BTreeSet<PathBuf>,
    libraries: Vec<String>,
}

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> io::Result<Self> {
        let path = env::temp_dir().join(format!("magnesium-compute-{}", os_random_hex(16)?));
        create_private_dir_all(&path)?;
        Ok(Self(fs::canonicalize(&path)?))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn available_libraries() -> Vec<String> {
    python().map(|python| python.libraries).unwrap_or_default()
}

fn python() -> Result<Python, String> {
    static DISCOVERED: OnceLock<Option<Python>> = OnceLock::new();
    if let Some(path) = env::var_os(PYTHON_ENV_OVERRIDE) {
        let failed = || format!("compute: {PYTHON_ENV_OVERRIDE} ({path:?}) failed to start");
        return probe(Path::new(&path)).ok_or_else(failed);
    }
    DISCOVERED
        .get_or_init(discover)
        .clone()
        .ok_or_else(|| "compute: python3 is not available".to_owned())
}

fn discover() -> Option<Python> {
    let known = [
        "/usr/local/bin/python3",
        "/opt/homebrew/bin/python3",
        "/usr/bin/python3",
    ];
    let on_path = env::var_os("PATH").unwrap_or_default();
    let candidates = known
        .map(PathBuf::from)
        .into_iter()
        .chain(env::split_paths(&on_path).map(|folder| folder.join("python3")));
    let mut tried = BTreeSet::new();
    let mut best: Option<Python> = None;
    for candidate in candidates.filter_map(|path| fs::canonicalize(path).ok()) {
        let most = best.as_ref().map_or(0, |best| best.libraries.len());
        if most == MATH_LIBS {
            break;
        }
        if tried.insert(candidate.clone())
            && let Some(found) = probe(&candidate)
            && (best.is_none() || found.libraries.len() > most)
        {
            best = Some(found);
        }
    }
    best
}

fn probe(candidate: &Path) -> Option<Python> {
    let mut child = Command::new(candidate)
        .args(["-I", "-B", "-c", PROBE])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    wait(&mut child, TIMEOUT, || false).filter(ExitStatus::success)?;
    let mut python: Python = serde_json::from_reader(child.stdout.take()?).ok()?;
    python
        .roots
        .extend(python.real_exec.parent().map(Path::to_path_buf));
    for shared in [
        "/Library/Frameworks/Python.framework",
        "/opt/homebrew/Cellar",
        "/opt/homebrew/opt",
    ] {
        if python.roots.iter().any(|root| root.starts_with(shared)) {
            python.roots.insert(PathBuf::from(shared));
        }
    }
    Some(python)
}

fn wait(child: &mut Child, limit: Duration, stop: impl Fn() -> bool) -> Option<ExitStatus> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if started.elapsed() < limit && !stop() => {
                thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn sandboxed(python: &Python, scratch: &Path) -> Result<Command, String> {
    const LIBRARIES: [&str; 4] = [
        "/usr/lib",
        "/System/Library",
        "/System/Cryptexes",
        "/System/Volumes/Preboot",
    ];
    const DATA: [&str; 2] = ["/private/var/db", "/usr/share/zoneinfo"];
    const FILES: [&str; 5] = [
        "/dev/null",
        "/dev/urandom",
        "/dev/random",
        "/private/etc/localtime",
        "/etc/localtime",
    ];
    let rules = |kind: &str, paths: &[&Path]| -> String {
        let rule = |path: &&Path| {
            let path = path.to_string_lossy();
            let quoted = path.replace('\\', "\\\\").replace('"', "\\\"");
            format!(" ({kind} \"{quoted}\")")
        };
        paths.iter().map(rule).collect()
    };
    let roots: Vec<&Path> = python.roots.iter().map(PathBuf::as_path).collect();
    let libraries = [&roots[..], &LIBRARIES.map(Path::new)].concat();
    let readable = [&libraries[..], &DATA.map(Path::new), &[scratch]].concat();
    let files = FILES.map(Path::new);
    let ancestors: BTreeSet<&Path> = readable
        .iter()
        .chain(&files)
        .flat_map(|path| path.ancestors())
        .collect();
    let ancestors: Vec<&Path> = ancestors.into_iter().collect();
    let profile = [
        "(version 1) (deny default)".to_owned(),
        "(allow process-info* (target self)) (allow sysctl-read)".to_owned(),
        format!("(allow process-exec{})", rules("subpath", &roots)),
        format!(
            "(allow file-map-executable{})",
            rules("subpath", &libraries)
        ),
        format!("(allow file-read-metadata{})", rules("literal", &ancestors)),
        format!(
            "(allow file-read* (literal \"/\"){}{})",
            rules("literal", &files),
            rules("subpath", &readable)
        ),
        format!(
            "(allow file-write* (literal \"/dev/null\"){})",
            rules("subpath", &[scratch])
        ),
    ]
    .join("\n");
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command.args(["-p", &profile]).arg(&python.real_exec);
    Ok(command)
}

#[cfg(target_os = "linux")]
fn sandboxed(python: &Python, scratch: &Path) -> Result<Command, String> {
    let on_path = env::var_os("PATH").unwrap_or_default();
    let bwrap = env::split_paths(&on_path)
        .chain([PathBuf::from("/usr/bin")])
        .map(|folder| folder.join("bwrap"))
        .find(|path| path.is_file())
        .ok_or("compute: bubblewrap (bwrap) is required for OS isolation on Linux")?;
    let mut command = Command::new(bwrap);
    command
        .args(["--unshare-all", "--die-with-parent", "--new-session"])
        .args(["--proc", "/proc", "--dev", "/dev"]);
    let system = ["/usr", "/lib", "/lib64", "/etc/localtime"].map(PathBuf::from);
    let readable: BTreeSet<&PathBuf> = system.iter().chain(&python.roots).collect();
    for path in readable.into_iter().filter(|path| path.exists()) {
        command.arg("--ro-bind").arg(path).arg(path);
    }
    command
        .arg("--bind")
        .args([scratch, scratch])
        .arg("--chdir")
        .arg(scratch)
        .arg("--")
        .arg(&python.real_exec);
    Ok(command)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn sandboxed(_python: &Python, _scratch: &Path) -> Result<Command, String> {
    Err("compute: OS sandbox isolation is supported only on macOS and Linux".into())
}

fn drain(pipe: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe
            .take(MAX_DRAIN_BYTES as u64 + 1)
            .read_to_end(&mut bytes);
        bytes
    })
}

fn kept(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_OUTPUT_BYTES)]).into_owned()
}

pub(crate) fn handle(request: ComputeRequest) -> Result<Value, String> {
    if request.code.trim().is_empty() {
        return Err("compute: code must not be empty".into());
    }
    if request.code.len() > MAX_CODE_BYTES {
        return Err(format!("compute: code exceeds {MAX_CODE_BYTES} bytes"));
    }
    run(request.code, TIMEOUT)
}

fn run(code: String, limit: Duration) -> Result<Value, String> {
    let python = python()?;
    let scratch = ScratchDir::new().map_err(|e| format!("compute: scratch dir failed: {e}"))?;
    let mut child = sandboxed(&python, &scratch.0)?
        .args(["-I", "-B", "-c", BOOTSTRAP])
        .current_dir(&scratch.0)
        .env_clear()
        .envs(["HOME", "TMPDIR", "TEMP", "TMP"].map(|name| (name, &scratch.0)))
        .envs([("LC_ALL", "C.UTF-8"), ("LANG", "C.UTF-8")])
        .env("PYTHONHASHSEED", "0")
        .envs(ONE_THREAD_EACH.map(|name| (name, "1")))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("compute: could not start sandboxed python3: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("compute: missing stdin pipe")?;
    thread::spawn(move || stdin.write_all(code.as_bytes()));
    let stdout = drain(child.stdout.take().ok_or("compute: missing stdout pipe")?);
    let stderr = drain(child.stderr.take().ok_or("compute: missing stderr pipe")?);

    let cancellation = OperationCancellation::none();
    let status = wait(&mut child, limit, || cancellation.is_cancelled());
    let (stdout, stderr) = (
        stdout.join().unwrap_or_default(),
        stderr.join().unwrap_or_default(),
    );
    if cancellation.is_cancelled() {
        return Err("request_cancelled: compute was cancelled".into());
    }
    let longest = stdout.len().max(stderr.len());
    let flooded = longest > MAX_DRAIN_BYTES;
    let timed_out = status.is_none() && !flooded;
    let exit_code = status.filter(|_| !flooded).and_then(|status| status.code());
    let mut stderr = kept(&stderr);
    if stderr.trim().is_empty() {
        if timed_out {
            stderr = format!("timed out after {} seconds", limit.as_secs());
        } else if flooded {
            stderr = format!("output exceeded {MAX_DRAIN_BYTES} bytes");
        } else if let Some(status) = status.filter(|status| !status.success()) {
            stderr = format!("the snippet ended early and gave no reason ({status})");
        }
    }
    Ok(json!({
        "ok": exit_code == Some(0),
        "exit_code": exit_code,
        "stdout": kept(&stdout),
        "stderr": stderr,
        "timed_out": timed_out,
        "truncated": longest > MAX_OUTPUT_BYTES,
        "libraries": python.libraries,
    }))
}

#[cfg(all(test, not(windows)))]
mod tests;
