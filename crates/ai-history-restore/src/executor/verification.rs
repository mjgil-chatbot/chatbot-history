use super::*;

/// Verify a restore completed correctly by scanning workspace.
/// Returns (success, list of errors) where errors are specific rather than generic bool.
/// This stricter verifier rejects unexpected files not in the plan and surfaces
/// permission or IO failures distinctly from hash mismatches.
pub fn verify_restore(
    plan: &RestorePlan,
    workspace_root: &Path,
) -> CoreResult<(bool, Vec<RestoreVerificationError>)> {
    if !plan.mode.includes_workspace() {
        return Ok((true, Vec::new()));
    }
    let mut errors = Vec::new();

    // Collect all paths that should exist according to the plan
    let mut expected_paths = std::collections::HashSet::new();
    let mut paths_to_delete = std::collections::HashSet::new();
    let mut dirs_to_create = std::collections::HashSet::new();

    for operation in &plan.operations {
        destination(workspace_root, operation.path())?;
        match operation {
            RestoreOperation::CreateFile { path, .. }
            | RestoreOperation::UpdateFile { path, .. } => {
                expected_paths.insert(path.clone());
            }
            RestoreOperation::DeleteFile { path } => {
                paths_to_delete.insert(path.clone());
            }
            RestoreOperation::CreateDir { path } => {
                dirs_to_create.insert(path.clone());
            }
            RestoreOperation::NoOp { path } => {
                expected_paths.insert(path.clone());
            }
        }
    }

    // Check each expected file for existence and correct content
    for operation in &plan.operations {
        let (path, expected_hash) = match operation {
            RestoreOperation::CreateFile { path, blob_hash } => (path, blob_hash),
            RestoreOperation::UpdateFile { path, blob_hash } => (path, blob_hash),
            RestoreOperation::DeleteFile { path } => {
                // Verify file is deleted
                let full_path = workspace_root.join(path);
                match fs::metadata(&full_path) {
                    Ok(_) => {
                        // File still exists - it should have been deleted
                        errors.push(RestoreVerificationError::FileShouldNotExist {
                            path: path.clone(),
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        // Expected - file was deleted as planned
                    }
                    Err(e) => {
                        // Some other IO error when checking
                        errors.push(RestoreVerificationError::IoError {
                            path: path.clone(),
                            message: e.to_string(),
                        });
                    }
                }
                continue;
            }
            RestoreOperation::CreateDir { path } => {
                let full_path = workspace_root.join(path);
                match fs::metadata(&full_path) {
                    Ok(meta) if meta.is_dir() => {
                        // Directory exists as expected
                    }
                    Ok(_) => {
                        // Exists but is not a directory
                        errors.push(RestoreVerificationError::DirectoryShouldNotExist {
                            path: path.clone(),
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        errors.push(RestoreVerificationError::MissingDirectory {
                            path: path.clone(),
                        });
                    }
                    Err(e) => {
                        errors.push(RestoreVerificationError::IoError {
                            path: path.clone(),
                            message: e.to_string(),
                        });
                    }
                }
                continue;
            }
            RestoreOperation::NoOp { .. } => continue,
        };

        let full_path = workspace_root.join(path);

        // Check if file exists
        let metadata = match fs::metadata(&full_path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                errors.push(RestoreVerificationError::MissingFile { path: path.clone() });
                continue;
            }
            Err(e) => {
                errors.push(RestoreVerificationError::IoError {
                    path: path.clone(),
                    message: e.to_string(),
                });
                continue;
            }
        };

        // Skip symlinks for hash verification
        if metadata.file_type().is_symlink() {
            continue;
        }

        // Read file and compute hash
        let data = match fs::read(&full_path) {
            Ok(data) => data,
            Err(e) => {
                errors.push(RestoreVerificationError::IoError {
                    path: path.clone(),
                    message: e.to_string(),
                });
                continue;
            }
        };

        let actual_hash = ContentHash::new(&data);
        if &actual_hash != expected_hash {
            errors.push(RestoreVerificationError::ContentMismatch {
                path: path.clone(),
                expected: expected_hash.clone(),
                actual: actual_hash,
            });
        }
    }

    // Check for unexpected files in workspace
    if workspace_root.exists() {
        check_for_unexpected_files(
            workspace_root,
            &expected_paths,
            &paths_to_delete,
            &mut errors,
        );
    }

    let success = errors.is_empty();
    Ok((success, errors))
}

/// Recursively check for unexpected files not in the expected set
fn check_for_unexpected_files(
    workspace_root: &Path,
    expected_paths: &std::collections::HashSet<String>,
    paths_to_delete: &std::collections::HashSet<String>,
    errors: &mut Vec<RestoreVerificationError>,
) {
    fn walk_dir(
        dir: &Path,
        workspace_root: &Path,
        expected_paths: &std::collections::HashSet<String>,
        paths_to_delete: &std::collections::HashSet<String>,
        errors: &mut Vec<RestoreVerificationError>,
    ) {
        let relative_name = |path: &Path| {
            path.strip_prefix(workspace_root)
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned()
        };
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                errors.push(RestoreVerificationError::IoError {
                    path: relative_name(dir),
                    message: error.to_string(),
                });
                return;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    errors.push(RestoreVerificationError::IoError {
                        path: relative_name(dir),
                        message: error.to_string(),
                    });
                    continue;
                }
            };
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    errors.push(RestoreVerificationError::IoError {
                        path: relative_name(&path),
                        message: error.to_string(),
                    });
                    continue;
                }
            };
            if metadata.is_dir() {
                walk_dir(
                    &path,
                    workspace_root,
                    expected_paths,
                    paths_to_delete,
                    errors,
                );
            } else {
                let relative = relative_name(&path);
                // Symlinks are reported at the link itself and never followed.
                if metadata.file_type().is_symlink()
                    || (!expected_paths.contains(&relative) && !paths_to_delete.contains(&relative))
                {
                    errors.push(RestoreVerificationError::UnexpectedFile { path: relative });
                }
            }
        }
    }

    walk_dir(
        workspace_root,
        workspace_root,
        expected_paths,
        paths_to_delete,
        errors,
    );
}

/// Simple bool-only wrapper for backward compatibility
pub fn verify_restore_simple(plan: &RestorePlan, workspace_root: &Path) -> CoreResult<bool> {
    let (success, _) = verify_restore(plan, workspace_root)?;
    Ok(success)
}
