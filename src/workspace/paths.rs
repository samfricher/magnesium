use std::fs::Metadata;
use std::io;
use std::path::{Component, Path, PathBuf};

use directories::BaseDirs;

#[derive(Clone, Debug)]
pub(crate) struct GlobalPaths {
    root: PathBuf,
}

impl GlobalPaths {
    pub(crate) fn resolve() -> io::Result<Self> {
        std::env::var_os("LOCALAPPDATA")
            .filter(|folder| cfg!(windows) && !folder.is_empty())
            .map(PathBuf::from)
            .or_else(|| BaseDirs::new().map(|base| base.data_local_dir().to_path_buf()))
            .map(|data| Self {
                root: data.join("magnesium"),
            })
            .ok_or_else(|| {
                io::Error::other("the operating system did not provide a per-user data directory")
            })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn claude_plugin(&self) -> PathBuf {
        self.root.join("claude-plugin")
    }
}

pub(crate) fn reject_symlink_components(path: &Path, boundary: &Path) -> io::Result<()> {
    if !path.starts_with(boundary) || path.components().any(|part| part == Component::ParentDir) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "managed path {} is outside {}",
                path.display(),
                boundary.display()
            ),
        ));
    }
    for part in path
        .ancestors()
        .take_while(|part| part.starts_with(boundary))
    {
        if found(part)?.is_some_and(|found| found.is_symlink()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("managed path {} contains a symbolic link", part.display()),
            ));
        }
    }
    Ok(())
}

pub(super) fn found(path: &Path) -> io::Result<Option<Metadata>> {
    use io::ErrorKind::{NotADirectory, NotFound};
    match std::fs::symlink_metadata(path) {
        Err(error) if matches!(error.kind(), NotFound | NotADirectory) => Ok(None),
        found => found.map(Some),
    }
}

pub(crate) fn shown_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.into_owned()
    }
}
