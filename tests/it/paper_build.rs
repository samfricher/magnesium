use std::fs;
use std::process::Command;

use crate::support::{TestEnvironment, repo_root};

const NOTATION: &str = r"\newcommand{\lang}[1]{\textsc{#1}}\newcommand{\enc}[1]{\langle #1\rangle}";

const CUT: &str = r"\paperheader{Cut}{Medium}{50}{20}{none}

\question{1}{A reduction}
Let
\[\lang{MIN-SAT}=\{\enc{\Phi,k} : \Phi \text{ is a monotone CNF formula with a satisfying assignment that sets at most } k \text{ variables true}\}.\]
Show that it is in NP.
\begin{solution}
\solhead A certificate is the assignment. \mk{2}

The language again:
\[\lang{MIN-SAT}=\{\enc{\Phi,k} : \Phi \text{ is a monotone CNF formula with a satisfying assignment that sets at most } k \text{ variables true}\}.\]
\end{solution}

\hfill\begin{minipage}[t]{0.3\textwidth}
\mbox{An unbreakable phrase inside the right column}
\end{minipage}

\sbox0{\parbox{2cm}{\mbox{An unbreakable phrase}}}%
\noindent\rule{\dimexpr\textwidth+60pt\relax}{0.4pt}
";

const MINI: &str = r"\paperheader{Mini}{Medium}{20}{10}{none}
\question{1}{Two columns}\pts{5}
\begin{minipage}[t]{0.3\textwidth}
\mbox{An unbreakable phrase inside the left column of two}
\end{minipage}\hfill
\begin{minipage}[t]{0.3\textwidth}
Right column.
\end{minipage}

\begin{tabular}{p{2cm}l}
\mbox{Wide cell content here} & fine \\
\end{tabular}
";

const FITS: &str = r"\paperheader{Fits}{Medium}{50}{20}{none}

\question{1}{A reduction}
Let
\begin{multline*}
\lang{MIN-SAT}=\{\enc{\Phi,k} : \Phi \text{ is a monotone CNF formula with a satisfying}\\
\text{assignment that sets at most } k \text{ variables true}\}.
\end{multline*}
Recall $\lang{VERTEX-COVER}=\{\enc{G,k}:$ $G$ has a vertex cover of size at most $k\}$.
\begin{solution}
\solhead A certificate is the assignment. \mk{2}
\end{solution}

\noindent\rule{\dimexpr\textwidth+30pt\relax}{0.4pt}

That is all.
";

#[test]
fn the_paper_build_withholds_a_paper_with_a_line_off_the_page_and_says_where_each_line_ends() {
    let found = Command::new("tectonic").arg("--version").output();
    if !found.is_ok_and(|output| output.status.success()) {
        eprintln!("skipped: tectonic is not on PATH");
        return;
    }
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let papers = e.workspace.join("Study/cs-final/papers");
    let src = papers.join("src");
    fs::create_dir_all(&src).unwrap();
    for file in ["build.sh", "preamble.tex"] {
        let template = repo_root().join("claude-plugin/skills/papers/templates");
        fs::copy(template.join(file), src.join(file)).unwrap();
    }
    for (name, body) in [("Cut", CUT), ("Fits", FITS), ("Mini", MINI)] {
        let body = format!("{NOTATION}{body}");
        fs::write(src.join(format!("{name}-body.tex")), body).unwrap();
    }

    let output = Command::new("bash").arg(src.join("build.sh")).output();
    let output = output.unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let report = format!("stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(output.status.code(), Some(1), "{report}");
    for (name, written) in [("Cut", false), ("Fits", true), ("Mini", true)] {
        for pdf in [format!("{name}.pdf"), format!("{name}-KEY.pdf")] {
            assert_eq!(papers.join(&pdf).exists(), written, "{pdf}\n{report}");
        }
    }

    for named in [
        "CUT LINE in Cut.pdf, line 5 of",
        "CUT LINE in Cut-KEY.pdf, line 5 of",
        "CUT LINE in Cut-KEY.pdf, line 11 of",
        "CUT LINE in Cut.pdf, lines 15 to 16 of",
        "UNCHECKED LINE in Cut.pdf, lines 18 to 18 of",
        "UNCHECKED LINE in Cut-KEY.pdf, lines 18 to 18 of",
        "CUT LINE in Cut.pdf, lines 19 to the end of Cut-body.tex: 60.0pt too wide for its column, and it ends 12.3pt from the right edge of the page, where a printer cuts it off.",
    ] {
        assert!(
            stderr.lines().any(|line| line.starts_with(named)),
            "no {named:?}\n{report}"
        );
    }
    assert_eq!(stderr.matches("LINE in").count(), 9, "{report}");
    for note in [
        "wide line in Fits.pdf, lines 14 to 15 of Fits-body.tex: 30.0pt too wide for its column, and it ends 30.0pt into the right margin.",
        "wide line in Mini.pdf, lines 4 to 5 of Mini-body.tex: 109.8pt too wide for its column, and it ends 116.6pt short of the right margin. Check that it covers nothing beside it.",
        "wide line in Mini-KEY.pdf, lines 11 to 11 of Mini-body.tex: 49.9pt too wide for its column, and it ends 356.9pt short of the right margin. Check that it covers nothing beside it.",
    ] {
        assert!(
            stdout.lines().any(|line| line == note),
            "no {note:?}\n{report}"
        );
    }
    assert_eq!(stdout.matches("wide line in").count(), 6, "{report}");
}
