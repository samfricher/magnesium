#![forbid(unsafe_code)]

mod adapter;
mod asides;
mod attempts;
mod cli;
mod closing;
mod compute;
mod course_map;
mod diagnostics;
mod digest;
mod hooks;
mod ids;
mod just_checks;
mod lesson;
mod locks;
mod mcp;
mod message;
mod pass_receipts;
mod problems;
mod record;
mod request;
mod retrieval;
mod sittings;
mod sql;
mod study_day;
mod workspace;

pub use cli::run;
