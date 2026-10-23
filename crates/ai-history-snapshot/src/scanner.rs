//! Workspace scanner for creating snapshots
//!
//! Scans workspace and persists file contents as blobs.
//! Supports ignore rules, file size limits, hidden files, and binary policies.
//!
//! # Path Safety
//! The scanner validates all paths against the workspace root, rejecting:
//! - Traversal outside root (`..` components)
//! - Absolute path escapes
//! - Empty paths
//! - External symlinks (when follow_symlinks is disabled, symlinks pointing outside workspace are rejected before reading content)
//!
//! # Ignore Precedence
//! Files are excluded in order: ignore rules → binary policy → hidden files → size limit
//!
//! # Blob Persistence
//! Files are content-addressed via SHA-256. Blobs are written to the provided BlobStore
//! when using `scan_with_blob_store()`. The scanner deduplicates based on content hash.
//!
//! # Symlink Policy
//! - When `follow_symlinks=false` (default): External symlinks are rejected before reading content; internal symlinks are included with target recorded
//! - When `follow_symlinks=true`: Symlinks are followed and target content is included

use super::manifest::{FileEntry, Manifest};
use ai_history_core::{
    ContentHash, CoreError, CoreResult, IgnoreConfig, IgnoreMatcher, ManifestId, WorkspacePath,
    WorkspaceRoot,
};
use ai_history_store::traits::BlobStore;
use std::fs;
use std::io::Read;
use std::path::Path;
use walkdir::WalkDir;

/// Cross-platform file metadata
#[derive(Debug, Clone)]
pub struct FileMetadata {
    pub size: u64,
    pub mode: u32,
    pub executable: bool,
    pub is_symlink: bool,
    pub symlink_target: Option<String>,
}

#[cfg(unix)]
fn get_file_metadata(path: &Path) -> std::io::Result<FileMetadata> {
    use std::os::unix::fs::MetadataExt;
    // Use symlink_metadata to get info about the symlink itself, not the target
    let metadata = fs::symlink_metadata(path)?;
    let mode = metadata.mode();
    Ok(FileMetadata {
        size: metadata.len(),
        mode,
        executable: (mode & 0o111) != 0,
        is_symlink: metadata.file_type().is_symlink(),
        symlink_target: if metadata.file_type().is_symlink() {
            fs::read_link(path)
                .ok()
                .map(|p| p.to_string_lossy().to_string())
        } else {
            None
        },
    })
}

#[cfg(not(unix))]
fn get_file_metadata(path: &Path) -> std::io::Result<FileMetadata> {
    // Use symlink_metadata to detect symlinks without following them
    let metadata = fs::symlink_metadata(path)?;
    let is_symlink = metadata.file_type().is_symlink();
    Ok(FileMetadata {
        size: metadata.len(),
        mode: 0o644,       // Default mode for non-Unix
        executable: false, // Cannot determine on non-Unix without platform-specific code
        is_symlink,
        symlink_target: if is_symlink {
            fs::read_link(path)
                .ok()
                .map(|p| p.to_string_lossy().to_string())
        } else {
            None
        },
    })
}

/// Scanner configuration combining ignore rules and scanning behavior
#[derive(Debug, Clone)]
pub struct ScannerConfig {
    /// Include hidden files (starting with .)
    pub include_hidden: bool,
    /// Maximum file size to include
    pub max_file_size: u64,
    /// Follow symbolic links
    pub follow_symlinks: bool,
    /// Ignore rules configuration
    pub ignore_config: IgnoreConfig,
    /// Maximum visited entries, including directories. None disables the limit.
    pub max_entries: Option<usize>,
    /// Maximum total file contents read. None disables the limit.
    pub max_total_bytes: Option<u64>,
}

impl Default for ScannerConfig {
    fn default() -> Self {
        Self {
            include_hidden: false,
            max_file_size: 100 * 1024 * 1024, // 100MB
            follow_symlinks: false,
            ignore_config: IgnoreConfig::default(),
            max_entries: None,
            max_total_bytes: None,
        }
    }
}

/// Scanner for workspace files
pub struct Scanner {
    config: ScannerConfig,
}

impl Scanner {
    pub fn new(config: ScannerConfig) -> Self {
        Self { config }
    }

    /// Scan workspace and compute manifest (hashes only, no blob persistence)
    pub fn scan(&self, workspace_root: &WorkspacePath) -> CoreResult<Manifest> {
        self.scan_with_empty_blob_store(workspace_root)
    }

    /// Scan workspace with a parent manifest for linkage (produces incremental snapshot)
    pub fn scan_with_parent(
        &self,
        workspace_root: &WorkspacePath,
        parent_id: ManifestId,
    ) -> CoreResult<Manifest> {
        use ai_history_core::SessionId;
        use ai_history_store::traits::BlobInfo;
        // A no-op blob store that implements BlobStore but does nothing
        struct NoOpBlobStore;
        impl BlobStore for NoOpBlobStore {
            fn write_blob(&mut self, _: &[u8], _: &[u8]) -> CoreResult<()> {
                Ok(())
            }
            fn read_blob(&self, _: &[u8]) -> CoreResult<Option<Vec<u8>>> {
                Ok(None)
            }
            fn has_blob(&self, _: &[u8]) -> bool {
                false
            }
            fn delete_blob(&mut self, _: &[u8]) -> CoreResult<()> {
                Ok(())
            }
            fn list_blobs(&self, _: SessionId) -> CoreResult<Vec<BlobInfo>> {
                Ok(Vec::new())
            }
        }
        let mut bs = Some(NoOpBlobStore);
        self.scan_with_blob_store_impl(workspace_root, &mut bs, Some(parent_id))
    }

    fn scan_with_empty_blob_store(&self, workspace_root: &WorkspacePath) -> CoreResult<Manifest> {
        use ai_history_core::SessionId;
        use ai_history_store::traits::BlobInfo;
        // A no-op blob store that implements BlobStore but does nothing
        struct NoOpBlobStore;
        impl BlobStore for NoOpBlobStore {
            fn write_blob(&mut self, _: &[u8], _: &[u8]) -> CoreResult<()> {
                Ok(())
            }
            fn read_blob(&self, _: &[u8]) -> CoreResult<Option<Vec<u8>>> {
                Ok(None)
            }
            fn has_blob(&self, _: &[u8]) -> bool {
                false
            }
            fn delete_blob(&mut self, _: &[u8]) -> CoreResult<()> {
                Ok(())
            }
            fn list_blobs(&self, _: SessionId) -> CoreResult<Vec<BlobInfo>> {
                Ok(Vec::new())
            }
        }
        let mut bs = Some(NoOpBlobStore);
        self.scan_with_blob_store_impl(workspace_root, &mut bs, None)
    }

    /// Scan workspace and persist file contents to blob store
    pub fn scan_with_blob_store<B: BlobStore>(
        &self,
        workspace_root: &WorkspacePath,
        blob_store: &mut Option<B>,
    ) -> CoreResult<Manifest> {
        self.scan_with_blob_store_impl(workspace_root, blob_store, None)
    }

    /// Scan workspace with blob store and optional parent manifest for linkage
    pub fn scan_with_blob_store_and_parent<B: BlobStore>(
        &self,
        workspace_root: &WorkspacePath,
        blob_store: &mut Option<B>,
        parent_id: Option<ManifestId>,
    ) -> CoreResult<Manifest> {
        self.scan_with_blob_store_impl(workspace_root, blob_store, parent_id)
    }

    fn scan_with_blob_store_impl<B: BlobStore>(
        &self,
        workspace_root: &WorkspacePath,
        blob_store: &mut Option<B>,
        parent_id: Option<ManifestId>,
    ) -> CoreResult<Manifest> {
        // Validate workspace root is safe
        let ws_root = WorkspaceRoot::new(workspace_root.as_path().to_path_buf()).map_err(|e| {
            ai_history_core::CoreError::PathError(format!("Invalid workspace root: {}", e))
        })?;

        let manifest_id = ManifestId::new();
        let mut manifest = if let Some(pid) = parent_id {
            Manifest::with_parent(manifest_id, pid)
        } else {
            Manifest::new(manifest_id)
        };

        let root_path = workspace_root.as_path();
        if !root_path.exists() {
            manifest.finalize();
            return Ok(manifest);
        }

        let max_depth = self.config.ignore_config.max_depth.unwrap_or(100);

        let walker = if self.config.follow_symlinks {
            WalkDir::new(root_path)
                .follow_links(true)
                .max_depth(max_depth)
        } else {
            WalkDir::new(root_path)
                .follow_links(false)
                .max_depth(max_depth)
        };

        // Prune excluded directories before descending. Checking only file
        // basenames still visits hidden build trees such as .lake/build.
        let walker = walker.into_iter().filter_entry(|entry| {
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                return true;
            }
            if !self.config.include_hidden && entry.file_name().to_string_lossy().starts_with('.') {
                return false;
            }
            let relative = entry
                .path()
                .strip_prefix(root_path)
                .unwrap_or(entry.path())
                .to_string_lossy()
                .replace('\\', "/")
                + "/";
            !IgnoreMatcher::is_ignored(&relative, &self.config.ignore_config.rules)
                && !self
                    .config
                    .ignore_config
                    .generated_file_patterns
                    .iter()
                    .any(|pattern| IgnoreMatcher::matches_pattern(&relative, pattern))
        });
        let mut visited = 0;
        let mut total_bytes = 0u64;
        for entry in walker {
            let entry = entry.map_err(|err| CoreError::Filesystem(err.to_string()))?;
            let path = entry.path();
            let depth = entry.depth();

            // Skip the root directory itself
            if depth == 0 {
                continue;
            }
            visited += 1;
            if self.config.max_entries.is_some_and(|limit| visited > limit) {
                return Err(CoreError::Validation(
                    "checkpoint scan entry limit exceeded; select a smaller workspace".to_string(),
                ));
            }

            // Validate path stays within workspace root
            let relative_path_str = match path.strip_prefix(root_path) {
                Ok(p) => p.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };

            // Path safety validation - reject traversal attacks
            let ws_path = WorkspacePath::from_string(&relative_path_str);
            if ws_path.validate_against_root(&ws_root).is_err() {
                // Skip paths that escape the workspace
                continue;
            }

            // Apply generated file patterns exclusion
            if self
                .config
                .ignore_config
                .generated_file_patterns
                .iter()
                .any(|pattern| IgnoreMatcher::matches_pattern(&relative_path_str, pattern))
            {
                continue;
            }

            // Skip directories
            if path.is_dir() {
                continue;
            }

            // Get relative path for ignore checking
            let relative_path = relative_path_str;

            // Apply ignore rules from config
            let ignore_rules = &self.config.ignore_config.rules;
            if IgnoreMatcher::is_ignored(&relative_path, ignore_rules) {
                continue;
            }

            // Check binary policy
            if self.config.ignore_config.binary_policy == ai_history_core::BinaryPolicy::Skip
                && IgnoreMatcher::is_binary(&relative_path)
            {
                continue;
            }

            // Skip hidden files if configured
            if !self.config.include_hidden {
                if let Some(name) = path.file_name() {
                    if name.to_string_lossy().starts_with('.') {
                        continue;
                    }
                }
            }

            // Skip files that are too large
            if let Ok(metadata) = fs::metadata(path) {
                if metadata.len() > self.config.max_file_size {
                    continue;
                }
            }

            // Get file metadata to check if it's a symlink
            let file_meta = match get_file_metadata(path) {
                Ok(meta) => meta,
                Err(_) => continue,
            };

            // When not following symlinks, reject external symlinks without reading content
            if !self.config.follow_symlinks && file_meta.is_symlink {
                if let Some(target) = &file_meta.symlink_target {
                    // Check if symlink target escapes the workspace
                    let target_path = path.parent().unwrap_or(root_path).join(target);
                    let Ok(canonical_target) = target_path.canonicalize() else {
                        // An unresolved target cannot be proved internal.
                        continue;
                    };
                    if !canonical_target.starts_with(ws_root.canonical()) {
                        continue;
                    }
                }
            }

            // Process the file
            let remaining = self
                .config
                .max_total_bytes
                .map(|limit| limit.saturating_sub(total_bytes));
            let file_entry = self.process_file(path, root_path, blob_store, remaining)?;
            total_bytes += file_entry.size;
            manifest.add_entry(file_entry);
        }

        manifest.finalize();
        Ok(manifest)
    }

    fn process_file<B: BlobStore>(
        &self,
        path: &Path,
        root: &Path,
        blob_store: &mut Option<B>,
        remaining_bytes: Option<u64>,
    ) -> CoreResult<FileEntry> {
        let relative_path = path.strip_prefix(root).map_err(|_| {
            ai_history_core::CoreError::PathError("Failed to get relative path".to_string())
        })?;
        let path_str = relative_path.to_string_lossy().replace('\\', "/");

        // Use cross-platform metadata retrieval
        let file_meta = get_file_metadata(path)?;
        let mode = file_meta.mode;
        let executable = file_meta.executable;
        let symlink_target = file_meta.symlink_target;

        // Read file content
        let file = fs::File::open(path)?;
        let mut buffer = Vec::new();
        let read_limit = remaining_bytes
            .unwrap_or(u64::MAX)
            .min(self.config.max_file_size);
        file.take(read_limit.saturating_add(1))
            .read_to_end(&mut buffer)?;
        if buffer.len() as u64 > read_limit {
            return Err(CoreError::Validation(
                "checkpoint scan byte limit exceeded; select a smaller workspace".to_string(),
            ));
        }
        let size = buffer.len() as u64;

        let blob_hash = ContentHash::new(&buffer);

        // Persist to blob store if provided
        if let Some(bs) = blob_store {
            bs.write_blob(blob_hash.as_bytes(), &buffer)?;
        }

        let mime_type = guess_mime_type(path);

        // Get modified time (platform-independent)
        let modified = get_modified_time(path);

        Ok(FileEntry {
            path: path_str,
            blob_hash,
            size,
            mode,
            mime_type,
            executable,
            symlink_target,
            modified,
            ownership: None,
        })
    }
}

fn guess_mime_type(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    match extension {
        "rs" => Some("text/x-rust".to_string()),
        "js" => Some("text/javascript".to_string()),
        "ts" => Some("text/typescript".to_string()),
        "json" => Some("application/json".to_string()),
        "txt" => Some("text/plain".to_string()),
        "html" => Some("text/html".to_string()),
        "css" => Some("text/css".to_string()),
        "md" => Some("text/markdown".to_string()),
        "png" => Some("image/png".to_string()),
        "jpg" | "jpeg" => Some("image/jpeg".to_string()),
        "gif" => Some("image/gif".to_string()),
        "svg" => Some("image/svg+xml".to_string()),
        _ => None,
    }
}

/// Get file modification time in RFC3339 format (cross-platform)
fn get_modified_time(path: &Path) -> Option<String> {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ai_history_core::{BinaryPolicy, IgnoreConfig, IgnoreRule, IgnoreRuleType};
    use ai_history_testkit::fakes::FakeBlobStore;

    include!("scanner/tests_1.rs");
    include!("scanner/tests_2.rs");
}
