use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Serialize;

use crate::{paths, runtime};

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeState {
    Ready,
    Missing,
    Failed,
}

#[derive(Serialize)]
pub struct RuntimeSetup {
    pub state: RuntimeState,
    pub version: Option<String>,
}

fn target() -> PathBuf {
    paths::home().join(".local/bin/magnesium")
}

pub fn check() -> RuntimeSetup {
    let program = runtime::program();
    let version = program.as_deref().and_then(runtime::version_of);
    if let Some(program) = &program
        && version.is_some()
        && runtime::embedded().as_ref() == Some(program)
        && runtime::version_of(&target()) != version
        && let Err(why) = install(program, &target())
    {
        eprintln!("the magnesium program was not installed: {why}");
    }
    RuntimeSetup {
        state: match (&program, &version) {
            (None, _) => RuntimeState::Missing,
            (_, None) => RuntimeState::Failed,
            _ => RuntimeState::Ready,
        },
        version,
    }
}

fn install(source: &Path, target: &Path) -> std::io::Result<()> {
    let folder = target.parent().unwrap_or(target);
    let part = folder.join(format!(".magnesium-{}.part", std::process::id()));
    fs::create_dir_all(folder)
        .and_then(|()| fs::copy(source, &part))
        .and_then(|_| {
            clear_download_flag(&part);
            fs::rename(&part, target)
        })
        .inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })
}

fn clear_download_flag(path: &Path) {
    let mut command = Command::new("/usr/bin/xattr");
    command.args(["-d", "com.apple.quarantine"]).arg(path);
    let _ = paths::run(command, Duration::from_secs(5));
}
