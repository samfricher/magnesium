use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

mod config;
mod init;
pub(crate) mod instructions;
mod paths;
#[cfg(windows)]
mod windows;

pub(crate) use init::run_init;
pub(crate) use paths::{
    GlobalPaths, decode_native_path, native_path_key, reject_symlink_components, shown_path,
};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

pub(crate) const CONTROL_DIR: &str = ".magnesium";
pub(crate) const NOT_A_STUDY_FOLDER: &str = "this folder is not a Magnesium study folder";
pub(crate) const NO_SYNC_ENV: &str = "MAGNESIUM_UNSAFE_NO_SYNC";

pub(crate) fn source_index_path(root: &Path) -> PathBuf {
    root.join(CONTROL_DIR).join("index/source-search.sqlite")
}

#[derive(Clone, Debug)]
pub(crate) struct Workspace {
    root: PathBuf,
    control: PathBuf,
}

impl Workspace {
    fn at(root: PathBuf) -> Self {
        Self {
            control: root.join(CONTROL_DIR),
            root,
        }
    }

    pub(crate) fn discover(start: &Path) -> io::Result<Option<Self>> {
        for folder in fs::canonicalize(start)?.ancestors() {
            let workspace = Self::at(folder.to_path_buf());
            match paths::found(&workspace.control)? {
                None => {}
                Some(found) if found.is_dir() => {
                    workspace.rollover().make_current();
                    return Ok(Some(workspace));
                }
                Some(_) => {
                    return Err(io::Error::other(format!(
                        "Magnesium control path {} must be a real directory, not a file or symlink",
                        workspace.control.display()
                    )));
                }
            }
        }
        Ok(None)
    }

    pub(crate) fn here() -> Result<Option<Self>, String> {
        std::env::current_dir()
            .and_then(|cwd| Self::discover(&cwd))
            .map_err(|error| error.to_string())
    }

    pub(crate) fn needed_at(cwd: &Path) -> Result<Self, String> {
        Self::discover(cwd)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "no Magnesium study folder here; run `magnesium init` first".to_owned())
    }

    pub(crate) fn needed_here() -> Result<Self, String> {
        Self::here()?.ok_or_else(|| NOT_A_STUDY_FOLDER.to_owned())
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn control(&self) -> &Path {
        &self.control
    }

    fn config_path(&self) -> PathBuf {
        self.control.join("config.toml")
    }

    pub(crate) fn configured(&self) -> bool {
        self.config_path().is_file()
    }

    pub(crate) fn id(&self) -> io::Result<String> {
        config::load(&self.config_path())
            .map(|config| config.workspace_id)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    pub(crate) fn rollover(&self) -> crate::study_day::Rollover {
        config::load(&self.config_path())
            .map(|config| config.rollover)
            .unwrap_or_default()
    }

    pub(crate) fn private_file(&self, relative: &str) -> io::Result<PathBuf> {
        let path = match relative {
            "" => self.control.clone(),
            _ => self.control.join(relative),
        };
        reject_symlink_components(&path, &self.control)?;
        Ok(path)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedWorkspace {
    workspace: Workspace,
    workspace_id: String,
}

impl ResolvedWorkspace {
    pub(crate) fn new(workspace: Workspace) -> io::Result<Self> {
        Ok(Self {
            workspace_id: workspace.id()?,
            workspace,
        })
    }

    pub(crate) fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub(crate) fn workspace_id(&self) -> &str {
        &self.workspace_id
    }
}

pub(crate) fn create_private_dir_all(path: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(path)?;
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    #[cfg(windows)]
    windows::allow_only_this_user(path)?;
    Ok(())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn os_random_hex(byte_count: usize) -> io::Result<String> {
    let mut bytes = vec![0_u8; byte_count];
    getrandom::getrandom(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(hex(&bytes))
}

pub(crate) fn syncs_to_disk() -> bool {
    static SYNCS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SYNCS.get_or_init(|| {
        !cfg!(test) && std::env::var_os(NO_SYNC_ENV).is_none_or(|value| value != "1")
    })
}

#[allow(clippy::disallowed_methods)]
pub(crate) fn sync_to_disk(file: &fs::File) -> io::Result<()> {
    if syncs_to_disk() {
        file.sync_all()?;
    }
    Ok(())
}

pub(crate) fn apply_sync_policy(connection: &rusqlite::Connection) -> rusqlite::Result<()> {
    if syncs_to_disk() {
        Ok(())
    } else {
        connection.pragma_update(None, "synchronous", "OFF")
    }
}

fn parent_of(path: &Path) -> io::Result<&Path> {
    path.parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "file has no parent"))
}

const UNFINISHED_WRITE: &str = ".magnesium-write-";

fn replace_file(
    path: &Path,
    bytes: &[u8],
    #[cfg_attr(not(unix), allow(unused_variables))] mode: u32,
    before_rename: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let directory = parent_of(path)?;
    let temporary = directory.join(format!("{UNFINISHED_WRITE}{}.tmp", os_random_hex(8)?));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(mode);
    let written = options
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            sync_to_disk(&file)
        })
        .and_then(|()| before_rename(&temporary))
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written?;
    #[cfg(unix)]
    sync_to_disk(&fs::File::open(directory)?)?;
    Ok(())
}

pub(crate) fn write_private_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_private_dir_all(parent_of(path)?)?;
    replace_file(path, bytes, 0o600, |_| Ok(()))
}

pub(crate) fn write_user_owned_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_file(path, bytes, 0o666, |temporary| {
        if !path.try_exists()? {
            return Ok(());
        }
        #[cfg(unix)]
        fs::set_permissions(temporary, fs::metadata(path)?.permissions())?;
        #[cfg(windows)]
        windows::copy_access(path, temporary)?;
        Ok(())
    })
}

pub(crate) fn private_database(path: &Path, boundary: &Path) -> io::Result<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        reject_symlink_components(Path::new(&file), boundary)?;
    }
    if !path.try_exists()? {
        open_private_lock(path)?;
    }
    Ok(())
}

pub(crate) fn open_private_lock(path: &Path) -> io::Result<fs::File> {
    create_private_dir_all(parent_of(path)?)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path)
}
