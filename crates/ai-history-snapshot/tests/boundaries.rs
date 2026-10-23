use ai_history_core::{BlobStoreConfig, ContentHash, ManifestId, WorkspacePath};
use ai_history_snapshot::{BlobStore, Scanner, ScannerConfig};
use std::fs;
use std::path::{Path, PathBuf};

fn object(root: &Path, hash: ContentHash) -> PathBuf {
    let key = hash.to_hex();
    root.join(&key[..2]).join(key)
}

#[test]
fn cold_blob_reads_detect_corruption_and_dedup_cannot_claim_a_corrupt_object() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("objects");
    let bytes = b"persistent bytes";
    let hash = BlobStore::new(root.clone()).unwrap().write(bytes).unwrap();
    let path = object(&root, hash);
    let mut cold = BlobStore::new(root.clone()).unwrap();
    assert_eq!(cold.read(&hash).unwrap().as_deref(), Some(bytes.as_slice()));
    assert_eq!(cold.size(&hash).unwrap(), Some(bytes.len() as u64));
    fs::write(&path, b"corrupt").unwrap();
    assert!(cold.read(&hash).is_err());
    assert!(!cold.verify(&hash).unwrap());
    assert!(cold.write(bytes).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"corrupt");
    cold.delete(&hash).unwrap();
    assert_eq!(cold.read(&hash).unwrap(), None);
    assert_eq!(cold.size(&hash).unwrap(), None);
    assert!(!cold.verify(&hash).unwrap());
    cold.delete(&hash).unwrap();
    cold.write(bytes).unwrap();
    assert_eq!(
        BlobStore::new(root)
            .unwrap()
            .read(&hash)
            .unwrap()
            .as_deref(),
        Some(bytes.as_slice())
    );
}

#[test]
fn blocked_object_and_temp_paths_preserve_existing_bytes_and_allow_retry() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("objects");
    let bytes = b"retry payload";
    let hash = ContentHash::new(bytes);
    let path = object(&root, hash);
    let mut store = BlobStore::new(root.clone()).unwrap();
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("sentinel"), b"keep").unwrap();
    assert!(store.write(bytes).is_err());
    assert_eq!(fs::read(path.join("sentinel")).unwrap(), b"keep");
    fs::remove_dir_all(&path).unwrap();
    let temporary_path = path
        .parent()
        .unwrap()
        .join(format!(".tmp_{}", hash.to_hex()));
    fs::create_dir(&temporary_path).unwrap();
    fs::write(temporary_path.join("sentinel"), b"keep temp").unwrap();
    assert!(store.write(bytes).is_err());
    assert_eq!(
        fs::read(temporary_path.join("sentinel")).unwrap(),
        b"keep temp"
    );
    fs::remove_dir_all(&temporary_path).unwrap();
    store.write(bytes).unwrap();
    assert!(store.verify(&hash).unwrap());
    assert!(!temporary_path.exists());
}

#[cfg(unix)]
#[test]
fn direct_writes_report_permissions_and_retry_without_changing_other_objects() {
    use std::os::unix::fs::PermissionsExt;
    let temporary = tempfile::tempdir().unwrap();
    let mut store = BlobStore::with_config(
        temporary.path().to_path_buf(),
        BlobStoreConfig::default().with_atomic_writes(false),
    )
    .unwrap();
    let hash = ContentHash::new(b"retry");
    let path = object(temporary.path(), hash);
    let prefix = path.parent().unwrap();
    fs::create_dir(prefix).unwrap();
    fs::write(prefix.join("sentinel"), b"keep").unwrap();
    fs::set_permissions(prefix, fs::Permissions::from_mode(0)).unwrap();
    let result = store.write(b"retry");
    fs::set_permissions(prefix, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result
        .unwrap_err()
        .to_string()
        .to_lowercase()
        .contains("permission denied"));
    assert_eq!(fs::read(prefix.join("sentinel")).unwrap(), b"keep");
    store.write(b"retry").unwrap();
    assert_eq!(
        BlobStore::new(temporary.path().to_path_buf())
            .unwrap()
            .read(&hash)
            .unwrap()
            .as_deref(),
        Some(b"retry".as_slice())
    );
}

#[test]
fn scanner_finalizes_content_identity_for_repeated_empty_changed_and_parented_snapshots() {
    let temporary = tempfile::tempdir().unwrap();
    let root = WorkspacePath::from_string(temporary.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let empty = scanner.scan(&root).unwrap();
    assert!(empty.has_same_content(&scanner.scan(&root).unwrap()));
    fs::write(temporary.path().join("file.txt"), b"first bytes").unwrap();
    let first = scanner.scan(&root).unwrap();
    let parented = scanner.scan_with_parent(&root, ManifestId::new()).unwrap();
    assert!(first.has_same_content(&parented));
    assert!(!first.has_same_content(&empty));
    fs::write(temporary.path().join("file.txt"), b"second bytes").unwrap();
    let changed = scanner.scan(&root).unwrap();
    assert!(!first.has_same_content(&changed));
    assert_eq!(
        changed.entries["file.txt"].blob_hash,
        ContentHash::new(b"second bytes")
    );
}

#[cfg(unix)]
#[test]
fn internal_symlink_policy_is_equivalent_for_absolute_and_relative_workspace_roots() {
    let temporary = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    fs::write(temporary.path().join("target.txt"), b"target bytes").unwrap();
    std::os::unix::fs::symlink("target.txt", temporary.path().join("link.txt")).unwrap();
    let scanner = Scanner::new(ScannerConfig::default());
    let absolute = scanner
        .scan(&WorkspacePath::from_string(
            temporary.path().to_str().unwrap(),
        ))
        .unwrap();
    let relative = scanner
        .scan(&WorkspacePath::from_string(
            temporary.path().file_name().unwrap().to_str().unwrap(),
        ))
        .unwrap();
    assert!(absolute.entries.contains_key("link.txt"));
    assert!(relative.entries.contains_key("link.txt"));
    assert_eq!(
        absolute.entries["link.txt"].blob_hash,
        ContentHash::new(b"target bytes")
    );
    assert_eq!(
        relative.entries["link.txt"].blob_hash,
        absolute.entries["link.txt"].blob_hash
    );
}

#[cfg(unix)]
#[test]
fn unreadable_scan_input_returns_error_and_fixture_permissions_are_recoverable() {
    use std::os::unix::fs::PermissionsExt;
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("denied.txt");
    fs::write(&path, b"keep").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0)).unwrap();
    let result = Scanner::new(ScannerConfig::default()).scan(&WorkspacePath::from_string(
        temporary.path().to_str().unwrap(),
    ));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read(path).unwrap(), b"keep");
}
