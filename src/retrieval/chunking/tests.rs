use super::{ChunkDraft, ChunkKind, MAX_CHUNK_BYTES, chunk_text};
use std::path::Path;

fn chunks_of(name: &str, text: &str) -> Vec<ChunkDraft> {
    chunk_text(Path::new(name), text)
}

fn outline(name: &str, text: &str) -> Vec<(u32, u32, String)> {
    chunks_of(name, text)
        .into_iter()
        .map(|chunk| {
            let path = chunk.structural_path.unwrap_or_default();
            (chunk.line_start, chunk.line_end, path)
        })
        .collect()
}

fn starts(name: &str, text: &str) -> Vec<(u32, String)> {
    outline(name, text)
        .into_iter()
        .map(|(start, _, path)| (start, path))
        .collect()
}

fn defined(name: &str, text: &str) -> Vec<String> {
    chunks_of(name, text)
        .into_iter()
        .flat_map(|chunk| chunk.defines)
        .collect()
}

fn holding<'a>(chunks: &'a [ChunkDraft], needle: &str) -> Vec<&'a ChunkDraft> {
    chunks
        .iter()
        .filter(|chunk| chunk.body.contains(needle))
        .collect()
}

fn numbered(count: u32) -> String {
    (1..=count).map(|line| format!("line {line}\n")).collect()
}

fn at(start: u32, path: &str) -> (u32, String) {
    (start, path.to_owned())
}

#[test]
fn plain_text_is_cut_by_lines_and_size_with_a_small_overlap() {
    assert_eq!(
        outline("plain.txt", &numbered(130)),
        [(1, 120, String::new()), (113, 130, String::new())]
    );
    let one_line = chunks_of("wide.txt", &"x".repeat(MAX_CHUNK_BYTES + 5));
    assert_eq!(one_line.len(), 2);
    assert!(
        one_line
            .iter()
            .all(|chunk| chunk.body.len() <= MAX_CHUNK_BYTES)
    );
    let text = format!("{}\n", "a".repeat(1_999)).repeat(40);
    let chunks = chunks_of("long.txt", &text);
    let stored = chunks.iter().map(|chunk| chunk.body.len()).sum::<usize>();
    assert!(stored <= text.len() * 2, "{stored} of {}", text.len());
    assert_eq!(chunks.last().unwrap().line_end, 40);
}

#[test]
fn heading_paths_follow_the_levels_even_when_a_level_is_skipped() {
    let paths = |markdown: &str| {
        starts("lesson.md", markdown)
            .into_iter()
            .map(|(_, path)| path)
            .collect::<Vec<_>>()
    };
    assert_eq!(paths("## A\na\n## B\nb\n"), ["A", "B"]);
    assert_eq!(
        paths("# T\nt\n### x\nx\n### y\ny\n## B\nb\n# U\nu\n"),
        ["T", "T > x", "T > y", "T > B", "U"]
    );
    let long = format!("# Long\n{}# Long\nshort\n", numbered(300));
    let kinds = chunks_of("long.md", &long)
        .into_iter()
        .map(|chunk| {
            assert_eq!(chunk.structural_path.as_deref(), Some("Long"));
            chunk.kind
        })
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [
            ChunkKind::Heading,
            ChunkKind::Fallback,
            ChunkKind::Fallback,
            ChunkKind::Heading
        ]
    );
}

#[test]
fn course_notes_in_markdown_keep_tables_code_and_display_math_whole() {
    let filler = numbered(108);
    let table = (1..=30)
        .map(|row| format!("| estimator {row} | {row}/n |\n"))
        .collect::<String>();
    let table = format!("| Estimator | Bias |\n|:--|--:|\n{table}");
    let math = "$$\n\\operatorname{MSE}(\\hat\\theta) = v\n  + b^2\n$$\n";
    let code = "```r\n# simulate, not a heading\nmean(rnorm(100))\n```\n";
    let notes = format!(
        "---\ntitle: Week 3\n---\n\nWeek 3: Estimation\n==================\n\nintro\n\n\
         ## Point estimators {{.smaller}}\n\n### Bias ###\n\n{filler}\n{table}\n\
         #### A worked case\n\n{math}\n{code}\n\
         ## Interval estimators\n\n> # A quoted heading stays in its quote\n\nclosing words\n"
    );
    for name in ["week3.md", "week3.qmd", "week3.Rmd"] {
        assert_eq!(
            starts(name, &notes),
            [
                at(1, ""),
                at(5, "Week 3: Estimation"),
                at(10, "Week 3: Estimation > Point estimators"),
                at(12, "Week 3: Estimation > Point estimators > Bias"),
                at(123, "Week 3: Estimation > Point estimators > Bias"),
                at(
                    156,
                    "Week 3: Estimation > Point estimators > Bias > A worked case"
                ),
                at(168, "Week 3: Estimation > Interval estimators"),
            ],
            "{name}"
        );
        let chunks = chunks_of(name, &notes);
        for whole in [table.as_str(), math, code] {
            assert_eq!(holding(&chunks, whole).len(), 1, "{name}: {whole}");
        }
        assert_eq!(holding(&chunks, "| estimator 1 |").len(), 1, "{name}");
        let lines = notes.lines().collect::<Vec<_>>();
        for chunk in &chunks {
            let mut body = chunk.body.lines();
            let first = body.next().unwrap();
            let last = body.next_back().unwrap_or(first);
            assert_eq!(lines[chunk.line_start as usize - 1], first, "{name}");
            assert_eq!(lines[chunk.line_end as usize - 1], last, "{name}");
        }
    }
}

#[test]
fn a_block_too_large_for_one_chunk_is_still_split_within_the_size_limit() {
    let rows = (1..=900)
        .map(|row| format!("| value {row} | {} |\n", "x".repeat(40)))
        .collect::<String>();
    let markdown = format!("# Data\n\n| a | b |\n|---|---|\n{rows}");
    let chunks = chunks_of("data.md", &markdown);
    assert!(chunks.len() > 2);
    assert!(
        chunks
            .iter()
            .all(|chunk| chunk.body.len() <= MAX_CHUNK_BYTES)
    );
    assert_eq!(chunks.last().unwrap().line_end, 904);
    assert!(
        chunks
            .windows(2)
            .all(|pair| pair[1].line_start == pair[0].line_end + 1)
    );
}

#[test]
fn names_are_found_in_the_languages_courses_use() {
    for (name, text, names) in [
        (
            "Shapes.hs",
            "{-# LANGUAGE LambdaCase #-}\nmodule Shapes (area) where\nimport Data.List\n\n{- old:\nhidden x = x\n-}\ntype Name = String\ndata Figure = Circle Double | Square { side :: Double, label :: Name }\n  deriving (Eq)\ndata Tree a\n  = Leaf\n  | Node (Tree a) a (Tree a)\nnewtype Box a = Box a\nclass Eq a => Drawn a where\n  draw :: a -> String\ninstance Drawn Figure where\n  draw _ = \"\"\n\narea :: Figure -> Double\narea (Circle r) = pi * r * r -- not = this\narea (Square s _)\n  | s > 0 = helper s\n  where\n    helper x = x * x\nx' = 3\n",
            &[
                "Name", "Figure", "Circle", "Square", "side", "label", "Tree", "Leaf", "Node",
                "Box", "Drawn", "draw", "area", "x'",
            ][..],
        ),
        (
            "list.rkt",
            "#lang racket\n; (define (old x) x)\n(define limit 10)\n(define (add-one n)\n  (define inner 1)\n  (+ n inner))\n(struct point (x y))\n(define-syntax-rule (swap! a b) (void))\n(displayln limit)\n",
            &["limit", "add-one", "point", "swap!"][..],
        ),
        (
            "model.py",
            "import os\nclass Net(Base):\n    def forward(self, x):\n        return x\n\n@cached\nasync def load_all(path):\n    total = 3\n    return path\n",
            &["Net", "forward", "load_all"][..],
        ),
        (
            "lib.rs",
            "use std::fs;\npub(crate) struct Store<T> { item: T }\nimpl<T> Store<T> {\n    pub fn read_all(&self) {}\n}\nfn main() {}\n",
            &["Store", "read_all", "main"][..],
        ),
        (
            "main.go",
            "package main\nfunc (s *Stack) Push(x int) {\n}\ntype Stack struct {\n}\nfunc main() {}\n",
            &["Push", "Stack", "main"][..],
        ),
        (
            "list.c",
            "#include <stdio.h>\n#define SIZE(x) (x)\nstatic struct node *push_front(struct node *list, int value) {\n    if (list) {\n        free(list);\n    }\n    while (value) {\n    }\n    return list;\n}\nint later(int x);\nint main(void)\n{\n}\n",
            &["push_front", "main"][..],
        ),
        (
            "Account.java",
            "public class Account {\n    private int total;\n    public static int addTwo(int a, int b) {\n        for (int i = 0; i < 2; i++) {\n        }\n        return new Helper().run();\n    }\n}\n",
            &["Account", "addTwo"][..],
        ),
        (
            "view.ts",
            "export default function Page() {}\nexport const limit = 3;\ninterface Shape { area(): number }\nclass Box {\n  grow(by) {\n    if (by) {\n      each(by, () => {\n      });\n    }\n  }\n}\n",
            &["Page", "limit", "Shape", "Box", "grow"][..],
        ),
        (
            "fit.R",
            "# a function to fit\nfit_line <- function(x, y) {\n  inner <- function(z) z\n}\ntotal <- 3\n",
            &["fit_line"][..],
        ),
        (
            "Nat.lean",
            "theorem add_zero' (n : Nat) : n + 0 = n := rfl\ninductive Even : Nat → Prop\n  | zero : Even 0\n",
            &["add_zero'", "Even"][..],
        ),
        (
            "eval.ml",
            "type expr = Num of int\nlet rec eval e = match e with\n  | Num n -> n\nlet limit = 3\n",
            &["expr", "eval", "limit"][..],
        ),
        (
            "store.rb",
            "class Store\n  def self.load(path)\n    path\n  end\nend\n",
            &["Store", "load"][..],
        ),
        (
            "list.php",
            "<?php\nfunction total($rows) {\n    foreach ($rows as $row) {\n    }\n    if ($rows) {\n    }\n    elseif (count($rows)) {\n    }\n}\n",
            &["total"][..],
        ),
    ] {
        assert_eq!(defined(name, text), names, "{name}");
    }
}

#[test]
fn a_long_code_file_breaks_between_definitions_and_keeps_each_comment_with_its_own() {
    let mut text = String::from("module Long where\n\n");
    for number in 0..40 {
        text.push_str(&format!("-- About step {number}.\nstep{number} :: Int -> Int\nstep{number} x =\n  let y = x + {number}\n  in y * y\n\n"));
    }
    let chunks = chunks_of("Long.hs", &text);
    assert!(chunks.len() > 1);
    for number in 0..40 {
        let name = format!("step{number}");
        let chunk = chunks
            .iter()
            .find(|chunk| chunk.defines.contains(&name))
            .unwrap_or_else(|| panic!("{name} is named"));
        for part in [
            format!("-- About step {number}.\n"),
            format!("let y = x + {number}\n  in y * y\n"),
        ] {
            assert!(chunk.body.contains(&part), "{part}: {}", chunk.body);
        }
    }
}

#[test]
fn web_page_code_and_packed_code_name_nothing() {
    let script = "export function start() {}\n";
    assert_eq!(defined("notes/start.js", script), ["start"]);
    assert!(defined("Lecture 3_files/start.js", script).is_empty());
    let packed = format!("function start() {{}} {}\n", "var a=1;".repeat(400));
    assert!(defined("notes/packed.js", &packed).is_empty());
}

#[test]
fn a_name_is_split_into_its_words() {
    for (name, words) in [
        ("insertSorted", &["insert", "Sorted"][..]),
        ("ELet", &["Let"][..]),
        ("HTTPServer2Go", &["HTTP", "Server2", "Go"][..]),
        ("load_all_rows", &["load", "all", "rows"][..]),
        ("add-one", &["add", "one"][..]),
        ("mapTree'", &["map", "Tree"][..]),
        ("area", &[][..]),
    ] {
        assert_eq!(super::code::words_in_name(name), words, "{name}");
    }
}

#[test]
fn web_pages_use_their_heading_tags_and_skip_scripts() {
    let html = "<html><head><style>h2 { color: red }</style>\n<script>var s = '<h2>fake</h2>';</script></head>\n<body>\n<h1 class=\"title\">10.1. Long Short-Term Memory (LSTM)<a class=\"headerlink\" href=\"#lstm\">¶</a><div class=\"tabs\">Colab [pytorch] Open the notebook</div></h1>\n<p>intro</p>\n<section><h2 id=\"gates\">Gated Memory &amp; Cells</h2>\n<p>gates</p>\n<h3\n>split tag</h3>\n<h2>Summary</h2>\n</body></html>\n";
    assert_eq!(
        starts("lstm.html", html),
        [
            at(1, ""),
            at(4, "10.1. Long Short-Term Memory (LSTM)"),
            at(
                6,
                "10.1. Long Short-Term Memory (LSTM) > Gated Memory & Cells"
            ),
            at(
                8,
                "10.1. Long Short-Term Memory (LSTM) > Gated Memory & Cells > split tag"
            ),
            at(10, "10.1. Long Short-Term Memory (LSTM) > Summary"),
        ]
    );
}

#[test]
fn every_section_reader_survives_mixed_markup_and_wide_characters() {
    let pieces = [
        "&",
        ";",
        "&amp;",
        "&#x",
        "&#",
        "<h2>",
        "</h2>",
        "<h1 id=\"a\">",
        "<div",
        ">",
        "<",
        "“",
        "”",
        "—",
        "é",
        "日本",
        "🙂",
        "#",
        "## ",
        " ",
        "\n",
        "{",
        "}",
        "\\section",
        "\\begin{frame}",
        "\\frametitle",
        "[",
        "]",
        "%",
        "*",
        "<script",
        "</script",
        "<!--",
        "-->",
        "```",
        "~~~",
        "\"",
        "\\",
        "\\n",
        " {.smaller}",
        "\r",
    ];
    let mut state = 0x2545_f491_u64;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).unwrap() % bound
    };
    for _ in 0..4_000 {
        let length = next(40);
        let text = (0..length)
            .map(|_| pieces[next(pieces.len())])
            .collect::<String>();
        let cell = serde_json::to_string(&text).unwrap();
        let notebook = format!(
            "{{\n \"cells\": [\n  {{\n   \"cell_type\": \"markdown\",\n   \"source\": [\n    {cell}\n   ]\n  }}\n ]\n}}\n"
        );
        for name in ["a.md", "a.qmd", "a.html", "a.tex", "a.ipynb"] {
            let result = std::panic::catch_unwind(|| chunk_text(Path::new(name), &text));
            assert!(result.is_ok(), "{name}: {text:?}");
        }
        let result = std::panic::catch_unwind(|| chunk_text(Path::new("a.ipynb"), &notebook));
        assert!(result.is_ok(), "notebook: {notebook:?}");
    }
}

#[test]
fn latex_uses_sectioning_commands_and_frame_titles() {
    let tex = "\\documentclass{beamer}\n\\section{Estimation}\n% \\section{commented out}\n\\begin{frame}[t]{Pivotal \\textbf{quantity}}\nbody\n\\end{frame}\n\\begin{frame}\n\\frametitle{Exercise 8.59}\n\\end{frame}\n\\subsection*{Bias~and MSE\\label{sec:bias}}\n\\sectionmark{not a section}\n";
    assert_eq!(
        starts("chap8.tex", tex),
        [
            at(1, ""),
            at(2, "Estimation"),
            at(4, "Estimation > Pivotal quantity"),
            at(8, "Estimation > Exercise 8.59"),
            at(10, "Estimation > Bias and MSE"),
        ]
    );
}

#[test]
fn a_section_title_keeps_the_symbols_its_author_wrote() {
    for (name, heading, title) in [
        (
            "a.tex",
            r"\section{The $\chi^2$ test}",
            r"The $\chi^2$ test",
        ),
        (
            "a.tex",
            r"\section{Why \(\hat{p}\) works}",
            r"Why \(\hat{p}\) works",
        ),
        ("a.tex", r"\section{Costs \$5, R\&D}", "Costs $5, R&D"),
        (
            "a.tex",
            r#"\section{Cram\'er, G\"{o}del and Erd\H{o}s}"#,
            "Cramer, Godel and Erdos",
        ),
        (
            "a.tex",
            r"\section{One\\two\quad \textbf{three}\label{s:x}}",
            "One two three",
        ),
        (
            "a.md",
            "## The sample space {HH, HT, TH, TT}",
            "The sample space {HH, HT, TH, TT}",
        ),
        ("a.md", "## Sets {1} and {2}", "Sets {1} and {2}"),
        ("a.md", "## The empty set {}", "The empty set {}"),
        ("a.md", "## Title {.smaller #top width=50%}", "Title"),
        (
            "a.html",
            "<h2>Reject when p < 0.05</h2>",
            "Reject when p < 0.05",
        ),
        (
            "a.html",
            "<h2>Bayes&rsquo; rule &ndash; <b>examples</b></h2>",
            "Bayes’ rule – examples",
        ),
    ] {
        let text = format!("{heading}\n\nbody\n");
        assert_eq!(starts(name, &text), [at(1, title)], "{heading}");
    }
}

#[test]
fn lecture_notes_in_latex_keep_theorems_proofs_and_aligned_equations_whole() {
    let filler = (1..=114)
        .map(|line| format!("Sentence {line} about sufficient statistics. % remark {line}\n"))
        .collect::<String>();
    let tex = format!(
        "\\documentclass{{article}}\n\
         \\newcommand{{\\topic}}[1]{{\\section{{#1}}}}\n\
         \\begin{{document}}\n\
         \\section[Sufficiency]{{Sufficient\n  statistics}}\n\
         \\subsection{{The factorization theorem}}\n\
         {filler}\
         \\begin{{theorem}}[Neyman--Fisher]\\label{{thm:nf}}\n\
         $T$ is sufficient for $\\theta$ if and only if\n\
         \\begin{{align*}}\n\
         f(x;\\theta) &= g(T(x);\\theta)\\,h(x) \\\\[2pt]\n\
         &\\quad\\text{{for all }} x .\n\
         \\end{{align*}}\n\
         \\end{{theorem}}\n\
         \\begin{{proof}}\n\
         Condition on $T(x)=t$ and divide.\n\
         \\end{{proof}}\n\
         \\begin{{verbatim}}\n\
         \\section{{typed out, not a heading}}\n\
         \\end{{verbatim}}\n\
         Use \\verb|\\subsection{{also not one}}| in the source. 100\\% of it.\n\
         \\subsection*{{Completeness}}\n\
         \\[\n  E_\\theta\\, g(T) = 0 \\quad\\Rightarrow\\quad g(T) = 0\n\\]\n\
         \\begin{{definition}}\nA statistic is \\emph{{complete}} when the display holds.\n\\end{{definition}}\n\
         \\end{{document}}\n"
    );
    let chunks = chunks_of("lecture5.tex", &tex);
    assert_eq!(
        starts("lecture5.tex", &tex),
        [
            at(1, ""),
            at(4, "Sufficient statistics"),
            at(6, "Sufficient statistics > The factorization theorem"),
            at(121, "Sufficient statistics > The factorization theorem"),
            at(135, "Sufficient statistics > Completeness"),
        ]
    );
    let theorem = &chunks[3];
    assert!(theorem.body.starts_with("\\begin{theorem}[Neyman--Fisher]"));
    for whole in [
        "\\begin{align*}\nf(x;\\theta) &= g(T(x);\\theta)\\,h(x) \\\\[2pt]\n&\\quad\\text{for all } x .\n\\end{align*}\n\\end{theorem}\n",
        "\\begin{proof}\nCondition on $T(x)=t$ and divide.\n\\end{proof}\n",
        "\\begin{verbatim}\n\\section{typed out, not a heading}\n\\end{verbatim}\n",
    ] {
        assert!(theorem.body.contains(whole), "{whole}");
    }
    assert_eq!(holding(&chunks, "\\begin{theorem}").len(), 1);
    assert!(chunks[4].body.contains("\\[\n  E_\\theta\\, g(T) = 0"));
    assert!(chunks[4].body.contains("\\end{definition}\n"));
}

#[test]
fn a_cut_never_lands_inside_a_kept_latex_block_that_fits() {
    let filler = (1..=115)
        .map(|line| format!("plain line {line}\n"))
        .collect::<String>();
    let align = (1..=20)
        .map(|row| format!("a_{{{row}}} &= b_{{{row}}} \\\\\n"))
        .collect::<String>();
    let tex = format!("{filler}\\begin{{align}}\n{align}\\end{{align}}\nafter\n");
    let chunks = chunks_of("plain.tex", &tex);
    assert_eq!(starts("plain.tex", &tex), [at(1, ""), at(108, "")]);
    assert!(!chunks[0].body.contains("\\begin{align}"));
    assert!(
        chunks[1]
            .body
            .contains("plain line 115\n\\begin{align}\na_{1}")
    );
    assert!(chunks[1].body.contains("\\end{align}\nafter\n"));
}

#[test]
fn a_notebook_gives_markdown_cells_their_headings_and_code_cells_their_text_output() {
    let notebook = r###"{
 "cells": [
  {
   "cell_type": "markdown",
   "metadata": {},
   "source": [
    "# Tutorial 4: Gradient descent\n",
    "\n",
    "## Setup\n",
    "\n",
    "| symbol | meaning |\n",
    "|---|---|\n",
    "| $\\eta$ | step size |\n",
    "\n",
    "$$\n",
    "w_{t+1} = w_t - \\eta \\nabla L(w_t)\n",
    "$$"
   ]
  },
  {
   "cell_type": "code",
   "execution_count": 2,
   "metadata": {},
   "outputs": [
    {
     "name": "stdout",
     "output_type": "stream",
     "text": [
      "step 0 loss 4.0\n",
      "step 1 loss 2.56\n"
     ]
    },
    {
     "data": {
      "image/png": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk",
      "text/html": "<div>2.56 as html</div>",
      "text/plain": [
       "array([1.6, 0.8])"
      ]
     },
     "execution_count": 2,
     "metadata": {},
     "output_type": "execute_result"
    },
    {
     "ename": "ValueError",
     "evalue": "shapes differ",
     "output_type": "error",
     "traceback": [
      "Traceback line that is not kept"
     ]
    }
   ],
   "source": [
    "# descend, not a heading\n",
    "for step in range(2):\n",
    "    w = w - eta * grad(w)\n",
    "    print('step', step, 'loss', loss(w))\n",
    "w"
   ]
  },
  {
   "cell_type": "markdown",
   "metadata": {},
   "source": "## Questions\nWhy does a large $\\eta$ diverge?"
  },
  {
   "cell_type": "raw",
   "metadata": {},
   "source": []
  }
 ],
 "metadata": {},
 "nbformat": 4,
 "nbformat_minor": 5
}
"###;
    let chunks = chunks_of("tut04.ipynb", notebook);
    let title = "Tutorial 4: Gradient descent";
    assert_eq!(
        outline("tut04.ipynb", notebook),
        [
            (7, 8, title.to_owned()),
            (9, 17, format!("{title} > Setup")),
            (29, 59, format!("{title} > Setup")),
            (65, 65, format!("{title} > Questions")),
        ]
    );
    assert!(chunks[1].body.contains("| $\\eta$ | step size |\n"));
    assert!(
        chunks[1]
            .body
            .ends_with("$$\nw_{t+1} = w_t - \\eta \\nabla L(w_t)\n$$\n")
    );
    assert_eq!(
        chunks[2].body,
        "# descend, not a heading\nfor step in range(2):\n    w = w - eta * grad(w)\n    \
         print('step', step, 'loss', loss(w))\nw\nstep 0 loss 4.0\nstep 1 loss 2.56\n\
         array([1.6, 0.8])\n"
    );
    assert_eq!(
        chunks[3].body,
        "## Questions\nWhy does a large $\\eta$ diverge?\n"
    );
    let lines = notebook.lines().collect::<Vec<_>>();
    assert!(lines[28].contains("step 0 loss 4.0"));
    assert!(lines[58].contains("\"w\""));
    assert!(lines[64].contains("## Questions"));
    let one_line = outline("tut04.ipynb", &notebook.replace('\n', ""));
    assert_eq!(one_line.len(), 4);
    assert!(
        one_line
            .iter()
            .all(|(start, end, _)| (*start, *end) == (1, 1))
    );
    for not_a_notebook in ["{\"worksheets\": []}\n", "[1, 2]\n"] {
        let kept = chunks_of("old.ipynb", not_a_notebook);
        assert_eq!(kept[0].body, not_a_notebook);
    }
}

#[test]
fn a_notebook_with_a_very_long_output_keeps_only_its_start() {
    let printed = (0..4_000)
        .map(|step| format!("      \"epoch {step} loss 0.5\\n\""))
        .collect::<Vec<_>>()
        .join(",\n");
    let notebook = format!(
        "{{\n \"cells\": [\n  {{\n   \"cell_type\": \"code\",\n   \"outputs\": [\n    {{\n     \
         \"output_type\": \"stream\",\n     \"text\": [\n{printed}\n     ]\n    }}\n   ],\n   \
         \"source\": [\n    \"train()\"\n   ]\n  }}\n ]\n}}\n"
    );
    let chunks = chunks_of("train.ipynb", &notebook);
    let total = chunks.iter().map(|chunk| chunk.body.len()).sum::<usize>();
    assert!(chunks[0].body.starts_with("train()\nepoch 0 loss 0.5\n"));
    assert!(total <= 2 * MAX_CHUNK_BYTES, "{total}");
    assert!(holding(&chunks, "epoch 3999 ").is_empty());
}
