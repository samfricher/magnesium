#![forbid(unsafe_code)]

mod adapter;
mod attempts;
mod cli;
mod closing;
mod compute;
mod course_map;
mod diagnostics;
mod digest;
mod export;
mod hooks;
mod ids;
mod just_checks;
pub(crate) mod learner;
mod lesson;
mod mcp;
mod pass_receipts;
mod practice;
mod problems;
mod progress;
mod readings;
mod record;
mod request;
mod retrieval;
mod sittings;
mod study_day;
mod update;
mod workspace;

use std::path::PathBuf;
use std::process::ExitCode;

use cli::command;
pub fn run() -> ExitCode {
    match command().get_matches().subcommand() {
        Some(("init", matches)) => {
            let path = matches.get_one::<PathBuf>("path").map(PathBuf::as_path);
            let json = matches.get_flag("json");
            let upgrade = matches.get_flag("upgrade-instructions");
            {
                if json {
                    workspace::run_init_json(path, upgrade)
                } else {
                    workspace::run_init(path, upgrade)
                }
            }
        }
        Some(("update", _)) => update::run(),
        Some(("info", matches)) => {
            let json = matches.get_flag("json");
            diagnostics::print_info(json)
        }
        Some(("digest", _)) => digest::print_digest(),
        Some(("attempts", matches)) => attempts::print_attempts(matches.get_flag("json")),
        Some(("lesson", matches)) => lesson::print_lesson(
            matches
                .get_one::<String>("conversation")
                .map(String::as_str),
            matches.get_flag("json"),
        ),
        Some(("progress", matches)) => progress::print_progress(matches.get_flag("json")),
        Some(("map", matches)) => course_map::print_map(
            matches.get_one::<String>("target").map(String::as_str),
            matches.get_one::<String>("as-of").map(String::as_str),
            matches.get_flag("json"),
            matches.get_flag("write-pages"),
        ),
        Some(("schedule", matches)) => record::print_schedule(
            matches.get_one::<String>("target").map(String::as_str),
            matches.get_one::<String>("as-of").map(String::as_str),
            matches.get_flag("json"),
            matches.get_flag("fit"),
        ),
        Some(("closing", matches)) => closing::print_closing(matches.get_flag("json")),
        Some(("metrics", matches)) => record::print_metrics(matches.get_flag("json")),
        Some(("searchable", matches)) => {
            let paths: Vec<PathBuf> = matches
                .get_many::<PathBuf>("paths")
                .map(|paths| paths.cloned().collect())
                .unwrap_or_default();
            retrieval::run_searchable(&paths, matches.get_flag("json"))
        }
        Some(("core-rules", matches)) => {
            let on = matches.get_one::<String>("state").map(String::as_str) == Some("on");
            adapter::set_core_rules(on)
        }
        Some(("opener", matches)) => {
            let mode = matches
                .get_one::<String>("state")
                .and_then(|state| workspace::OpenerMode::parse(state))
                .expect("clap validates the opener state");
            sittings::set_opener(mode)
        }
        Some(("export", matches)) => {
            let destination = matches
                .get_one::<PathBuf>("destination")
                .expect("clap requires export destination");
            let format = matches
                .get_one::<String>("format")
                .map(String::as_str)
                .unwrap_or("dir");
            let include_source_copies = matches.get_flag("include-source-copies");
            let overwrite = matches.get_flag("overwrite");
            export::run(destination, format, include_source_copies, overwrite)
        }
        Some(("memory", matches)) => {
            let result = (|| -> Result<serde_json::Value, String> {
                let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
                let workspace::WorkspaceResolution::Active(resolved) =
                    workspace::resolve_initialized(&cwd).map_err(|e| e.to_string())?
                else {
                    return Err("Magnesium workspace is not initialized".into());
                };
                match matches.subcommand() {
                    Some(("reindex", _)) => {
                        let store = learner::LearnerStore::open(
                            resolved.store_path(),
                            resolved.workspace_id(),
                        )
                        .map_err(|e| e.to_string())?;
                        learner::search::reindex(store.connection()).map_err(|e| e.to_string())?;
                        Ok(
                            serde_json::json!({"status":"reindexed","workspace_id":resolved.workspace_id()}),
                        )
                    }
                    _ => Err("unknown memory operation".into()),
                }
            })();
            match result {
                Ok(value) => {
                    println!("{value}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("magnesium: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(("adapter", matches)) => match matches.subcommand() {
            Some(("call", call_matches)) => {
                let operation = call_matches
                    .get_one::<String>("operation")
                    .expect("clap requires operation");
                let protocol_version = *call_matches
                    .get_one::<u64>("protocol-version")
                    .expect("clap requires protocol-version");
                let json_input = call_matches
                    .get_one::<String>("json-input")
                    .expect("clap requires json-input");
                adapter::cli::run_cli_call(operation, protocol_version, json_input)
            }
            _ => ExitCode::from(2),
        },
        Some(("_internal", matches)) => match matches.subcommand() {
            Some(("mcp-server", matches)) => mcp::run(
                matches.get_one::<String>("plugin-version").cloned(),
                matches
                    .get_one::<String>("adapter-protocol-version")
                    .cloned(),
                matches.get_one::<String>("host-kind").cloned(),
            ),
            Some(("extract-pdf", _)) => retrieval::run_pdf_extractor(),
            Some(("index", _)) => retrieval::run_index(),
            Some(("strike", matches)) => record::by_hand(|workspace, now_ms| {
                record::strike_by_hand(
                    workspace,
                    matches.get_one::<i64>("line").copied(),
                    matches
                        .get_one::<i64>("explained")
                        .copied()
                        .zip(matches.get_one::<String>("item").cloned()),
                    !matches.get_flag("back"),
                    now_ms,
                )
            }),
            Some(("message", matches)) => record::by_hand(|workspace, _| {
                record::message_by_hand(
                    workspace,
                    matches
                        .get_one::<String>("event")
                        .expect("clap requires the event"),
                )
            }),
            Some(("standing", matches)) => record::by_hand(|workspace, now_ms| {
                let named = |name: &str| matches.get_one::<String>(name).map(String::as_str);
                record::standing_by_hand(
                    workspace,
                    named("add"),
                    named("end"),
                    named("move"),
                    matches.get_flag("every-course"),
                    now_ms,
                )
            }),
            Some(("strike-answer", matches)) => record::print_strike(
                matches
                    .get_one::<String>("answer")
                    .expect("clap requires the answer"),
                !matches.get_flag("back"),
            ),
            Some(("hook", hook_matches)) => {
                let event = hook_matches
                    .get_one::<String>("event")
                    .expect("clap requires the hook event");
                let plugin_version = hook_matches.get_one::<String>("plugin-version").cloned();
                let protocol_version = hook_matches
                    .get_one::<String>("adapter-protocol-version")
                    .cloned();
                let host_kind = hook_matches.get_one::<String>("host-kind").cloned();
                hooks::run(event, plugin_version, protocol_version, host_kind)
            }
            _ => ExitCode::from(2),
        },
        None => ExitCode::SUCCESS,
        Some(_) => ExitCode::from(2),
    }
}
