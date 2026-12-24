mod support;

mod asides;
mod carried_on;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod checks;
mod closing;
mod course_map;
mod digest;
mod info;
mod init;
mod lifecycle;
mod mcp_headless;
mod noticed;
mod paper_build;
mod pass_receipts;
mod record;
mod searchable;
mod security;
mod sessions;
mod sittings;
mod source_catch_up;
mod source_search_concurrency;
mod sources_view;
mod strikes;
mod talk_and_lesson;
mod talk_turns;
