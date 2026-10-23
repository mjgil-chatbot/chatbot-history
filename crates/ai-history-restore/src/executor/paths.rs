use ai_history_core::{CoreError, CoreResult, WorkspacePath, WorkspaceRoot};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(super) fn destination(root: &Path, raw: &str) -> CoreResult<PathBuf> {
    let workspace =
        WorkspaceRoot::new(root.to_path_buf()).map_err(|e| CoreError::Validation(e.to_string()))?;
    let relative = WorkspacePath::from_string(raw);
    relative
        .validate_against_root(&workspace)
        .map_err(|e| CoreError::Validation(e.to_string()))?;
    let mut current = root.to_path_buf();
    // The core lexical check is reused above. Check each ancestor as well so a
    // missing leaf cannot bypass symlink checks. Restore operations do not carry
    // a symlink target, so reject links rather than changing their referents.
    for component in Path::new(raw).components() {
        if let Component::Normal(name) = component {
            current.push(name);
            match fs::symlink_metadata(&current) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(CoreError::Validation(
                        "restore destination contains a symlink".into(),
                    ))
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok(current)
}
