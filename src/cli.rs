use std::path::PathBuf;

use clap::{Arg, ArgAction, Command as ClapCommand, value_parser};

const PUBLIC_COMMANDS: [(&str, &str); 16] = [
    ("init", "Initialize Magnesium in a workspace"),
    (
        "update",
        "Refresh installed host plugins and show how to update Magnesium",
    ),
    ("info", "Report passive Magnesium status"),
    (
        "digest",
        "Summarize this study folder and its learner record without changing them",
    ),
    (
        "attempts",
        "List every answer the tutor marked, with its question, mark, date, help and confidence",
    ),
    (
        "lesson",
        "Show the lesson a conversation is in: its goal, steps, status and the task open now",
    ),
    (
        "progress",
        "Show, for each test on the course map, the days each idea has a pass on, what is due, and the days with a marked answer",
    ),
    (
        "map",
        "Show the course map for a test or goal: every item in scope, what each uses, and what was never asked",
    ),
    (
        "schedule",
        "Show the ask-again list for a test or goal: what is due, each item's passes and last result, and the order they are asked in",
    ),
    (
        "closing",
        "Show what today earned and when each skill answered today can count next, as a sitting's end shows it",
    ),
    (
        "metrics",
        "Show how well sureness matches marks, how well the forecast predicts recall, how often the tutor gave a solution unasked or a check caught a mark, and the days studied",
    ),
    (
        "searchable",
        "Report whether the tutor's source search will read each named file, and why not",
    ),
    (
        "export",
        "Export a readable, scope-safe copy of the record of answers and the course map",
    ),
    ("memory", "Maintain workspace learner-memory search"),
    (
        "core-rules",
        "Turn on or off the core teaching rules the runtime restates after a compaction",
    ),
    (
        "opener",
        "Turn on or off the quick checks and paper redos that open each sitting",
    ),
];

fn version_text(commit: Option<&str>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    match commit.map(str::trim) {
        Some(commit)
            if !commit.is_empty()
                && commit
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') =>
        {
            format!("{version}+{commit}")
        }
        _ => version.to_owned(),
    }
}

pub(crate) fn command() -> ClapCommand {
    let version: &'static str =
        Box::leak(version_text(option_env!("MAGNESIUM_BUILD_COMMIT")).into_boxed_str());
    let public = PUBLIC_COMMANDS.into_iter().fold(
        ClapCommand::new("magnesium")
            .version(version)
            .about("Local workspace-attached learning support for the individual human learner")
            .disable_help_subcommand(true)
            .arg_required_else_help(true),
        |command, (name, about)| {
            let subcommand = ClapCommand::new(name).about(about);
            let subcommand = if name == "init" {
                subcommand
                    .arg(
                        Arg::new("path")
                            .value_name("PATH")
                            .value_parser(value_parser!(PathBuf)),
                    )
                    .arg(
                        Arg::new("json")
                            .long("json")
                            .help("Emit stable machine-readable workspace status")
                            .action(ArgAction::SetTrue),
                    )
                    .arg(
                        Arg::new("upgrade-instructions")
                            .long("upgrade-instructions")
                            .help("Switch a workspace set up by an earlier Magnesium version to this version's teaching instructions; unedited earlier instructions are kept on disk")
                            .action(ArgAction::SetTrue),
                    )
            } else if name == "info"
                || name == "attempts"
                || name == "progress"
                || name == "closing"
                || name == "metrics"
            {
                subcommand.arg(
                    Arg::new("json")
                        .long("json")
                        .help(match name {
                            "info" => "Print the status as JSON on one line instead of pretty-printed",
                            "attempts" => "Print the answers as JSON instead of text",
                            "closing" => "Print the lines, their facts and the current sitting as JSON instead of text",
                            "metrics" => "Print every count and score as JSON instead of text",
                            _ => "Print the tests, their ideas, what is due and the days as JSON instead of text",
                        })
                        .action(ArgAction::SetTrue),
                )
            } else if name == "map" {
                subcommand
                    .arg(
                        Arg::new("target")
                            .long("target")
                            .value_name("TARGET")
                            .help("The test or goal, by its folder name under Study/"),
                    )
                    .arg(
                        Arg::new("as-of")
                            .long("as-of")
                            .value_name("TIME")
                            .help("Print the test date, hours, cuts and other facts as the map held them at this time (RFC 3339, such as 2026-11-21T14:00:00-05:00), instead of the map as it is now"),
                    )
                    .arg(
                        Arg::new("json")
                            .long("json")
                            .help("Print the map as JSON, with every item in scope, instead of text")
                            .action(ArgAction::SetTrue),
                    )
                    .arg(
                        Arg::new("write-pages")
                            .long("write-pages")
                            .help("Write map.md and plan.md again from the map before printing")
                            .action(ArgAction::SetTrue),
                    )
            } else if name == "schedule" {
                subcommand
                    .arg(
                        Arg::new("target")
                            .long("target")
                            .value_name("TARGET")
                            .help("The test or goal, by its folder name under Study/; without it, the one the last turn used"),
                    )
                    .arg(
                        Arg::new("as-of")
                            .long("as-of")
                            .value_name("TIME")
                            .help("Work the schedule out as it stood at this time (RFC 3339, such as 2026-11-21T14:00:00-05:00), from the record up to then"),
                    )
                    .arg(
                        Arg::new("json")
                            .long("json")
                            .help("Print the schedule as JSON, with every item, instead of text")
                            .action(ArgAction::SetTrue),
                    )
                    .arg(
                        Arg::new("fit")
                            .long("fit")
                            .help("First fit the spacing weights to this record's own checks; they replace the standard ones only if they predict the latest fifth of the checks better")
                            .conflicts_with("as-of")
                            .action(ArgAction::SetTrue),
                    )
            } else if name == "lesson" {
                subcommand
                    .arg(
                        Arg::new("conversation")
                            .long("conversation")
                            .value_name("ID")
                            .help("The Claude Code conversation's id; without it, the folder's most recently changed lesson"),
                    )
                    .arg(
                        Arg::new("json")
                            .long("json")
                            .help("Print the lesson as JSON instead of text")
                            .action(ArgAction::SetTrue),
                    )
            } else if name == "searchable" {
                subcommand
                    .arg(
                        Arg::new("paths")
                            .value_name("PATH")
                            .value_parser(value_parser!(PathBuf))
                            .num_args(1..)
                            .required(true)
                            .help("Files in this study folder, from its root or from where you are"),
                    )
                    .arg(
                        Arg::new("json")
                            .long("json")
                            .help("Print the answers as JSON instead of text")
                            .action(ArgAction::SetTrue),
                    )
            } else if name == "export" {
                subcommand
                    .arg(
                        Arg::new("destination")
                            .value_name("DESTINATION")
                            .value_parser(value_parser!(PathBuf))
                            .required(true),
                    )
                    .arg(
                        Arg::new("format")
                            .long("format")
                            .value_name("FORMAT")
                            .value_parser(["dir", "zip"])
                            .default_value("dir"),
                    )
                    .arg(
                        Arg::new("include-source-copies")
                            .long("include-source-copies")
                            .help("Copy verified in-scope source files (default: references only)")
                            .action(ArgAction::SetTrue),
                    )
                    .arg(
                        Arg::new("overwrite")
                            .long("overwrite")
                            .help("Replace an existing destination")
                            .action(ArgAction::SetTrue),
                    )
            } else if name == "core-rules" {
                subcommand.arg(
                    Arg::new("state")
                        .value_name("STATE")
                        .value_parser(["on", "off"])
                        .required(true)
                        .help("off asks the tutor to reload its instructions after a compaction instead, as before"),
                )
            } else if name == "opener" {
                subcommand.arg(
                    Arg::new("state")
                        .value_name("STATE")
                        .value_parser(["on", "off", "block"])
                        .required(true)
                        .help("block also refuses new teaching stages until each quick check is posed or declined"),
                )
            } else if name == "memory" {
                subcommand.subcommand_required(true)
                    .subcommand(ClapCommand::new("reindex").about("Rebuild local learner-memory FTS indexes"))
            } else {
                subcommand
            };
            command.subcommand(subcommand)
        },
    );

    public
        .subcommand(
            ClapCommand::new("adapter")
                .hide(true)
                .subcommand_required(true)
                .subcommand(
                    ClapCommand::new("call")
                        .arg(
                            Arg::new("operation")
                                .required(true)
                                .value_parser(crate::mcp::catalog::CALLABLE_OPERATIONS),
                        )
                        .arg(
                            Arg::new("protocol-version")
                                .long("protocol-version")
                                .required(true)
                                .value_parser(value_parser!(u64)),
                        )
                        .arg(
                            Arg::new("json-input")
                                .long("json-input")
                                .required(true)
                                .value_name("FILE_OR_DASH"),
                        ),
                ),
        )
        .subcommand(
            ClapCommand::new("_internal")
                .hide(true)
                .subcommand_required(true)
                .subcommand(
                    ClapCommand::new("mcp-server")
                        .arg(Arg::new("plugin-version").long("plugin-version"))
                        .arg(Arg::new("adapter-protocol-version").long("adapter-protocol-version"))
                        .arg(
                            Arg::new("host-kind")
                                .long("host-kind")
                                .value_name("HOST_KIND")
                                .help("Host whose plugin launched this server; only claude is supported"),
                        ),
                )
                .subcommand(ClapCommand::new("extract-pdf"))
                .subcommand(ClapCommand::new("index"))
                .subcommand(
                    ClapCommand::new("strike")
                        .arg(
                            Arg::new("line")
                                .long("line")
                                .value_parser(value_parser!(i64))
                                .required_unless_present("explained"),
                        )
                        .arg(
                            Arg::new("explained")
                                .long("explained")
                                .value_parser(value_parser!(i64))
                                .requires("item")
                                .conflicts_with("line"),
                        )
                        .arg(Arg::new("item").long("item"))
                        .arg(Arg::new("back").long("back").action(ArgAction::SetTrue)),
                )
                .subcommand(
                    ClapCommand::new("message")
                        .arg(Arg::new("event").long("event").required(true)),
                )
                .subcommand(
                    ClapCommand::new("standing")
                        .arg(Arg::new("add").long("add").allow_hyphen_values(true))
                        .arg(Arg::new("end").long("end").conflicts_with("add"))
                        .arg(
                            Arg::new("move")
                                .long("move")
                                .conflicts_with_all(["add", "end"]),
                        )
                        .arg(
                            Arg::new("every-course")
                                .long("every-course")
                                .action(ArgAction::SetTrue),
                        ),
                )
                .subcommand(
                    ClapCommand::new("strike-answer")
                        .arg(Arg::new("back").long("back").action(ArgAction::SetTrue))
                        .arg(Arg::new("answer").required(true)),
                )
                .subcommand(
                    ClapCommand::new("hook")
                        .arg(Arg::new("plugin-version").long("plugin-version"))
                        .arg(Arg::new("adapter-protocol-version").long("adapter-protocol-version"))
                        .arg(
                            Arg::new("host-kind")
                                .long("host-kind")
                                .value_name("HOST_KIND")
                                .help("Host whose plugin runs this hook, because its event JSON carries no kind field; only claude is supported"),
                        )
                        .arg(Arg::new("event").required(true).value_parser([
                            "session-start",
                            "user-prompt-submit",
                            "stop",
                            "session-end",
                            "post-tool-use",
                            crate::hooks::RETIRED_EVENTS[0],
                            crate::hooks::RETIRED_EVENTS[1],
                        ])),
                ),
        )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_build_commit_is_build_metadata_and_anything_else_is_left_out() {
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(super::version_text(None), version);
        assert_eq!(super::version_text(Some("")), version);
        assert_eq!(
            super::version_text(Some("0123abc\n")),
            format!("{version}+0123abc")
        );
        assert_eq!(super::version_text(Some("abc def")), version);
        assert_eq!(super::version_text(Some("abc+def")), version);
    }

    #[test]
    fn a_bare_invocation_shows_the_help() {
        let error = super::command()
            .try_get_matches_from(["magnesium"])
            .expect_err("a bare invocation is not a command");
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
        );
        assert!(error.to_string().contains("Commands:"), "{error}");
    }
}
