use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};

use crate::{
    adapter, attempts, closing, course_map, diagnostics, digest, hooks, lesson, mcp, record,
    retrieval, workspace,
};

const AS_OF: &str = "This time (RFC 3339, such as 2026-11-21T14:00:00-05:00)";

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

fn flag(name: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .help(help)
        .action(ArgAction::SetTrue)
}

fn option(name: &'static str, value: &'static str, help: &'static str) -> Arg {
    Arg::new(name).long(name).value_name(value).help(help)
}

fn number(name: &'static str) -> Arg {
    Arg::new(name).long(name).value_parser(value_parser!(i64))
}

fn host_args(command: Command) -> Command {
    command
        .arg(Arg::new("plugin-version").long("plugin-version"))
        .arg(Arg::new("adapter-protocol-version").long("adapter-protocol-version"))
        .arg(option(
            "host-kind",
            "HOST_KIND",
            "The host whose plugin runs this; only claude is supported",
        ))
}

fn public() -> [Command; 9] {
    let json = |help| flag("json", help);
    let target = || {
        option(
            "target",
            "TARGET",
            "The test or goal, by its folder name under Study/",
        )
    };
    [
        Command::new("init")
            .about("Initialize Magnesium in a workspace")
            .arg(Arg::new("path").value_name("PATH").value_parser(value_parser!(PathBuf)))
            .arg(json("Emit stable machine-readable workspace status")),
        Command::new("info")
            .about("Report passive Magnesium status")
            .arg(json("Print the status as JSON on one line instead of pretty-printed")),
        Command::new("digest").about(
            "Summarize this study folder and its learner record without changing them",
        ),
        Command::new("attempts")
            .about("List every answer the tutor marked, with its question, mark, date, help and confidence")
            .arg(json("Print the answers as JSON instead of text")),
        Command::new("lesson")
            .about("Show the lesson a conversation is in: what it is for, the day it was last studied and the task open now")
            .arg(option(
                "conversation",
                "ID",
                "The Claude Code conversation's id; without it, the folder's most recently changed lesson",
            ))
            .arg(json("Print the lesson as JSON instead of text")),
        Command::new("map")
            .about("Show the course map for a test or goal: every item in scope, what each uses, and what was never asked")
            .arg(target())
            .arg(option("as-of", "TIME", AS_OF).long_help(
                "Print the test date, hours, cuts and other facts as the map held them at this time (RFC 3339, such as 2026-11-21T14:00:00-05:00), instead of the map as it is now",
            ))
            .arg(json("Print the map as JSON, with every item in scope, instead of text"))
            .arg(flag("write-pages", "Write map.md and plan.md again from the map before printing")),
        Command::new("schedule")
            .about("Show the ask-again list for a test or goal: what is due, each item's passes and last result, and the order they are asked in")
            .arg(target())
            .arg(option("as-of", "TIME", AS_OF))
            .arg(json("Print the schedule as JSON, with every item, instead of text")),
        Command::new("closing")
            .about("Show what today earned and when each skill answered today can count next, as a sitting's end shows it")
            .arg(json("Print the lines, their facts and the current sitting as JSON instead of text")),
        Command::new("searchable")
            .about("Report whether the tutor's source search will read each named file, and why not")
            .arg(
                Arg::new("paths")
                    .value_name("PATH")
                    .value_parser(value_parser!(PathBuf))
                    .num_args(1..)
                    .required(true)
                    .help("Files in this study folder, from its root or from where you are"),
            )
            .arg(json("Print the answers as JSON instead of text")),
    ]
}

fn internal() -> Command {
    Command::new("_internal")
        .hide(true)
        .subcommand_required(true)
        .subcommands([
            host_args(Command::new("mcp-server")),
            Command::new("extract-pdf"),
            Command::new("index"),
            Command::new("strike")
                .arg(number("line").required_unless_present("explained"))
                .arg(number("explained").requires("item").conflicts_with("line"))
                .arg(Arg::new("item").long("item"))
                .arg(flag("back", "")),
            Command::new("message").arg(Arg::new("event").long("event").required(true)),
            Command::new("standing")
                .arg(Arg::new("add").long("add").allow_hyphen_values(true))
                .arg(Arg::new("end").long("end").conflicts_with("add"))
                .arg(
                    Arg::new("move")
                        .long("move")
                        .conflicts_with_all(["add", "end"]),
                )
                .arg(flag("every-course", "")),
            Command::new("strike-answer")
                .arg(flag("back", ""))
                .arg(Arg::new("answer").required(true)),
            host_args(Command::new("hook")).arg(Arg::new("event").required(true).value_parser([
                "session-start",
                "user-prompt-submit",
                "stop",
                "session-end",
            ])),
        ])
}

fn command() -> Command {
    let version: &'static str =
        Box::leak(version_text(option_env!("MAGNESIUM_BUILD_COMMIT")).into_boxed_str());
    Command::new("magnesium")
        .version(version)
        .about("Local workspace-attached learning support for the individual human learner")
        .disable_help_subcommand(true)
        .arg_required_else_help(true)
        .subcommands(public())
        .subcommand(
            Command::new("adapter")
                .hide(true)
                .subcommand_required(true)
                .subcommand(
                    Command::new("call")
                        .arg(
                            Arg::new("operation")
                                .required(true)
                                .value_parser(mcp::catalog::TOOLS),
                        )
                        .arg(
                            Arg::new("protocol-version")
                                .long("protocol-version")
                                .required(true)
                                .value_parser(value_parser!(u64)),
                        )
                        .arg(option("json-input", "FILE_OR_DASH", "").required(true)),
                ),
        )
        .subcommand(internal())
}

pub fn run() -> ExitCode {
    let matches = command().get_matches();
    let Some((name, given)) = matches.subcommand() else {
        return ExitCode::SUCCESS;
    };
    let text = |name: &str| given.get_one::<String>(name).map(String::as_str);
    let json = || given.get_flag("json");
    match name {
        "init" => {
            let path = given.get_one::<PathBuf>("path").map(PathBuf::as_path);
            if json() {
                workspace::run_init_json(path)
            } else {
                workspace::run_init(path)
            }
        }
        "info" => diagnostics::print_info(json()),
        "digest" => digest::print_digest(),
        "attempts" => attempts::print_attempts(json()),
        "lesson" => lesson::print_lesson(text("conversation"), json()),
        "map" => course_map::print_map(
            text("target"),
            text("as-of"),
            json(),
            given.get_flag("write-pages"),
        ),
        "schedule" => record::print_schedule(text("target"), text("as-of"), json()),
        "closing" => closing::print_closing(json()),
        "searchable" => {
            let paths: Vec<PathBuf> = given
                .get_many("paths")
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            retrieval::run_searchable(&paths, json())
        }
        _ => match given.subcommand() {
            Some((name, given)) => run_internal(name, given),
            None => ExitCode::from(2),
        },
    }
}

fn run_internal(name: &str, given: &ArgMatches) -> ExitCode {
    let text = |name: &str| given.get_one::<String>(name).map(String::as_str);
    let needed = |name: &str| text(name).expect("clap requires it");
    let number = |name: &str| given.get_one::<i64>(name).copied();
    let owned = |name: &str| given.get_one::<String>(name).cloned();
    match name {
        "call" => adapter::cli::run_cli_call(
            needed("operation"),
            *given.get_one("protocol-version").expect("clap requires it"),
            needed("json-input"),
        ),
        "mcp-server" => mcp::run(
            owned("plugin-version"),
            owned("adapter-protocol-version"),
            owned("host-kind"),
        ),
        "extract-pdf" => retrieval::run_pdf_extractor(),
        "index" => retrieval::run_index(),
        "strike" => record::by_hand(|workspace, now_ms| {
            record::strike_by_hand(
                workspace,
                number("line"),
                number("explained").zip(owned("item")),
                !given.get_flag("back"),
                now_ms,
            )
        }),
        "message" => {
            record::by_hand(|workspace, _| record::message_by_hand(workspace, needed("event")))
        }
        "standing" => record::by_hand(|workspace, now_ms| {
            record::standing_by_hand(
                workspace,
                text("add"),
                text("end"),
                text("move"),
                given.get_flag("every-course"),
                now_ms,
            )
        }),
        "strike-answer" => record::print_strike(needed("answer"), !given.get_flag("back")),
        _ => hooks::run(
            needed("event"),
            owned("plugin-version"),
            owned("adapter-protocol-version"),
            owned("host-kind"),
        ),
    }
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
