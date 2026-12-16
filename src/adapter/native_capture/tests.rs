use super::*;
#[test]
fn standard_hmac_sha256_rfc4231_vector() {
    let mut mac = Signature::new_from_slice(&[0x0b; 20]).unwrap();
    mac.update(b"Hi There");
    assert_eq!(
        hex(&mac.finalize().into_bytes()),
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    );
}

fn fixture() -> (PathBuf, Workspace, HostContext) {
    let root = std::env::temp_dir().join(crate::learner::store::new_id("native-ticket").unwrap());
    fs::create_dir_all(root.join(crate::workspace::CONTROL_DIR)).unwrap();
    fs::write(
        root.join(crate::workspace::CONTROL_DIR).join("config.toml"),
        "schema_version = 1\nworkspace_id = \"native-ticket\"\n",
    )
    .unwrap();
    let workspace = Workspace::discover(&root).unwrap().unwrap();
    let host = HostContext {
        host_kind: "claude".into(),
        host_thread_id: "magnesium-h1:claude:conversation".into(),
    };
    (root, workspace, host)
}

#[test]
fn short_ticket_verifies_only_the_exact_current_turn_text_and_conversation() {
    for (text, altered) in [
        (
            "Teach me confidence intervals.",
            &["Teach me confidence intervals!"][..],
        ),
        (
            "I cannot identify b; \u{2212}b is not +b. π ≠ x.",
            &[
                "I can identify b; \u{2212}b is not +b. π ≠ x.",
                "I cannot identify b; -b is not +b. π ≠ x.",
            ][..],
        ),
    ] {
        let (root, workspace, host) = fixture();
        let ticket = issue(&workspace, &host, "turn-1", text, 1_000).unwrap();
        assert_eq!(ticket.len(), 32);
        assert!(ticket.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(
            issue(&workspace, &host, "turn-1", text, 2_000).unwrap(),
            ticket
        );

        let event = verify(&workspace, &host, &ticket, text, 1_500).unwrap();
        assert_eq!(event.text, text);
        assert_eq!(event.external_event_key, event_key("turn-1"));
        assert_eq!(event.occurred_at_ms, None);

        let other = HostContext {
            host_thread_id: "magnesium-h1:claude:other".into(),
            ..host.clone()
        };
        let flip = |index: usize| {
            let mut bytes = ticket.clone().into_bytes();
            bytes[index] = if bytes[index] == b'0' { b'1' } else { b'0' };
            String::from_utf8(bytes).unwrap()
        };
        let (flipped_last, flipped_middle) = (flip(31), flip(20));
        let mut rejected = vec![
            (&host, flipped_last.as_str(), text, 1_500),
            (&host, flipped_middle.as_str(), text, 1_500),
            (&host, &ticket[..31], text, 1_500),
            (&other, ticket.as_str(), text, 1_500),
            (&host, ticket.as_str(), text, 1_000 + TTL_MS + 1),
            (&host, ticket.as_str(), text, 999),
        ];
        rejected.extend(
            altered
                .iter()
                .map(|altered| (&host, ticket.as_str(), *altered, 1_500)),
        );
        for (host, ticket, text, now) in rejected {
            assert_eq!(
                verify(&workspace, host, ticket, text, now).err(),
                Some(failure())
            );
        }

        issue(&workspace, &host, "turn-2", "Next question", 3_000).unwrap();
        assert_eq!(
            verify(&workspace, &host, &ticket, text, 3_500).err(),
            Some(failure())
        );
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn the_window_opener_is_certified_as_the_goal_whichever_way_the_tutor_echoes_it() {
    let (root, workspace, host) = fixture();
    let opener = "/magnesium:learn adding fractions with different denominators";
    let goal = "adding fractions with different denominators";
    let ticket = issue(&workspace, &host, "turn-1", opener, 1_000).unwrap();
    for echo in [
        opener,
        goal,
        "/magnesium:learn  adding fractions with different denominators\n",
    ] {
        let event = verify(&workspace, &host, &ticket, echo, 1_500).unwrap();
        assert_eq!(event.text, goal, "echo {echo:?}");
    }
    assert_eq!(
        verify(&workspace, &host, &ticket, "adding fractions", 1_500).err(),
        Some(failure())
    );
    for (raw, stored) in [
        ("/magnesium:papers midterm on 3 March", "midterm on 3 March"),
        ("/magnesium:learn\n\nlimits", "limits"),
        ("/magnesium:learn", "/magnesium:learn"),
        ("/magnesium:learn   ", "/magnesium:learn"),
        ("/other:learn limits", "/other:learn limits"),
        ("/magnesium:learnlimits", "/magnesium:learnlimits"),
        ("/magnesium:Learn limits", "/magnesium:Learn limits"),
        ("why /magnesium:learn limits", "why /magnesium:learn limits"),
    ] {
        assert_eq!(learner_text(&host, raw), stored, "{raw:?}");
        assert_eq!(learner_text(&host, stored), stored, "{stored:?}");
    }
    let tool_only = HostContext {
        host_kind: "tool_only".into(),
        ..host.clone()
    };
    assert_eq!(learner_text(&tool_only, opener), opener);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn claude_paste_markup_is_certified_and_stored_as_the_learner_wrote_it() {
    let (root, workspace, host) = fixture();
    let words = "Why is E(w, b) a bowl?\n$$X^\\top X w = X^\\top t$$";
    let pasted =
        format!("\n\n<pasted_content id=\"b185\">\n{words}\n</pasted_content id=\"b185\">\n");
    let ticket = issue(&workspace, &host, "turn-1", &pasted, 1_000).unwrap();
    for echo in [words, pasted.as_str()] {
        let event = verify(&workspace, &host, &ticket, echo, 1_500).unwrap();
        assert_eq!(event.text, words);
    }
    assert_eq!(
        verify(&workspace, &host, &ticket, "Why is E(w, b) a bowl?", 1_500).err(),
        Some(failure())
    );

    for (raw, stored) in [
        (
            "Also\n\n<pasted_content id=\"9bc0\">\nX = 1\n</pasted_content id=\"9bc0\">\n\nwhy?",
            "Also\n\nX = 1\n\nwhy?",
        ),
        (
            "<pasted_content id=\"a\">\n<pasted_content id=\"b\">\nx\n</pasted_content id=\"b\">\n</pasted_content id=\"a\">",
            "x",
        ),
        (
            "<pasted_content id=\"a\">\n</pasted_content id=\"a\">\nok\n",
            "ok",
        ),
        (
            "\n\n<pasted_content id=\"c\">\n    if x:\n        return x\n</pasted_content id=\"c\">\n",
            "    if x:\n        return x",
        ),
        ("  indented\r\n\r\n", "  indented"),
        (
            "<pasted_content id=\"a\">\nx\n</pasted_content id=\"b\">",
            "<pasted_content id=\"a\">\nx\n</pasted_content id=\"b\">",
        ),
        (
            "see <pasted_content id=\"a\">\nx\n</pasted_content id=\"a\">",
            "see <pasted_content id=\"a\">\nx\n</pasted_content id=\"a\">",
        ),
        (
            "<pasted_content id=\"a b\">\nx\n</pasted_content id=\"a b\">",
            "<pasted_content id=\"a b\">\nx\n</pasted_content id=\"a b\">",
        ),
    ] {
        assert_eq!(learner_text(&host, raw), stored);
        assert_eq!(learner_text(&host, stored), stored);
    }
    let tool_only = HostContext {
        host_kind: "tool_only".into(),
        ..host.clone()
    };
    assert_eq!(learner_text(&tool_only, &pasted), pasted.as_str());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_answer_sent_from_the_windows_card_says_so_in_its_closing_block_and_only_there() {
    use crate::learner::{MessageIntent, SourceSeen};
    let host = HostContext {
        host_kind: "claude".into(),
        host_thread_id: "magnesium-h1:claude:conversation".into(),
    };
    let sent = format!("x = 2\n\n{WINDOW_SAYS}\nSent as: answer\nSource: closed");
    assert_eq!(learner_text(&host, &sent), "x = 2");
    assert_eq!(intent(&host, &sent), Some(MessageIntent::Answer));
    assert_eq!(
        said(&host, &sent).and_then(|said| said.source),
        Some(SourceSeen::Closed)
    );
    for text in [
        "x = 2\nSent as: answer".to_owned(),
        format!("{WINDOW_SAYS}\nSent as: answer\n\n{WINDOW_SAYS}"),
        format!("x = 2\n\n{WINDOW_SAYS}\nSent as: talk"),
    ] {
        assert_eq!(intent(&host, &text), None, "{text}");
    }
    let other = HostContext {
        host_kind: "tool_only".into(),
        host_thread_id: "t".into(),
    };
    assert_eq!(intent(&other, &sent), None);
}

#[test]
fn words_typed_on_the_line_while_a_task_is_open_carry_the_source_and_say_where_they_were_typed() {
    use crate::learner::SourceSeen;
    let host = HostContext {
        host_kind: "claude".into(),
        host_thread_id: "magnesium-h1:claude:conversation".into(),
    };
    let sent = format!("x = 2\n\n{WINDOW_SAYS}\nSent from: the line\nSource: peeked");
    assert_eq!(learner_text(&host, &sent), "x = 2");
    assert_eq!(
        said(&host, &sent).and_then(|said| said.source),
        Some(SourceSeen::Peeked)
    );
    assert_eq!(intent(&host, &sent), None, "the line is no label of intent");
    assert_eq!(
        said(&host, &format!("x\n\n{WINDOW_SAYS}\nSent from: the card")),
        None,
        "only the window's own words are read"
    );
}

#[test]
fn what_the_window_chose_is_read_from_its_closing_block_and_only_from_there() {
    use crate::learner::{Confidence, SourceSeen, WindowDispute, WindowSaid};
    let host = HostContext {
        host_kind: "claude".into(),
        host_thread_id: "magnesium-h1:claude:conversation".into(),
    };
    let pasted = "From my notes:\nConfidence: sure\nSource: closed\nso x = 2";
    let sent = format!("{pasted}\n\n{WINDOW_SAYS}\nConfidence: unsure\nSource: peeked");
    assert_eq!(learner_text(&host, &sent), pasted);
    assert_eq!(
        said(&host, &sent),
        Some(WindowSaid {
            confidence: Some(Confidence::Unsure),
            source: Some(SourceSeen::Peeked),
            disputes: vec![],
            expression: None,
        })
    );
    assert_eq!(said(&host, pasted), None);
    assert_eq!(learner_text(&host, pasted), pasted);

    let nothing = format!("x = 2\n\n{WINDOW_SAYS}");
    assert_eq!(learner_text(&host, &nothing), "x = 2");
    assert_eq!(said(&host, &nothing), Some(WindowSaid::default()));

    let disputed = format!(
        "I think this mark is wrong: drill one.\n\n{WINDOW_SAYS}\nMark disputed: a-1:task.d1"
    );
    assert_eq!(
        said(&host, &disputed).map(|said| said.disputes),
        Some(vec![WindowDispute {
            answer: "a-1".into(),
            item: "task.d1".into(),
        }])
    );

    let typed = format!(
        "$\\frac{{1}}{{1 + \\frac{{1}}{{x}}}}$\n\n{WINDOW_SAYS}\nSource: closed\nExpression: 1/(1 + 1/x)"
    );
    assert_eq!(learner_text(&host, &typed), "$\\frac{1}{1 + \\frac{1}{x}}$");
    assert_eq!(
        said(&host, &typed),
        Some(WindowSaid {
            confidence: None,
            source: Some(SourceSeen::Closed),
            disputes: vec![],
            expression: Some("1/(1 + 1/x)".into()),
        })
    );

    let pictured = format!(
        "the area doubles\n\n{WINDOW_SAYS}\nSource: closed\nPicture: Power of a z-test: predicted \"it rises\"; now at n = 40"
    );
    assert_eq!(learner_text(&host, &pictured), "the area doubles");
    assert_eq!(
        said(&host, &pictured).and_then(|said| said.source),
        Some(SourceSeen::Closed)
    );

    for picture in [
        format!("Picture: {WINDOW_SAYS}: now at n = 40"),
        format!("Picture: a curve: predicted \"{WINDOW_SAYS}\""),
        format!("Picture: a curve: could not be drawn (Error: {WINDOW_SAYS} Source: open)"),
        "Picture: Confidence: sure: predicted \"Mark disputed: a-9:x\"".to_owned(),
    ] {
        let sent = format!(
            "x = 2\n\n{WINDOW_SAYS}\nConfidence: unsure\nSource: closed\nMark disputed: a-1:task.d1\nExpression: x**2\n{picture}"
        );
        assert_eq!(learner_text(&host, &sent), "x = 2", "{picture}");
        assert_eq!(
            said(&host, &sent),
            Some(WindowSaid {
                confidence: Some(Confidence::Unsure),
                source: Some(SourceSeen::Closed),
                disputes: vec![WindowDispute {
                    answer: "a-1".into(),
                    item: "task.d1".into(),
                }],
                expression: Some("x**2".into()),
            }),
            "{picture}"
        );
    }

    let twice = format!("{WINDOW_SAYS}\nConfidence: sure\n\n{WINDOW_SAYS}\nSource: open");
    assert_eq!(
        learner_text(&host, &twice),
        format!("{WINDOW_SAYS}\nConfidence: sure")
    );
    assert_eq!(
        said(&host, &twice),
        Some(WindowSaid {
            confidence: None,
            source: Some(SourceSeen::Open),
            disputes: vec![],
            expression: None,
        })
    );

    for text in [
        format!("x = 2 {WINDOW_SAYS}\nSource: closed"),
        format!("x = 2\n{WINDOW_SAYS} and more\nSource: closed"),
        format!("x = 2\n\n{WINDOW_SAYS}\nSource: closed\nand then some words"),
        format!("x = 2\n\n{WINDOW_SAYS}\nConfidence: certain"),
        format!("x = 2\n\n{WINDOW_SAYS}\nMark disputed: no-item"),
    ] {
        assert_eq!(said(&host, &text), None, "{text}");
        assert_eq!(learner_text(&host, &text), text);
    }

    let other = HostContext {
        host_kind: "codex".into(),
        host_thread_id: "t".into(),
    };
    assert_eq!(said(&other, &sent), None);
    assert_eq!(learner_text(&other, &sent), sent);
}
