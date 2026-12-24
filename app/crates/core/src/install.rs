use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Serialize;

use crate::{paths, runtime};

pub const TARGET_ENV: &str = "MAGNESIUM_APP_INSTALL_TO";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeState {
    Ready,
    Missing,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct RuntimeSetup {
    pub state: RuntimeState,
    pub version: Option<String>,
    pub shown_path: Option<String>,
    pub message: Option<String>,
}

fn shown(path: &Path) -> String {
    let home = paths::home();
    match path.strip_prefix(&home) {
        Ok(rest) if home != Path::new("/") => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

fn target() -> PathBuf {
    env::var_os(TARGET_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| paths::home().join(".local/bin/magnesium"))
}

pub fn check() -> RuntimeSetup {
    let Some(program) = runtime::program() else {
        return RuntimeSetup {
            state: RuntimeState::Missing,
            version: None,
            shown_path: None,
            message: Some(
                "The magnesium program is not installed, or the window cannot find it. Install Magnesium, then open the window again."
                    .into(),
            ),
        };
    };
    let Some(version) = runtime::version_of(&program) else {
        return RuntimeSetup {
            state: RuntimeState::Failed,
            version: None,
            shown_path: Some(shown(&program)),
            message: Some(
                "The magnesium program inside the app does not run. Download the app again, or install Magnesium with the install guide."
                    .into(),
            ),
        };
    };
    let embedded = runtime::embedded().as_deref() == Some(program.as_path());
    let target = target();
    let message = (embedded && runtime::version_of(&target).as_ref() != Some(&version))
        .then(|| install(&program, &target).err())
        .flatten()
        .map(|why| {
            format!(
                "The window could not install the magnesium program in {}: {why}",
                shown(&target)
            )
        });
    RuntimeSetup {
        state: RuntimeState::Ready,
        version: Some(version),
        shown_path: Some(shown(if embedded { &target } else { &program })),
        message,
    }
}

fn install(source: &Path, target: &Path) -> Result<(), String> {
    let folder = target.parent().ok_or("it has no folder")?;
    fs::create_dir_all(folder).map_err(|e| format!("{e}."))?;
    let bytes = fs::read(source).map_err(|e| format!("its copy could not be read ({e})."))?;
    let part = folder.join(format!(".magnesium-{}.part", std::process::id()));
    let _ = fs::remove_file(&part);
    let placed = write_program(&part, &bytes).and_then(|()| {
        clear_download_flag(&part);
        fs::rename(&part, target)
    });
    placed.map_err(|error| {
        let _ = fs::remove_file(&part);
        format!("{error}.")
    })
}

fn write_program(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o755);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    #[allow(clippy::disallowed_methods)]
    file.sync_all()
}

fn clear_download_flag(path: &Path) {
    let xattr = Path::new("/usr/bin/xattr");
    if cfg!(target_os = "macos") && xattr.is_file() {
        let mut command = Command::new(xattr);
        command.args(["-d", "com.apple.quarantine"]).arg(path);
        let _ = paths::run(command, Duration::from_secs(5));
    }
}
