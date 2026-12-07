use super::*;

#[test]
fn compute_evaluates_exact_math_and_returns_stdout() {
    let result = handle(ComputeRequest {
        code: "from fractions import Fraction\nimport math\nprint(Fraction(1, 3) + Fraction(1, 6), math.comb(10, 3))\n".into(),
    })
    .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["exit_code"], 0, "{result}");
    assert_eq!(result["stdout"], "1/2 120\n");
    assert_eq!(result["timed_out"], false);
    assert_eq!(result["truncated"], false);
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

#[test]
fn compute_caps_runaway_output() {
    let result = handle(ComputeRequest {
        code: "print('a' * 400000)\n".into(),
    })
    .unwrap();
    assert_eq!(result["truncated"], true, "{result}");
    assert!(result["stdout"].as_str().unwrap().len() <= MAX_OUTPUT_BYTES);
}

#[test]
fn compute_strips_environment_and_blocks_workspace_reads_writes_shells_and_network() {
    let secret = ScratchDir::new().unwrap();
    let probe = secret.path().join("secret.txt");
    fs::write(&probe, "top-secret").unwrap();
    let target = secret.path().join("written.txt");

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
        "import subprocess; subprocess.run(['echo', 'hi'])".into(),
        "import os; os.system('echo hi')".into(),
        "import socket; s = socket.socket(); s.connect(('1.1.1.1', 80))".into(),
    ] {
        let out = handle(ComputeRequest { code: script }).unwrap();
        assert_eq!(out["ok"], false, "{out}");
        assert!(
            out["stderr"].as_str().unwrap().contains("PermissionError"),
            "{out}"
        );
    }
    assert!(!target.exists());
}
