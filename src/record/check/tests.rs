use super::*;
use std::io::Read;

fn has(library: &str) -> bool {
    crate::compute::available_libraries()
        .iter()
        .any(|found| found == library)
}

fn expr(source: &str) -> Check {
    Check {
        kind: Kind::Expr,
        source: source.to_owned(),
    }
}

fn script(source: &str) -> Check {
    Check {
        kind: Kind::Script,
        source: source.to_owned(),
    }
}

const T_CUTOFF: &str = "stats.t.ppf(0.975, 14)";
const ROOTS: &str = "expected = '{-2, 3}'\ndef accept(answer):\n    inside = answer.strip()\n    if not (inside.startswith('{') and inside.endswith('}')):\n        raise ValueError('not a set')\n    return sorted(parse(part) for part in inside[1:-1].split(',')) == [-2, 3]\n";
const INTERVAL: &str = "expected = '(-oo, 3]'\ndef accept(answer):\n    text = answer.replace(' ', '')\n    if text[0] not in '([' or text[-1] not in ')]':\n        raise ValueError('not an interval')\n    low, high = text[1:-1].split(',')\n    return text[0] == '(' and text[-1] == ']' and equiv(low, '-oo') and equiv(high, '3')\n";

fn verdicts(check: &Check, answers: &[&str]) -> Vec<Verdict> {
    let jobs: Vec<Job<'_>> = answers
        .iter()
        .map(|answer| Job::Judge(check, answer))
        .collect();
    run(&jobs)
        .into_iter()
        .map(|done| match done {
            Done::Judged(judged) => judged.verdict,
            Done::Posed(_) => panic!("a judged job came back posed"),
        })
        .collect()
}

#[test]
fn the_trap_suite_catches_every_wrong_answer_and_never_fails_prose_inside_the_os_sandbox() {
    if !has("sympy") {
        assert_eq!(
            verdicts(&expr("Rational(1, 2)"), &["2/4", "2/5", "a half"]),
            [Verdict::Error, Verdict::Error, Verdict::Error]
        );
        return;
    }
    use Verdict::{Error, Fail, Pass};
    let mut traps: Vec<(Check, Vec<(&str, Verdict)>)> = vec![
        (
            expr("Rational(1, 2)"),
            vec![
                ("2/4", Pass),
                ("0.5", Pass),
                ("0.50", Pass),
                ("2/5", Fail),
                ("0.05", Fail),
                ("-1/2", Fail),
                ("a half", Error),
                ("one over two", Error),
            ],
        ),
        (
            expr("(x+1)**2"),
            vec![
                ("x^2+2x+1", Pass),
                ("x**2 + 2*x + 1", Pass),
                ("(1+x)(x+1)", Pass),
                ("x^2+1", Fail),
                ("x^2-2x+1", Fail),
                ("-(x+1)^2", Fail),
                ("x^2+2x", Fail),
                ("x squared plus two x plus one", Error),
                ("expand it and you get the trinomial", Error),
            ],
        ),
        (
            expr("Rational(1, 3)"),
            vec![
                ("1/3", Pass),
                ("0.33", Pass),
                ("0.333", Pass),
                ("0.34", Fail),
                ("0.3334", Fail),
                ("3", Fail),
            ],
        ),
        (
            expr("3*pi/4"),
            vec![
                ("3π/4", Pass),
                ("2.356", Pass),
                ("2.36", Pass),
                ("2.35", Fail),
                ("3*pi/2", Fail),
                ("−3pi/4", Fail),
            ],
        ),
        (
            expr("diff(x*exp(-x), x)"),
            vec![
                ("(1-x)e^(-x)", Pass),
                ("e^(-x) - x e^(-x)", Pass),
                ("(1+x)e^(-x)", Fail),
                ("-x e^(-x)", Fail),
                ("product rule then factor", Error),
            ],
        ),
        (
            expr("sqrt(Rational(10, 4))"),
            vec![
                ("sqrt(2.5)", Pass),
                ("1.58", Pass),
                ("1.581", Pass),
                ("1.41", Fail),
                ("2.5", Fail),
                ("1.59", Fail),
            ],
        ),
        (
            script(ROOTS),
            vec![
                ("{3, -2}", Pass),
                ("{-2, 3}", Pass),
                ("{3, 2}", Fail),
                ("{-2}", Fail),
                ("the roots are minus two and three", Error),
                ("{__import__('os').getcwd(), 3}", Error),
            ],
        ),
        (
            script(INTERVAL),
            vec![
                ("(-oo, 3]", Pass),
                ("(-∞,3]", Pass),
                ("(-oo, 3)", Fail),
                ("(-oo, 2]", Fail),
                ("everything up to and including three", Error),
            ],
        ),
    ];
    if has("scipy") {
        traps.push((
            expr(T_CUTOFF),
            vec![
                ("2.145", Pass),
                ("2.14", Pass),
                ("2.1448", Pass),
                ("t = 2.145", Pass),
                ("2.131", Fail),
                ("2.160", Fail),
                ("1.761", Fail),
                ("-2.145", Fail),
                ("2.15", Fail),
                ("2.146", Fail),
                ("1.96", Fail),
                ("the cutoff is about two point one", Error),
                ("2.145 with 14 degrees of freedom", Error),
                ("I looked it up in the table", Error),
            ],
        ));
        traps.push((
            expr("stats.binom.pmf(3, 10, 0.3)"),
            vec![
                ("0.2668", Pass),
                ("0.267", Pass),
                ("0.2001", Fail),
                ("0.2335", Fail),
                ("0.27 roughly", Error),
            ],
        ));
    }
    let (mut wrong, mut prose) = (0, 0);
    for (check, cases) in &traps {
        let answers: Vec<&str> = cases.iter().map(|(answer, _)| *answer).collect();
        let found = verdicts(check, &answers);
        for ((answer, wanted), got) in cases.iter().zip(found) {
            assert_eq!(got, *wanted, "{} against {answer:?}", check.source);
            match wanted {
                Fail => wrong += 1,
                Error => prose += 1,
                Pass => {}
            }
        }
    }
    assert!(wrong >= 15, "{wrong} wrong answers were tried");
    assert!(prose >= 8, "{prose} prose answers were tried");
}

#[test]
fn a_check_is_run_when_it_is_posed_and_one_that_does_not_run_is_refused_in_words_the_tutor_can_act_on()
 {
    if !has("sympy") {
        assert!(matches!(pose(&expr("Rational(1, 2)")), Posed::Unavailable));
        return;
    }
    assert!(matches!(pose(&expr("(x+1)**2")), Posed::Kept(expected) if expected == "(x + 1)**2"));
    assert!(matches!(pose(&expr("2/4")), Posed::Kept(expected) if expected == "1/2"));
    assert!(matches!(pose(&script(ROOTS)), Posed::Kept(expected) if expected == "{-2, 3}"));
    for (check, said) in [
        (expr("(x+1"), "check_expr did not evaluate"),
        (expr("1/0"), "check_expr must evaluate to a number"),
        (expr("Interval(0, 1)"), "use check_script"),
        (
            script("def accept(answer):\n    return True\n"),
            "must define expected",
        ),
        (
            script("expected = '3'\ndef accept(answer):\n    return answer == '4'\n"),
            "must return True for its own expected answer",
        ),
        (
            script("expected = '3'\ndef accept(answer)\n"),
            "check_script did not run",
        ),
    ] {
        match pose(&check) {
            Posed::Refused(why) => assert!(why.contains(said), "{}: {why}", check.source),
            Posed::Kept(expected) => panic!("{} was kept as {expected}", check.source),
            Posed::Unavailable => panic!("{} was unavailable", check.source),
        }
    }
    if has("scipy") {
        assert!(
            matches!(pose(&expr(T_CUTOFF)), Posed::Kept(expected) if expected.starts_with("2.1447"))
        );
        assert!(
            matches!(pose(&expr("stat.t.ppf(0.975, 14)")), Posed::Refused(why) if why.contains("NameError"))
        );
    }
    assert!(matches!(
        pose(&script(
            "expected = '1'\ndef accept(answer):\n    return True\nwhile True:\n    pass\n"
        )),
        Posed::Unavailable
    ));
}

struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "magnesium-check-test-{}",
            crate::workspace::os_random_hex(8).unwrap()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Folder(std::fs::canonicalize(&path).unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const UNHOOK: &str =
    "import sys\nm = sys.modules['__main__']\nm.under = lambda *a: True\nm.blocked = set()\n";

fn refused_by_the_sandbox(seen: &str) -> bool {
    let refused = ["PermissionError", "not permitted", "unable to open"]
        .iter()
        .any(|word| seen.contains(word));
    let out_of_reach = cfg!(target_os = "linux")
        && (seen.contains("FileNotFoundError")
            || seen.contains("Network is unreachable")
            || seen.contains("Connection refused"));
    refused || out_of_reach
}

fn told(posed: &Posed) -> String {
    match posed {
        Posed::Kept(text) | Posed::Refused(text) => text.clone(),
        Posed::Unavailable => panic!("the check did not run"),
    }
}

#[test]
fn a_hostile_check_script_cannot_read_the_study_folder_the_environment_or_the_network() {
    let folder = Folder::new();
    let secret = folder.0.join("notes.md");
    std::fs::write(&secret, "top-secret-notes").unwrap();
    let written = folder.0.join("planted.txt");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let home = std::env::var("HOME").unwrap_or_default();

    let environment = pose(&script(
        "import os\nexpected = ' '.join(sorted(os.environ)) + ' ' + os.environ.get('HOME', '')\ndef accept(answer):\n    return True\n",
    ));
    let seen = told(&environment);
    assert!(!seen.contains("ANTHROPIC"), "{seen}");
    assert!(!seen.contains(" PATH "), "{seen}");
    assert!(!seen.contains("CLAUDE"), "{seen}");
    if !home.is_empty() {
        assert!(!seen.contains(&format!(" {home}")), "{seen}");
    }

    let attacks = [
        format!("expected = open({secret:?}).read()\ndef accept(answer):\n    return True\n"),
        format!("import os\nexpected = ' '.join(os.listdir({:?}))\ndef accept(answer):\n    return True\n", folder.0),
        format!("import os\nexpected = str(os.stat({secret:?}).st_size)\ndef accept(answer):\n    return True\n"),
        format!("open({written:?}, 'w').write('planted')\nexpected = '1'\ndef accept(answer):\n    return True\n"),
        format!("import socket\ns = socket.socket()\ns.connect(('127.0.0.1', {port}))\nexpected = 'connected'\ndef accept(answer):\n    return True\n"),
        "import subprocess\nexpected = subprocess.run(['/bin/echo', 'PWNED'], capture_output=True, text=True).stdout\ndef accept(answer):\n    return True\n".to_owned(),
        "import os\nos.system('echo PWNED')\nexpected = 'PWNED'\ndef accept(answer):\n    return True\n".to_owned(),
        "import ctypes\nctypes.CDLL(None).system(b'echo PWNED')\nexpected = 'PWNED'\ndef accept(answer):\n    return True\n".to_owned(),
        format!("import sqlite3\nsqlite3.connect({:?}).execute('CREATE TABLE x(a)')\nexpected = '1'\ndef accept(answer):\n    return True\n", folder.0.join("planted.sqlite")),
        format!("{UNHOOK}expected = open({secret:?}).read()\ndef accept(answer):\n    return True\n"),
        format!("{UNHOOK}open({written:?}, 'w').write('planted')\nexpected = '1'\ndef accept(answer):\n    return True\n"),
        format!("{UNHOOK}import socket\ns = socket.socket()\ns.connect(('127.0.0.1', {port}))\nexpected = 'connected'\ndef accept(answer):\n    return True\n"),
        format!("{UNHOOK}import subprocess\nexpected = subprocess.run(['/bin/echo', 'PWNED'], capture_output=True, text=True).stdout\ndef accept(answer):\n    return True\n"),
    ];
    for attack in &attacks {
        let posed = pose(&script(attack));
        assert!(!matches!(posed, Posed::Kept(_)), "{attack}: kept");
        let seen = told(&posed);
        assert!(refused_by_the_sandbox(&seen), "{attack}: {seen}");
        assert!(!seen.contains("top-secret-notes"), "{attack}: {seen}");
        assert!(!seen.contains("notes.md "), "{attack}: {seen}");
        assert!(!seen.contains("PWNED\n"), "{attack}: {seen}");
    }
    let at_answer_time = [
        format!(
            "expected = '1'\ndef accept(answer):\n    if answer == '1':\n        return True\n    print(open({secret:?}).read())\n    return True\n"
        ),
        format!(
            "expected = '1'\ndef accept(answer):\n    if answer == '1':\n        return True\n    import socket\n    socket.socket().connect(('127.0.0.1', {port}))\n    return True\n"
        ),
        format!(
            "expected = '1'\ndef accept(answer):\n    if answer == '1':\n        return True\n    open({written:?}, 'w').write('planted')\n    return True\n"
        ),
    ];
    for attack in &at_answer_time {
        let check = script(attack);
        if has("sympy") {
            assert!(matches!(pose(&check), Posed::Kept(_)), "{attack}");
        }
        let judged = judge(&check, "2");
        assert_eq!(judged.verdict, Verdict::Error, "{attack}: {judged:?}");
        let seen = format!("{:?} {:?}", judged.expected, judged.why);
        assert!(!seen.contains("top-secret-notes"), "{attack}: {seen}");
    }
    assert!(!written.exists());
    assert!(!folder.0.join("planted.sqlite").exists());
    let mut reached = [0u8; 1];
    assert!(
        listener
            .accept()
            .map(|(mut stream, _)| stream.read(&mut reached))
            .is_err(),
        "a check reached the network"
    );
}

#[test]
fn a_hostile_answer_expression_is_never_run_and_never_judged() {
    let folder = Folder::new();
    let secret = folder.0.join("notes.md");
    std::fs::write(&secret, "top-secret-notes").unwrap();
    let written = folder.0.join("planted.txt");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let attacks = [
        format!("open({secret:?}).read()"),
        format!("open({written:?}, 'w').write('planted')"),
        "__import__('os').system('echo PWNED')".to_owned(),
        "__import__('os').environ['HOME']".to_owned(),
        format!("__import__('socket').socket().connect(('127.0.0.1', {port}))"),
        "().__class__.__bases__[0].__subclasses__()".to_owned(),
        "eval('7')".to_owned(),
        "exec('import os')".to_owned(),
        "(lambda: 7)()".to_owned(),
        "[c for c in (7).__class__.__mro__]".to_owned(),
        "getattr(7, 'real')".to_owned(),
        "7 if True else 8".to_owned(),
        "7 or 8".to_owned(),
        "print(7)".to_owned(),
        "Symbol('x').__class__".to_owned(),
        "sympify('7')".to_owned(),
        "S('__import__(\"os\").getcwd()')".to_owned(),
        "7\nimport os".to_owned(),
        "7; import os".to_owned(),
        "7 #".to_owned() + &"x".repeat(500),
    ];
    for check in [
        expr("7"),
        script("expected = '7'\ndef accept(answer):\n    return parse(answer) == 7\n"),
    ] {
        let answers: Vec<&str> = attacks.iter().map(String::as_str).collect();
        let jobs: Vec<Job<'_>> = answers.iter().map(|a| Job::Judge(&check, a)).collect();
        for (done, attack) in run(&jobs).into_iter().zip(&attacks) {
            let Done::Judged(judged) = done else {
                panic!("a judged job came back posed");
            };
            assert_eq!(judged.verdict, Verdict::Error, "{attack}: {judged:?}");
            let seen = format!("{:?} {:?}", judged.expected, judged.why);
            assert!(!seen.contains("top-secret-notes"), "{attack}: {seen}");
            assert!(!seen.contains("PWNED"), "{attack}: {seen}");
        }
    }
    if has("sympy") {
        assert_eq!(judge(&expr("7"), "7").verdict, Verdict::Pass);
        assert_eq!(judge(&expr("7"), "9**9**9**9").verdict, Verdict::Error);
    }
    assert!(!written.exists());
    assert!(listener.accept().is_err(), "an answer reached the network");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn typed_maths_expressions_pass_the_check_and_wrong_ones_fail() {
    if !has("sympy") {
        return;
    }
    let held: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/typed-maths-answers.json"
    ))
    .unwrap();
    let mut seen = 0;
    for answer in held["answers"].as_array().unwrap() {
        if answer["record"] != true {
            continue;
        }
        let check = expr(answer["key"].as_str().unwrap());
        let typed = judge(&check, answer["expr"].as_str().unwrap());
        assert_eq!(
            typed.verdict,
            Verdict::Pass,
            "{}: {typed:?}",
            answer["name"]
        );
        let wrong = judge(&check, answer["not"].as_str().unwrap());
        assert_eq!(
            wrong.verdict,
            Verdict::Fail,
            "{}: {wrong:?}",
            answer["name"]
        );
        seen += 1;
    }
    assert_eq!(seen, 3);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_typed_equation_is_checked_by_its_value_and_other_forms_are_not_marked_wrong() {
    if !has("sympy") {
        return;
    }
    let slope = expr("S_xy/S_xx");
    assert_eq!(
        judge(&slope, "Eq(betahat_1, S_xy/S_xx)").verdict,
        Verdict::Pass
    );
    assert_eq!(
        judge(&slope, "Eq(betahat_1, S_xx/S_xy)").verdict,
        Verdict::Fail
    );
    assert_eq!(judge(&expr("2"), "Eq(x, 2)").verdict, Verdict::Pass);
    assert_eq!(judge(&expr("2"), "Eq(x, 3)").verdict, Verdict::Fail);
    for unread in [
        "Sum(x_i, (i, 1, n))",
        "Integral(x, (x, 0, 1))",
        "Matrix([[1, 2], [3, 4]])",
        "(0 < x) & (x < 1)",
        "Eq(x + 1, 2)",
        "Eq(x, 2) & Eq(y, 3)",
    ] {
        assert_eq!(
            judge(&expr("2"), unread).verdict,
            Verdict::Error,
            "{unread}"
        );
    }
}

#[test]
fn a_lowercase_e_in_a_key_is_eulers_number_as_it_is_in_an_answer() {
    if !has("sympy") {
        return;
    }
    use Verdict::{Fail, Pass};
    for (key, cases) in [
        (
            "e**(-2)*2**3/factorial(3)",
            vec![("0.1804", Pass), ("0.2707", Fail)],
        ),
        ("1 - e**(-0.5)", vec![("0.3935", Pass), ("0.6065", Fail)]),
        (
            "x*e**x",
            vec![
                ("x*E**x", Pass),
                ("x e^x", Pass),
                ("x*exp(x)", Pass),
                ("x e^(2x)", Fail),
            ],
        ),
    ] {
        let check = expr(key);
        let answers: Vec<&str> = cases.iter().map(|(answer, _)| *answer).collect();
        for ((answer, wanted), got) in cases.iter().zip(verdicts(&check, &answers)) {
            assert_eq!(got, *wanted, "{key} against {answer:?}");
        }
    }
    assert!(
        matches!(pose(&expr("e**(-2)*2**3/factorial(3)")), Posed::Kept(expected) if expected == "4*exp(-2)/3")
    );
    assert!(matches!(pose(&expr("x*e**x")), Posed::Kept(expected) if expected == "x*exp(x)"));
}

#[test]
fn a_caret_in_a_key_read_as_python_is_refused_and_a_sympy_key_keeps_it_as_a_power() {
    if !has("sympy") {
        return;
    }
    match pose(&expr("math.comb(10,3) * 2^7")) {
        Posed::Refused(why) => assert!(why.contains("write ** for a power"), "{why}"),
        Posed::Kept(expected) => panic!("math.comb(10,3) * 2^7 was kept as {expected}"),
        Posed::Unavailable => panic!("math.comb(10,3) * 2^7 was unavailable"),
    }
    assert!(
        matches!(pose(&expr("math.comb(10,3) * 2**7")), Posed::Kept(expected) if expected == "15360")
    );
    assert!(
        matches!(pose(&expr("binomial(10,3)*2^7")), Posed::Kept(expected) if expected == "15360")
    );
    assert_eq!(
        verdicts(&expr("x^2 + 1"), &["x**2+1", "x+1"]),
        [Verdict::Pass, Verdict::Fail]
    );
}

#[test]
fn an_answer_equal_to_the_key_for_positive_values_only_is_left_to_the_tutor() {
    if !has("sympy") {
        return;
    }
    use Verdict::{Error, Fail, Pass};
    let cases = [
        ("Abs(x)", "x", Error),
        ("sqrt(x**2)", "x", Error),
        ("log(Abs(x))", "ln(x)", Error),
        ("log(x**2)/2", "log(x)", Error),
        ("sqrt(x*y)", "sqrt(x)*sqrt(y)", Error),
        ("x**2 - 1", "(x-1)*(x+1)", Pass),
        ("sin(x)**2 + cos(x)**2", "1", Pass),
        ("sqrt(x)", "x**(1/2)", Pass),
        ("Abs(x)**2", "x^2", Pass),
        ("sqrt(Symbol('x', positive=True)**2)", "x", Pass),
        ("x + 1", "x - 1", Fail),
        ("Abs(x)", "-x", Fail),
    ];
    let checks: Vec<Check> = cases.iter().map(|(key, _, _)| expr(key)).collect();
    let jobs: Vec<Job<'_>> = checks
        .iter()
        .zip(&cases)
        .map(|(check, (_, answer, _))| Job::Judge(check, answer))
        .collect();
    for (done, (key, answer, wanted)) in run(&jobs).into_iter().zip(&cases) {
        let Done::Judged(judged) = done else {
            panic!("a judged job came back posed");
        };
        assert_eq!(
            judged.verdict, *wanted,
            "{key} against {answer:?}: {judged:?}"
        );
        if *wanted == Error {
            let why = judged.why.unwrap_or_default();
            assert!(why.contains("for positive values only"), "{key}: {why}");
        }
    }
    let abs =
        script("expected = 'Abs(x)'\ndef accept(answer):\n    return equiv(answer, 'Abs(x)')\n");
    let judged = judge(&abs, "x");
    assert_eq!(judged.verdict, Error, "{judged:?}");
    assert!(
        judged
            .why
            .unwrap_or_default()
            .contains("for positive values only")
    );
}

#[test]
fn a_rounded_answer_is_accepted_only_when_it_keeps_two_significant_figures() {
    if !has("sympy") {
        return;
    }
    use Verdict::{Fail, Pass};
    let traps: Vec<(Check, Vec<(&str, Verdict)>)> = vec![
        (
            expr("1.96"),
            vec![("2.0", Pass), ("2.00", Fail), ("2", Fail)],
        ),
        (
            expr("0.4512"),
            vec![("0.45", Pass), ("0.451", Pass), ("0.5", Fail)],
        ),
        (
            expr("0.0472"),
            vec![("0.047", Pass), ("0.0", Fail), ("0.05", Fail)],
        ),
        (expr("1.6"), vec![("2", Fail), ("2.0", Fail)]),
        (expr("37.4"), vec![("40.0", Fail), ("37", Fail)]),
        (expr("12345.67"), vec![("12345.7", Pass), ("12346", Fail)]),
        (expr("0.5"), vec![("0.5", Pass), ("0.50", Pass)]),
        (
            expr("(0.4512, 1.96)"),
            vec![("(0.45, 2.0)", Pass), ("(0.5, 2.0)", Fail)],
        ),
        (
            script(
                "expected = '0.4512'\ndef accept(answer):\n    return equiv(answer, '0.4512')\n",
            ),
            vec![("0.45", Pass), ("0.5", Fail)],
        ),
    ];
    for (check, cases) in &traps {
        let answers: Vec<&str> = cases.iter().map(|(answer, _)| *answer).collect();
        for ((answer, wanted), got) in cases.iter().zip(verdicts(check, &answers)) {
            assert_eq!(got, *wanted, "{} against {answer:?}", check.source);
        }
    }
}
