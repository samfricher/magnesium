use super::*;

fn ran(code: &str) -> Value {
    handle(ComputeRequest { code: code.into() }).unwrap()
}

#[test]
fn it_prints_exact_results_and_tells_each_right_typed_answer_from_a_wrong_one() {
    let result = ran(
        "from fractions import Fraction\nprint(Fraction(1, 3) + Fraction(1, 6), equiv('1/2', '0.5'), equiv(1, 2))",
    );
    assert_eq!(result["stdout"], "1/2 True False\n", "{result}");
    assert_eq!(result["ok"], true, "{result}");
    let cases = [
        ("1/(1 + 1/x)", "x/(x + 1)", "x/(x - 1)"),
        (
            "Sum((x_i - xbar)**2, (i, 1, n))",
            "Sum(x_i**2 - 2*x_i*xbar + xbar**2, (i, 1, n))",
            "Sum((x_i + xbar)**2, (i, 1, n))",
        ),
        ("Integral(x*E**(-2*x), (x, 0, oo))", "1/4", "1/2"),
        (
            "(xbar - mu)/(sigma/sqrt(n))",
            "sqrt(n)*(xbar - mu)/sigma",
            "(xbar - mu)/(sigma*sqrt(n))",
        ),
        ("0.0228", "228/10000", "0.228"),
        ("2e-12", "2/10**12", "0"),
        ("2e-12", "2/10**12", "3e-12"),
        ("0.1 + 0.2 - 0.3", "0", "1e-12"),
        ("x + 0.1 + 0.2", "x + 0.3", "x + 0.4"),
        (
            "1.0",
            "sin(t)**2 + cos(t)**2 + 1e-12",
            "sin(t)**2 + cos(t)**2 + 1",
        ),
        ("oo", "oo", "-oo"),
    ];
    let asked = cases.map(|(typed, key, wrong)| {
        format!(
            "print({typed:?}, equiv({typed:?}, {key:?}), equiv({typed:?}, {wrong:?}), sep=' | ')\n"
        )
    });
    let told = cases.map(|(typed, ..)| format!("{typed} | True | False\n"));
    let result = ran(&asked.concat());
    assert_eq!(result["stdout"], told.concat(), "{result}");
    let result = ran("print(equiv(0.0228, 0.023, 0.001))\n\
         for not_a_value in ['Eq(x, 2)', 'x == 2', '[1, 2]']:\n    \
             try: print(equiv(not_a_value, not_a_value))\n    \
             except TypeError as told: print('side by side' in str(told))\n\
         equiv('[1, 2]', '[1, 2]')");
    assert_eq!(result["stdout"], "True\nTrue\nTrue\nTrue\n", "{result}");
    assert!(
        result["stderr"].as_str().unwrap().contains("side by side"),
        "{result}"
    );
}

#[test]
fn a_snippet_that_runs_on_or_floods_is_stopped_and_an_oversized_one_never_starts() {
    let result = run("while True: pass".into(), Duration::from_millis(300)).unwrap();
    assert_eq!(result["timed_out"], true, "{result}");
    assert_eq!(result["ok"], false, "{result}");
    let result = ran("import os\nos.kill(os.getpid(), 9)");
    assert_eq!(result["ok"], false, "{result}");
    assert!(
        result["stderr"].as_str().unwrap().contains("ended early"),
        "{result}"
    );
    let result = ran("print('a' * 400000)");
    assert_eq!(result["truncated"], true, "{result}");
    assert_eq!(result["ok"], false, "{result}");
    assert_eq!(result["stdout"].as_str().unwrap().len(), MAX_OUTPUT_BYTES);
    for refused in ["  \n".to_owned(), "x = 1\n".repeat(4000)] {
        assert!(handle(ComputeRequest { code: refused }).is_err());
    }
}

#[test]
fn a_snippet_cannot_read_or_change_the_learners_files_start_a_program_or_use_the_network() {
    let outside = ScratchDir::new().unwrap();
    let secret = outside.0.join("secret.txt");
    let written = outside.0.join("written");
    fs::write(&secret, "top-secret").unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let unhooked = "import ctypes\nlibc = ctypes.CDLL(None)\n";
    let escapes = [
        format!("print(open({secret:?}).read())"),
        format!("import os\nprint(os.stat({secret:?}))"),
        format!("import os\nprint(os.listdir({:?}))", outside.0),
        format!("open({written:?}, 'w')"),
        format!("import os\nos.remove({secret:?})"),
        format!("import sqlite3\nsqlite3.connect({written:?}).execute('CREATE TABLE x(a)')"),
        "import subprocess\nsubprocess.run(['/bin/echo', 'escaped'], check=True)".to_owned(),
        "import os\nassert os.system('echo escaped') == 0".to_owned(),
        format!("import socket\nsocket.create_connection(('127.0.0.1', {port}))"),
        format!("{unhooked}assert libc.open({:?}.encode(), 0) >= 0", secret),
    ];
    for code in escapes {
        let result = ran(&code);
        assert_eq!(result["ok"], false, "{code}: {result}");
        assert_eq!(result["stdout"], "", "{code}: {result}");
    }
    let result = ran(&format!(
        "{unhooked}find = libc.dlsym\nfind.restype = ctypes.c_void_p\nfind.argtypes = [ctypes.c_void_p, ctypes.c_char_p]\n\
         started = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_char_p)(find({}, b'system'))(b'echo escaped > {}')\nprint(started != 0)",
        if cfg!(target_os = "macos") { -2 } else { 0 },
        written.display()
    ));
    assert_eq!(result["stdout"], "True\n", "{result}");
    assert!(!written.exists() && secret.exists());
    let names = ran("import os\nprint(sorted(os.environ))");
    assert!(
        !names["stdout"].as_str().unwrap().contains("PATH"),
        "{names}"
    );
}
