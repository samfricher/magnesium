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
        Ok(value) if as_json => println!("{value:#}"),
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

fn number(name: &'static str) -> Arg {
    Arg::new(name).long(name).value_parser(value_parser!(i64))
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
            Command::new("mcp-server"),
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
    let Some((name, given)) = matches.subcommand() else {
        return ExitCode::SUCCESS;
    };
    let text = |name: &str| given.get_one::<String>(name).map(String::as_str);
    let json = || given.get_flag("json");
    match name {
        "init" => workspace::run_init(given.get_one::<PathBuf>("path"), json()),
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
        "call" => adapter::run_cli_call(needed("operation")),
        "mcp-server" => mcp::run(),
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
        _ => hooks::run(),
    }
}
