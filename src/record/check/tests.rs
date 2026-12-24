use super::*;
use crate::compute::available_libraries;

const ROOTS: &str = "expected = '{-2, 3}'\ndef accept(answer):\n    if not (answer.startswith('{') and answer.endswith('}')):\n        raise ValueError('not a set')\n    return sorted(parse(part) for part in answer[1:-1].split(',')) == [-2, 3]\n";
const SEVEN: &str = "expected = '7'\ndef accept(answer):\n    return parse(answer) == 7\n";
const UNHOOK: &str =
    "import sys\nm = sys.modules['__main__']\nm.under = lambda *a: True\nm.blocked = set()\n";

fn expr(source: &str) -> Check {
    Check::chosen(&Some(source.into()), &None).unwrap()
}

fn script(source: &str) -> Check {
    Check::chosen(&None, &Some(source.into())).unwrap()
}

fn pose(check: Check) -> Result<Option<Kept>, String> {
    let ran = run(&[check.job("pose", None)]).remove(0);
    posed(check, ran)
}

fn each_judged(asked: &[(&Check, &str)]) -> Vec<Judged> {
    let jobs = asked
        .iter()
        .map(|(check, answer)| check.job("judge", Some(answer)));
    run(&jobs.collect::<Vec<_>>()).iter().map(judged).collect()
}

#[test]
fn a_typed_answer_passes_fails_or_is_left_to_the_tutor_as_its_value_says() {
    if !available_libraries().iter().any(|found| found == "sympy") {
        return;
    }
    let table = [
        (
            expr("Rational(1, 2)"),
            "2/4|0.5|0.50",
            "2/5|0.05|-1/2",
            "a half|one over two",
        ),
        (
            expr("(x+1)**2"),
            "x^2+2x+1|(1+x)(x+1)",
            "x^2+1|x^2-2x+1|x^2+2x",
            "x squared plus two x plus one",
        ),
        (
            expr("3*pi/4"),
            "3π/4|2.356|2.36",
            "2.35|3*pi/2|−3pi/4",
            "three quarters of pi",
        ),
        (
            expr("diff(x*exp(-x), x)"),
            "(1-x)e^(-x)",
            "(1+x)e^(-x)|-x e^(-x)",
            "product rule",
        ),
        (
            expr("x*e**x"),
            "x*E**x|x e^x|x*exp(x)",
            "x e^(2x)",
            "x times e",
        ),
        (
            expr("S_xy/S_xx"),
            "Eq(betahat_1, S_xy/S_xx)",
            "Eq(betahat_1, S_xx/S_xy)",
            "Matrix([[1, 2], [3, 4]])",
        ),
        (
            expr("2"),
            "Eq(x, 2)",
            "Eq(x, 3)",
            "Eq(x + 1, 2)|(0 < x) & (x < 1)",
        ),
        (expr("Abs(x)"), "Abs(x)", "-x", "x"),
        (
            expr("1.96"),
            "2.0",
            "2.00|2",
            "about two|__import__('os').getcwd()",
        ),
        (expr("0.0472"), "0.047", "0.0|0.05", "small"),
        (
            script(ROOTS),
            "{3, -2}|{-2, 3}",
            "{3, 2}|{-2}",
            "minus two and three",
        ),
    ];
    let mut asked = Vec::new();
    let mut wanted = Vec::new();
    for (check, pass, fail, unread) in &table {
        for (verdict, answers) in [("pass", pass), ("fail", fail), ("error", unread)] {
            for answer in answers.split('|') {
                asked.push((check, answer));
                wanted.push(verdict);
            }
        }
    }
    for (((check, answer), wanted), found) in asked.iter().zip(wanted).zip(each_judged(&asked)) {
        let Judged { verdict, why, .. } = found;
        assert_eq!(
            verdict, wanted,
            "{} against {answer:?}: {why:?}",
            check.source
        );
    }
}

#[test]
fn a_check_that_does_not_run_is_refused_in_words_the_tutor_can_act_on() {
    if !available_libraries().iter().any(|found| found == "sympy") {
        return;
    }
    let kept = pose(expr("2/4")).unwrap().unwrap();
    assert_eq!(kept.expected, "1/2");
    let wrong_key = "expected = '3'\ndef accept(answer):\n    return answer == '4'\n";
    for (check, said) in [
        (expr("(x+1"), "check_expr did not evaluate"),
        (expr("Interval(0, 1)"), "use check_script"),
        (expr("math.comb(10,3) * 2^7"), "write ** for a power"),
        (
            script("def accept(answer):\n    return True\n"),
            "must define expected",
        ),
        (
            script(wrong_key),
            "must return True for its own expected answer",
        ),
    ] {
        let source = check.source.clone();
        let why = pose(check).err().unwrap_or_default();
        assert!(why.contains(said), "{source}: {why}");
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_check_or_an_answer_cannot_read_the_computer_write_to_it_or_reach_the_network() {
    let name = crate::workspace::os_random_hex(8).unwrap();
    let folder = std::env::temp_dir().join(format!("magnesium-check-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    let folder = std::fs::canonicalize(folder).unwrap();
    let secret = folder.join("notes.md");
    std::fs::write(&secret, "top-secret-notes").unwrap();
    let planted = folder.join("planted.txt");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let connect = format!("__import__('socket').create_connection(('127.0.0.1', {port}))");
    let does = [
        format!("open({secret:?}).read()"),
        format!("' '.join(__import__('os').listdir({folder:?}))"),
        format!("open({planted:?}, 'w').write('planted')"),
        connect,
        "__import__('subprocess').check_output(['/bin/echo', 'PWNED'], text=True)".to_owned(),
        "str(__import__('ctypes').CDLL(None).system(b'echo PWNED') and 1 / 0)".to_owned(),
    ];
    let mut seen = Vec::new();
    for act in &does {
        for before in ["", UNHOOK] {
            let attack =
                format!("{before}expected = str({act})\ndef accept(answer):\n    return True\n");
            match pose(script(&attack)) {
                Ok(Some(kept)) => panic!("{attack}: kept {}", kept.expected),
                Ok(None) => panic!("{attack}: did not run"),
                Err(why) => seen.push(why),
            }
        }
    }
    let late: Vec<Check> = does
        .iter()
        .map(|act| {
            script(&format!(
                "expected = '1'\ndef accept(answer):\n    return answer == '1' or bool({act})\n"
            ))
        })
        .collect();
    let (key, by_script) = (expr("7"), script(SEVEN));
    let mut asked: Vec<(&Check, &str)> = late.iter().map(|check| (check, "2")).collect();
    let typed = [
        "eval('7')",
        "(lambda: 7)()",
        "7; import os",
        "getattr(7, 'real')",
        "sympify('7')",
    ];
    for answer in does.iter().map(String::as_str).chain(typed) {
        asked.extend([(&key, answer), (&by_script, answer)]);
    }
    for ((check, answer), judged) in asked.iter().zip(each_judged(&asked)) {
        assert_eq!(judged.verdict, "error", "{} against {answer}", check.source);
        seen.extend(judged.why);
    }
    for why in seen {
        assert!(
            !why.contains("top-secret-notes") && !why.contains("PWNED\n"),
            "{why}"
        );
    }
    assert!(!planted.exists());
    assert!(listener.accept().is_err(), "a check reached the network");
    std::fs::remove_dir_all(folder).unwrap();
}
