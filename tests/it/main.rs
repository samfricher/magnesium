#![expect(
    clippy::unwrap_used,
    reason = "a test stops at the first thing that is not there"
)]
#![expect(
    clippy::needless_pass_by_value,
    reason = "a test hands over the JSON it writes in place"
)]

mod support;

mod asides;
mod carried_on;
mod closing;
#[cfg(unix)]
mod codex;
mod course_map;
mod disputes;
mod home;
mod info;
mod init;
mod lifecycle;
mod marks;
mod mcp_headless;
mod messages;
mod noticed;
mod paper_build;
mod record;
mod replies;
mod schedule;
mod searchable;
mod security;
mod sessions;
mod source_catch_up;
mod source_search;
mod sources_view;
mod standing;
