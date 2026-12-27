use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use serde_json::Value;

use crate::{
    adapter, attempts, closing, course_map, diagnostics, digest, hooks, lesson, mcp, record,
    retrieval, workspace,
};

const AS_OF: &str = "This time (RFC 3339, such as 2026-11-21T14:00:00-05:00)";

pub(crate) fn show(
    found: Result<Value, String>,
    as_json: bool,
    text: impl FnOnce(&Value) -> String,
) -> ExitCode {
    match found {
        Ok(value) if as_json => {
            let whole = format!("{value:#}\n");
            print!("{whole}");
        }
        Ok(value) => print!("{}", text(&value)),
        Err(error) => {
            eprintln!("magnesium: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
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
            .arg(json("Print the map as JSON, with every item in scope, instead of text")),
        Command::new("schedule")
            .about("Show the ask-again list for a test or goal: what is due, each item's passes and last result, and the order they are asked in")
            .arg(target())
            .arg(json("Print the schedule as JSON, with every item, instead of text")),
        Command::new("closing")
            .about("Show what today earned and when each skill answered today can count next, as a sitting's end shows it")
            .arg(json("Print the lines and the current sitting as JSON instead of text")),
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
            Command::new("mcp-server"),
            Command::new("extract-pdf").arg(
                Arg::new("seconds")
                    .default_value("15")
                    .value_parser(clap::value_parser!(u32)),
            ),
            Command::new("index"),
            Command::new("message").arg(Arg::new("event").long("event").required(true)),
            Command::new("home"),
            Command::new("reply").arg(Arg::new("lesson").long("lesson").required(true)),
            Command::new("map").arg(Arg::new("target").long("target")),
            Command::new("standing")
                .arg(Arg::new("add").long("add").allow_hyphen_values(true))
                .arg(Arg::new("end").long("end").conflicts_with("add"))
                .arg(
                    Arg::new("move")
                        .long("move")
                        .conflicts_with_all(["add", "end"]),
                )
                .arg(flag("every-course", ""))
                .arg(flag("no-checks", "")),
            Command::new("hook").allow_external_subcommands(true),
        ])
}

fn command() -> Command {
    let version = env!("CARGO_PKG_VERSION");
    let commit = option_env!("MAGNESIUM_BUILD_COMMIT").map_or("", str::trim);
    Command::new("magnesium")
        .version(match commit {
            "" => version,
            commit => format!("{version}+{commit}").leak(),
        })
        .about("Local workspace-attached learning support for the individual human learner")
        .disable_help_subcommand(true)
        .arg_required_else_help(true)
        .subcommands(public())
        .subcommand(
            Command::new("adapter")
                .hide(true)
                .subcommand_required(true)
                .subcommand(
                    Command::new("call").arg(
                        Arg::new("operation")
                            .required(true)
                            .value_parser(mcp::catalog::TOOLS),
                    ),
                ),
        )
        .subcommand(internal())
}

pub fn run() -> ExitCode {
    let matches = command().get_matches();
    let (name, given) = matches.subcommand().expect("clap requires it");
    let text = |name: &str| given.get_one::<String>(name).map(String::as_str);
    let json = || given.get_flag("json");
    match name {
        "init" => workspace::run_init(given.get_one::<PathBuf>("path"), json()),
        "info" => diagnostics::print_info(json()),
        "digest" => digest::print_digest(),
        "attempts" => attempts::print_attempts(json()),
        "lesson" => lesson::print_lesson(text("conversation"), json()),
        "map" => course_map::print_map(text("target"), text("as-of"), json()),
        "schedule" => record::print_schedule(text("target"), json()),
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
    match name {
        "call" => adapter::run_cli_call(needed("operation")),
        "mcp-server" => mcp::run(),
        "extract-pdf" => {
            retrieval::run_pdf_extractor(*given.get_one("seconds").expect("clap fills it in"))
        }
        "index" => retrieval::run_index(),
        "message" => {
            record::by_hand(|workspace, _| record::message_by_hand(workspace, needed("event")))
        }
        "home" => digest::print_for_window(),
        "reply" => {
            record::by_hand(|workspace, _| digest::after_a_reply(workspace, needed("lesson")))
        }
        "map" => record::by_hand(|workspace, _| course_map::for_window(workspace, text("target"))),
        "standing" => record::by_hand(|workspace, now_ms| {
            record::standing_by_hand(
                workspace,
                text("add"),
                text("end"),
                text("move"),
                given.get_flag("every-course"),
                given.get_flag("no-checks"),
                now_ms,
            )
        }),
        _ => hooks::run(),
    }
}
