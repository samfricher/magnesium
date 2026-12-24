use crate::workspace::{ResolvedWorkspace, Workspace};
use std::path::Path;

pub(crate) fn resolve_workspace(cwd: &Path) -> Result<Option<ResolvedWorkspace>, String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    crate::record::check_owner(&workspace)?;
    ResolvedWorkspace::new(workspace)
        .map(Some)
        .map_err(|e| e.to_string())
}
