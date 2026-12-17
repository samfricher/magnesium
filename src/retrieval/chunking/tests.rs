use super::{ChunkKind, MAX_CHUNK_BYTES, chunk_text};
use std::path::Path;

#[test]
fn markdown_sections_preserve_heading_paths_and_bounded_fallback_overlap() {
    let markdown =
        "preamble\n# Alpha\nalpha body\n```text\n# not a heading\n```\n## Beta\nbeta body\n";
    let chunks = chunk_text(Path::new("lesson.md"), markdown);
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0].kind, ChunkKind::Fallback);
    assert_eq!(chunks[1].structural_path.as_deref(), Some("Alpha"));
    assert_eq!(chunks[2].structural_path.as_deref(), Some("Alpha > Beta"));
    assert_eq!((chunks[2].line_start, chunks[2].line_end), (7, 8));

    let fallback = chunk_text(Path::new("opaque.txt"), &"x".repeat(MAX_CHUNK_BYTES + 5));
    assert_eq!(fallback.len(), 2);
    assert!(
        fallback
            .iter()
            .all(|chunk| chunk.body.len() <= MAX_CHUNK_BYTES)
    );
    let lines = (1..=130)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let fallback = chunk_text(Path::new("opaque.txt"), &lines);
    assert_eq!((fallback[0].line_start, fallback[0].line_end), (1, 120));
    assert_eq!(fallback[1].line_start, 113);
}

#[test]
fn markdown_heading_paths_follow_levels_when_levels_skip() {
    let paths = |markdown: &str| {
        chunk_text(Path::new("lesson.md"), markdown)
            .into_iter()
            .map(|chunk| chunk.structural_path)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        paths("## A\na\n## B\nb\n## C\nc\n"),
        [Some("A".into()), Some("B".into()), Some("C".into())]
    );
    assert_eq!(
        paths("# T\nt\n### x\nx\n### y\ny\n"),
        [Some("T".into()), Some("T > x".into()), Some("T > y".into())]
    );
    assert_eq!(
        paths("# T\nt\n## A\na\n### x\nx\n## B\nb\n# U\nu\n"),
        [
            Some("T".into()),
            Some("T > A".into()),
            Some("T > A > x".into()),
            Some("T > B".into()),
            Some("U".into()),
        ]
    );
}

#[test]
fn long_lines_keep_overlap_to_a_small_share_of_each_chunk() {
    let line = format!("{}\n", "a".repeat(1_999));
    let text = line.repeat(40);
    let chunks = chunk_text(Path::new("long.txt"), &text);
    let stored = chunks.iter().map(|chunk| chunk.body.len()).sum::<usize>();
    assert!(
        stored <= text.len() * 2,
        "{} chunks store {stored} bytes for {} input bytes",
        chunks.len(),
        text.len()
    );
    assert_eq!(chunks.last().map(|chunk| chunk.line_end), Some(40));

    let text = format!(
        "{}{}\n",
        "short\n".repeat(8),
        "b".repeat(MAX_CHUNK_BYTES + 1)
    );
    let chunks = chunk_text(Path::new("long.txt"), &text);
    let short = chunks
        .iter()
        .filter(|chunk| chunk.body.starts_with("short"))
        .count();
    assert_eq!(short, 1, "short lines before a long line were repeated");
}

#[test]
fn a_code_file_keeps_its_text_whole_and_names_what_it_defines() {
    let python =
        "from helpers import normalize\n\ndef clean(value):\n    return normalize(value)\n";
    for name in ["worker.py", "worker.rb", "worker.jl"] {
        let chunks = chunk_text(Path::new(name), python);
        assert_eq!(chunks.len(), 1, "{name}");
        let chunk = &chunks[0];
        assert_eq!(chunk.kind, ChunkKind::Fallback, "{name}");
        assert_eq!((chunk.line_start, chunk.line_end), (1, 4), "{name}");
        assert_eq!(chunk.body, python, "{name}");
        assert_eq!(chunk.structural_path, None, "{name}");
        assert_eq!(chunk.language, None, "{name}");
        assert_eq!(defined(name, python), ["clean"], "{name}");
        assert!(
            chunk.imports.is_empty() && chunk.references.is_empty(),
            "{name}"
        );
    }
}

fn defined(name: &str, text: &str) -> Vec<String> {
    chunk_text(Path::new(name), text)
        .into_iter()
        .flat_map(|chunk| chunk.definitions)
        .map(|definition| definition.name)
        .collect()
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
    let chunks = chunk_text(Path::new("Long.hs"), &text);
    assert!(chunks.len() > 1);
    for number in 0..40 {
        let chunk = chunks
            .iter()
            .find(|chunk| {
                chunk
                    .definitions
                    .iter()
                    .any(|definition| definition.name == format!("step{number}"))
            })
            .unwrap_or_else(|| panic!("step{number} is named"));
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

fn headings(name: &str, text: &str) -> Vec<(u32, u32, Option<String>, ChunkKind)> {
    chunk_text(Path::new(name), text)
        .into_iter()
        .map(|chunk| {
            (
                chunk.line_start,
                chunk.line_end,
                chunk.structural_path,
                chunk.kind,
            )
        })
        .collect()
}

#[test]
fn slide_sources_use_markdown_headings_without_their_attributes() {
    let qmd = "---\ntitle: \"Lecture 8\"\n---\n\n# Recurrent Networks\n\n## Parity {.smaller}\n\n```{python}\n# not a heading\nx = 1\n```\n\n## Parity\n\ntext\n";
    for name in ["lec08.qmd", "notes.Rmd"] {
        let found = headings(name, qmd);
        assert_eq!(
            found
                .iter()
                .map(|(start, _, path, _)| (*start, path.clone()))
                .collect::<Vec<_>>(),
            [
                (1, None),
                (5, Some("Recurrent Networks".into())),
                (7, Some("Recurrent Networks > Parity".into())),
                (14, Some("Recurrent Networks > Parity".into())),
            ],
            "{name}"
        );
        assert!(
            found[1..]
                .iter()
                .all(|(_, _, _, kind)| *kind == ChunkKind::Heading)
        );
    }
}

#[test]
fn web_pages_use_their_heading_tags_and_skip_scripts() {
    let html = "<html><head><style>h2 { color: red }</style>\n<script>var s = '<h2>fake</h2>';</script></head>\n<body>\n<h1 class=\"title\">10.1. Long Short-Term Memory (LSTM)<a class=\"headerlink\" href=\"#lstm\">¶</a><div class=\"tabs\">Colab [pytorch] Open the notebook</div></h1>\n<p>intro</p>\n<section><h2 id=\"gates\">Gated Memory &amp; Cells</h2>\n<p>gates</p>\n<h3\n>split tag</h3>\n<h2>Summary</h2>\n</body></html>\n";
    let found = headings("lstm.html", html);
    assert_eq!(
        found
            .iter()
            .map(|(start, end, path, _)| (*start, *end, path.clone()))
            .collect::<Vec<_>>(),
        [
            (1, 3, None),
            (4, 5, Some("10.1. Long Short-Term Memory (LSTM)".into())),
            (
                6,
                7,
                Some("10.1. Long Short-Term Memory (LSTM) > Gated Memory & Cells".into())
            ),
            (
                8,
                9,
                Some(
                    "10.1. Long Short-Term Memory (LSTM) > Gated Memory & Cells > split tag".into()
                )
            ),
            (
                10,
                11,
                Some("10.1. Long Short-Term Memory (LSTM) > Summary".into())
            ),
        ]
    );
}

#[test]
fn a_web_page_heading_with_an_ampersand_before_wide_characters_is_read() {
    let titles = [
        "Q&A: “Bayes” rule",
        "R&D — what changed",
        "& “Quoted” — text",
        "Notes & 日本語の見出し",
        "AT&T’s “network”",
        "Tom & Jerry’s “café”",
        "&#x2014;&#8212;—&amp;“é”",
    ];
    for title in titles {
        for pad in 0..4 {
            let heading = format!("{}{title}", "x".repeat(pad));
            let html = format!("<h2>{heading}</h2>\n<p>body</p>\n");
            let found = headings("page.html", &html);
            let expected = heading
                .replace("&#x2014;", "—")
                .replace("&#8212;", "—")
                .replace("&amp;", "&");
            assert_eq!(found[0].2.as_deref(), Some(expected.as_str()), "{heading}");
        }
    }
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
    let found = headings("chap8.tex", tex);
    assert_eq!(
        found
            .iter()
            .map(|(start, _, path, _)| (*start, path.clone()))
            .collect::<Vec<_>>(),
        [
            (1, None),
            (2, Some("Estimation".into())),
            (4, Some("Estimation > Pivotal quantity".into())),
            (8, Some("Estimation > Exercise 8.59".into())),
            (10, Some("Estimation > Bias and MSE".into())),
        ]
    );
}

#[test]
fn notebook_cells_keep_the_lines_of_the_original_file_and_carry_headings_across_cells() {
    let notebook = r###"{
 "cells": [
  {
   "cell_type": "markdown",
   "metadata": {},
   "source": [
    "# Lab 10\n",
    "\n",
    "## Part 1: an RNN by hand\n",
    "Some \"quoted\" words."
   ]
  },
  {
   "cell_type": "code",
   "execution_count": 1,
   "metadata": {},
   "outputs": [],
   "source": [
    "import torch\n",
    "# a comment, not a heading\n",
    "h = torch.zeros(3)"
   ]
  }
 ],
 "metadata": {},
 "nbformat": 4,
 "nbformat_minor": 5
}
"###;
    let chunks = chunk_text(Path::new("lab10.ipynb"), notebook);
    let found = chunks
        .iter()
        .map(|chunk| {
            (
                chunk.line_start,
                chunk.line_end,
                chunk.structural_path.clone(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [
            (7, 8, Some("Lab 10".into())),
            (9, 10, Some("Lab 10 > Part 1: an RNN by hand".into())),
            (19, 21, Some("Lab 10 > Part 1: an RNN by hand".into())),
        ]
    );
    assert_eq!(
        chunks[2].kind,
        ChunkKind::Fallback,
        "a code cell continues its section"
    );
    let lines = notebook.lines().collect::<Vec<_>>();
    assert!(lines[8].contains("Part 1"));
    assert!(lines[18].contains("import torch"));
    assert!(chunks[1].body.contains("Some \"quoted\" words."));
    assert!(chunks[2].body.contains("h = torch.zeros(3)"));
    assert!(!chunks[2].body.contains("\\n"));

    let minified = notebook.replace('\n', "");
    let one_line = headings("lab10.ipynb", &minified);
    assert_eq!(
        one_line,
        [
            (1, 1, Some("Lab 10".into()), ChunkKind::Heading),
            (
                1,
                1,
                Some("Lab 10 > Part 1: an RNN by hand".into()),
                ChunkKind::Heading
            ),
            (
                1,
                1,
                Some("Lab 10 > Part 1: an RNN by hand".into()),
                ChunkKind::Fallback
            ),
        ]
    );

    for not_a_notebook in [
        "{\"worksheets\": []}\n",
        "{\"cells\": [{\"source\": 3}]}\n",
        "[1, 2]\n",
    ] {
        let fallback = chunk_text(Path::new("old.ipynb"), not_a_notebook);
        assert!(
            fallback
                .iter()
                .all(|chunk| chunk.kind == ChunkKind::Fallback && chunk.structural_path.is_none()),
            "{not_a_notebook}"
        );
        assert_eq!(fallback[0].body, not_a_notebook);
    }
}

#[test]
fn only_the_first_chunk_of_a_long_section_starts_it() {
    let body = (0..300)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let markdown = format!("# Long\n{body}# Long\nshort\n");
    let found = headings("long.md", &markdown);
    let kinds = found
        .iter()
        .map(|(_, _, path, kind)| (path.as_deref() == Some("Long"), *kind))
        .collect::<Vec<_>>();
    assert_eq!(kinds[0], (true, ChunkKind::Heading));
    assert!(
        kinds[1..kinds.len() - 1]
            .iter()
            .all(|kind| *kind == (true, ChunkKind::Fallback))
    );
    assert_eq!(kinds.last(), Some(&(true, ChunkKind::Heading)));
}

fn holding<'a>(chunks: &'a [super::ChunkDraft], needle: &str) -> Vec<&'a super::ChunkDraft> {
    chunks
        .iter()
        .filter(|chunk| chunk.body.contains(needle))
        .collect()
}

#[test]
fn course_notes_in_markdown_keep_tables_code_and_display_math_whole() {
    let filler = (1..=108)
        .map(|line| format!("Sentence {line} about the sampling distribution.\n"))
        .collect::<String>();
    let table = (1..=30)
        .map(|row| format!("| estimator {row} | {row}/n | consistent |\n"))
        .collect::<String>();
    let notes = format!(
        "---\ntitle: Week 3\nformat: html\n---\n\n\
         Week 3: Estimation\n==================\n\n\
         Inline math $\\mathbb{{E}}[\\hat\\theta_n] = \\theta$ stays as written.\n\n\
         ## Point estimators\n\n\
         ### Bias and variance ###\n\n\
         {filler}\n\
         | Estimator | Bias | Note |\n|:--|--:|---|\n{table}\n\
         #### A worked case\n\n\
         $$\n\\operatorname{{MSE}}(\\hat\\theta) = \\operatorname{{Var}}(\\hat\\theta)\n  + \\operatorname{{Bias}}(\\hat\\theta)^2\n$$\n\n\
         ```r\n# simulate, not a heading\nmean(rnorm(100))\n```\n\n\
         ## Interval estimators\n\n\
         > # A quoted heading stays inside its quote\n\n\
         closing words\n"
    );
    for name in ["week3.md", "week3.qmd"] {
        let chunks = chunk_text(Path::new(name), &notes);
        let paths = chunks
            .iter()
            .map(|chunk| {
                (
                    chunk.line_start,
                    chunk.structural_path.as_deref(),
                    chunk.kind,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            paths,
            [
                (1, None, ChunkKind::Fallback),
                (6, Some("Week 3: Estimation"), ChunkKind::Heading),
                (
                    11,
                    Some("Week 3: Estimation > Point estimators"),
                    ChunkKind::Heading
                ),
                (
                    13,
                    Some("Week 3: Estimation > Point estimators > Bias and variance"),
                    ChunkKind::Heading
                ),
                (
                    124,
                    Some("Week 3: Estimation > Point estimators > Bias and variance"),
                    ChunkKind::Fallback
                ),
                (
                    157,
                    Some(
                        "Week 3: Estimation > Point estimators > Bias and variance > A worked case"
                    ),
                    ChunkKind::Heading
                ),
                (
                    169,
                    Some("Week 3: Estimation > Interval estimators"),
                    ChunkKind::Heading
                ),
            ],
            "{name}"
        );
        let with_header = holding(&chunks, "| Estimator | Bias | Note |");
        assert_eq!(with_header.len(), 1, "{name}");
        assert!(
            with_header[0]
                .body
                .starts_with("| Estimator | Bias | Note |")
        );
        assert!(
            with_header[0]
                .body
                .contains("| estimator 30 | 30/n | consistent |")
        );
        assert_eq!(holding(&chunks, "| estimator 1 |").len(), 1, "{name}");
        let math = holding(&chunks, "\\operatorname{MSE}");
        assert_eq!(math.len(), 1, "{name}");
        assert!(math[0].body.contains(
            "$$\n\\operatorname{MSE}(\\hat\\theta) = \\operatorname{Var}(\\hat\\theta)\n  + \\operatorname{Bias}(\\hat\\theta)^2\n$$\n"
        ));
        assert!(
            math[0]
                .body
                .contains("```r\n# simulate, not a heading\nmean(rnorm(100))\n```\n")
        );
        assert!(
            chunks[1]
                .body
                .contains("$\\mathbb{E}[\\hat\\theta_n] = \\theta$")
        );
        let lines = notes.lines().collect::<Vec<_>>();
        for chunk in &chunks {
            let first = chunk.body.lines().next().unwrap();
            assert_eq!(lines[chunk.line_start as usize - 1], first, "{name}");
            let last = chunk.body.lines().last().unwrap();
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
    let chunks = chunk_text(Path::new("data.md"), &markdown);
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
    let chunks = chunk_text(Path::new("tut04.ipynb"), notebook);
    let found = chunks
        .iter()
        .map(|chunk| {
            (
                chunk.line_start,
                chunk.line_end,
                chunk.structural_path.as_deref(),
                chunk.kind,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [
            (
                7,
                8,
                Some("Tutorial 4: Gradient descent"),
                ChunkKind::Heading
            ),
            (
                9,
                17,
                Some("Tutorial 4: Gradient descent > Setup"),
                ChunkKind::Heading
            ),
            (
                29,
                59,
                Some("Tutorial 4: Gradient descent > Setup"),
                ChunkKind::Fallback
            ),
            (
                65,
                65,
                Some("Tutorial 4: Gradient descent > Questions"),
                ChunkKind::Heading
            ),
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
    let chunks = chunk_text(Path::new("train.ipynb"), &notebook);
    let total = chunks.iter().map(|chunk| chunk.body.len()).sum::<usize>();
    assert!(chunks[0].body.starts_with("train()\nepoch 0 loss 0.5\n"));
    assert!(total <= 2 * MAX_CHUNK_BYTES, "{total}");
    assert!(holding(&chunks, "epoch 3999 ").is_empty());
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
    let chunks = chunk_text(Path::new("lecture5.tex"), &tex);
    let found = chunks
        .iter()
        .map(|chunk| {
            (
                chunk.line_start,
                chunk.structural_path.as_deref(),
                chunk.kind,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [
            (1, None, ChunkKind::Fallback),
            (4, Some("Sufficient statistics"), ChunkKind::Heading),
            (
                6,
                Some("Sufficient statistics > The factorization theorem"),
                ChunkKind::Heading
            ),
            (
                121,
                Some("Sufficient statistics > The factorization theorem"),
                ChunkKind::Fallback
            ),
            (
                135,
                Some("Sufficient statistics > Completeness"),
                ChunkKind::Heading
            ),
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
    let chunks = chunk_text(Path::new("plain.tex"), &tex);
    assert_eq!(
        chunks
            .iter()
            .map(|chunk| (chunk.line_start, chunk.line_end))
            .collect::<Vec<_>>(),
        [(1, 115), (108, 138)]
    );
    assert!(!chunks[0].body.contains("\\begin{align}"));
    assert!(
        chunks[1]
            .body
            .contains("plain line 115\n\\begin{align}\na_{1}")
    );
    assert!(chunks[1].body.contains("\\end{align}\nafter\n"));
}
