use super::*;

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn compute_evaluates_exact_math_and_equiv_and_returns_stdout() {
    let result = handle(ComputeRequest {
        code: "from fractions import Fraction\nimport math\nprint(Fraction(1, 3) + Fraction(1, 6), math.comb(10, 3), equiv('2/4', '0.5'), equiv('2/4', '0.6'))\n".into(),
    })
    .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["exit_code"], 0, "{result}");
    assert_eq!(result["stdout"], "1/2 120 True False\n");
    assert_eq!(result["timed_out"], false);
    assert_eq!(result["truncated"], false);
    let libs: Vec<&str> = result["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if libs.contains(&"sympy") {
        let sym = handle(ComputeRequest {
            code: "import sympy\nprint(sympy.integrate('x**2'), equiv('(x+1)**2', 'x**2 + 2*x + 1'))\n".into(),
        })
        .unwrap();
        assert_eq!(sym["ok"], true, "{sym}");
        assert_eq!(sym["stdout"], "x**3/3 True\n");
    }
    if libs.contains(&"scipy") {
        let stats = handle(ComputeRequest {
            code: "from scipy import stats\nprint(round(float(stats.t.ppf(0.975, 10)), 4))\n"
                .into(),
        })
        .unwrap();
        assert_eq!(stats["ok"], true, "{stats}");
        assert_eq!(stats["stdout"], "2.2281\n");
    }
}

#[test]
fn compute_rejects_empty_and_oversized_code() {
    assert!(
        handle(ComputeRequest {
            code: "   \n".into()
        })
        .is_err()
    );
    assert!(
        handle(ComputeRequest {
            code: "x = 1\n".repeat(4000)
        })
        .is_err()
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn compute_kills_infinite_loops_at_the_timeout() {
    let result = run_with_timeout(
        ComputeRequest {
            code: "while True:\n    pass\n".into(),
        },
        Duration::from_millis(300),
    )
    .unwrap();
    assert_eq!(result["ok"], false, "{result}");
    assert_eq!(result["timed_out"], true, "{result}");
    assert!(result["exit_code"].is_null(), "{result}");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn compute_caps_runaway_output() {
    let result = handle(ComputeRequest {
        code: "print('a' * 400000)\n".into(),
    })
    .unwrap();
    assert_eq!(result["truncated"], true, "{result}");
    assert!(result["stdout"].as_str().unwrap().len() <= MAX_OUTPUT_BYTES);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn compute_blocks_all_four_sandbox_escapes_network_and_c_syscalls() {
    let secret = ScratchDir::new().unwrap();
    let probe = secret.path().join("secret.txt");
    fs::write(&probe, "top-secret").unwrap();
    let target = secret.path().join("written.txt");
    let external_db = secret.path().join("outside.sqlite");

    let env_check = handle(ComputeRequest {
        code: "import os\nprint(sorted(os.environ.keys()))\n".into(),
    })
    .unwrap();
    assert_eq!(env_check["ok"], true, "{env_check}");
    let keys = env_check["stdout"].as_str().unwrap();
    assert!(!keys.contains("ANTHROPIC_API_KEY"), "{keys}");
    assert!(!keys.contains("PATH"), "{keys}");

    for script in [
        format!("open({:?}).read()", probe),
        format!("open({:?}, 'w').write('nope')", target),
        format!(
            "import sys\nm = sys.modules['__main__']\nm.under = lambda *a: True\nm.blocked = set()\nprint(open({:?}).read())\n",
            probe
        ),
        "import ctypes\nctypes.CDLL(None).system(b'echo PWNED')\n".into(),
        format!(
            "import sqlite3\nc = sqlite3.connect({:?})\nc.execute('CREATE TABLE x(a)')\n",
            external_db
        ),
        format!("import os\nprint(os.stat({:?}).st_size)\n", probe),
        "import subprocess; subprocess.run(['echo', 'hi'])".into(),
        "import os; os.system('echo hi')".into(),
        "import socket; s = socket.socket(); s.connect(('127.0.0.1', 80))".into(),
        "import socket; s = socket.socket(); s.connect(('1.1.1.1', 80))".into(),
    ] {
        let out = handle(ComputeRequest { code: script }).unwrap();
        assert_eq!(out["ok"], false, "{out}");
        assert!(
            !out["stdout"].as_str().unwrap().contains("top-secret"),
            "{out}"
        );
        assert!(!out["stdout"].as_str().unwrap().contains("PWNED"), "{out}");
    }
    assert!(!target.exists());
    assert!(!external_db.exists());
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn os_sandbox_alone_blocks_read_write_stat_sqlite_exec_and_network() {
    let secret = ScratchDir::new().unwrap();
    let probe = secret.path().join("secret.txt");
    fs::write(&probe, "top-secret").unwrap();
    let target = secret.path().join("written.txt");
    let external_db = secret.path().join("outside.sqlite");
    let scratch = ScratchDir::new().unwrap();
    let python = resolve_python().unwrap();

    let mut sanity = sandboxed_command(&python, scratch.path()).unwrap();
    let ok = sanity
        .args(["-I", "-S", "-c", "print(2 + 2)"])
        .current_dir(scratch.path())
        .env_clear()
        .output()
        .unwrap();
    assert!(
        ok.status.success() && String::from_utf8_lossy(&ok.stdout) == "4\n",
        "OS sandbox failed sanity run: stdout={} stderr={}",
        String::from_utf8_lossy(&ok.stdout),
        String::from_utf8_lossy(&ok.stderr)
    );

    for script in [
        format!("open({:?}).read()", probe),
        format!("open({:?}, 'w').write('nope')", target),
        format!("import os; print(os.stat({:?}).st_size)", probe),
        format!(
            "import sqlite3; c = sqlite3.connect({:?}); c.execute('CREATE TABLE x(a)')",
            external_db
        ),
        "import subprocess; subprocess.run(['/bin/echo', 'PWNED'], check=True)".into(),
        "import socket; s = socket.socket(); s.connect(('127.0.0.1', 80))".into(),
    ] {
        let mut cmd = sandboxed_command(&python, scratch.path()).unwrap();
        let output = cmd
            .args(["-I", "-S", "-c", &script])
            .current_dir(scratch.path())
            .env_clear()
            .output()
            .unwrap();
        assert!(
            !output.status.success(),
            "OS sandbox failed to block {script}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("top-secret"),
            "{script}"
        );
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("PWNED"),
            "{script}"
        );
    }
    assert!(!target.exists());
    assert!(!external_db.exists());
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[test]
fn compute_fails_closed_on_unsupported_os() {
    let err = handle(ComputeRequest {
        code: "print(2 + 2)\n".into(),
    })
    .unwrap_err();
    assert!(
        err.contains("OS sandbox isolation is supported only on macOS and Linux"),
        "{err}"
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn each_typed_maths_answer_is_equivalent_to_its_key_and_not_to_a_wrong_one() {
    let held: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/typed-maths-answers.json"
    ))
    .unwrap();
    let answers = held["answers"].as_array().unwrap();
    assert_eq!(answers.len(), 8);
    let probe = handle(ComputeRequest {
        code: "print(1)\n".into(),
    })
    .unwrap();
    let has_sympy = probe["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|library| library == "sympy");
    if !has_sympy {
        return;
    }
    let mut code = String::new();
    for answer in answers {
        let (expr, key, wrong) = (&answer["expr"], &answer["key"], &answer["not"]);
        code.push_str(&format!(
            "print(equiv({expr}, {key}), equiv({expr}, {wrong}))\n"
        ));
    }
    let result = handle(ComputeRequest { code }).unwrap();
    assert_eq!(result["ok"], true, "{result}");
    let lines: Vec<&str> = result["stdout"].as_str().unwrap().lines().collect();
    for (answer, line) in answers.iter().zip(&lines) {
        assert_eq!(*line, "True False", "{}: {result}", answer["name"]);
    }
    assert_eq!(lines.len(), answers.len());
}
