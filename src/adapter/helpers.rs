use crate::workspace::Workspace;
use std::path::Path;

pub(crate) fn resolve_workspace(cwd: &Path) -> Result<Option<Workspace>, String> {
    let Some(workspace) = Workspace::discover(cwd).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    crate::record::check_owner(&workspace)?;
    workspace.id().map_err(|e| e.to_string())?;
    Ok(Some(workspace))
}
