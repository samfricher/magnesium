use std::ffi::OsString;
use std::io;
use std::path::Path;

use windows_permissions::constants::{SeObjectType, SecurityInformation};
use windows_permissions::utilities::current_process_sid;
use windows_permissions::wrappers::{GetNamedSecurityInfo, SetNamedSecurityInfo};
use windows_permissions::{LocalBox, SecurityDescriptor};

pub(super) fn allow_only_this_user(directory: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(directory)?.is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "private Windows path cannot be a symbolic link or reparse point",
        ));
    }
    let only_owner: LocalBox<SecurityDescriptor> =
        format!("D:P(A;OICI;FA;;;{})", current_process_sid()?).parse()?;
    set_access(
        directory,
        &only_owner,
        SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
    )
}

pub(super) fn copy_access(from: &Path, to: &Path) -> io::Result<()> {
    let access = GetNamedSecurityInfo(
        &without_verbatim_prefix(from),
        SeObjectType::SE_FILE_OBJECT,
        SecurityInformation::Dacl,
    )?;
    set_access(to, &access, SecurityInformation::Dacl)
}

fn set_access(
    path: &Path,
    access: &SecurityDescriptor,
    parts: SecurityInformation,
) -> io::Result<()> {
    SetNamedSecurityInfo(
        &without_verbatim_prefix(path),
        SeObjectType::SE_FILE_OBJECT,
        parts,
        None,
        None,
        access.dacl(),
        None,
    )
}

fn without_verbatim_prefix(path: &Path) -> OsString {
    let Some(text) = path.to_str() else {
        return path.as_os_str().to_owned();
    };
    match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}").into(),
            None => rest.into(),
        },
        None => text.into(),
    }
}
