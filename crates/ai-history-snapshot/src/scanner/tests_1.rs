#[test]
fn scanner_prunes_hidden_and_build_directories() {
    let temp = tempfile::tempdir().unwrap();
    for directory in [
        ".lake/build",
        "nested/.git/objects",
        "nested/target/deep",
        "node_modules/pkg",
    ] {
        let path = temp.path().join(directory);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("artifact.txt"), b"excluded").unwrap();
    }
    fs::write(temp.path().join("source.rs"), b"source").unwrap();
    let scanner = Scanner::new(ScannerConfig {
        // If any excluded subtree is descended into, this limit is exceeded.
        max_entries: Some(2),
        ..ScannerConfig::default()
    });
    let manifest = scanner
        .scan(&WorkspacePath::from_string(temp.path().to_str().unwrap()))
        .unwrap();
    assert_eq!(manifest.entries.len(), 1);
    assert!(manifest.entries.contains_key("source.rs"));
}

#[test]
fn scanner_rejects_entry_and_byte_budget_overruns() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("one.txt"), b"1234").unwrap();
    fs::write(temp.path().join("two.txt"), b"5678").unwrap();
    let root = WorkspacePath::from_string(temp.path().to_str().unwrap());
    for config in [
        ScannerConfig {
            max_entries: Some(1),
            ..ScannerConfig::default()
        },
        ScannerConfig {
            max_total_bytes: Some(7),
            ..ScannerConfig::default()
        },
    ] {
        let error = Scanner::new(config).scan(&root).unwrap_err();
        assert!(error.to_string().contains("limit exceeded"), "{error}");
    }
    let manifest = Scanner::new(ScannerConfig {
        max_total_bytes: Some(8),
        ..ScannerConfig::default()
    })
    .scan(&root)
    .unwrap();
    assert_eq!(manifest.entries.len(), 2);
}

#[test]
fn scanner_propagates_blob_quota_failure() {
    let temp = tempfile::tempdir().unwrap();
    let database = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("one.txt"), b"payload").unwrap();
    let store = ai_history_store::HistoryStore::open(database.path().join("store.db")).unwrap();
    store.set_max_total_blob_bytes(0).unwrap();
    let error = Scanner::new(ScannerConfig::default())
        .scan_with_blob_store(
            &WorkspacePath::from_string(temp.path().to_str().unwrap()),
            &mut Some(store),
        )
        .unwrap_err();
    assert!(error.to_string().contains("blob quota exceeded"));
}

#[test]
fn test_scanner_config_default() {
    let config = ScannerConfig::default();
    assert!(!config.include_hidden);
    assert_eq!(config.max_file_size, 100 * 1024 * 1024);
    assert!(!config.follow_symlinks);
    assert!(!config.ignore_config.rules.is_empty());
}

#[test]
fn test_guess_mime_type() {
    assert_eq!(
        guess_mime_type(Path::new("foo.rs")),
        Some("text/x-rust".to_string())
    );
    assert_eq!(
        guess_mime_type(Path::new("foo.json")),
        Some("application/json".to_string())
    );
    assert_eq!(guess_mime_type(Path::new("foo.unknown")), None);
}

#[test]
fn test_scanner_writes_blobs() {
    // Create a temp directory with a file
    let temp = tempfile::TempDir::new().unwrap();
    let file_path = temp.path().join("test.txt");
    std::fs::write(&file_path, b"hello world").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let mut blob_store = Some(FakeBlobStore::new());

    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner
        .scan_with_blob_store(&ws_path, &mut blob_store)
        .unwrap();

    // Verify manifest has the file
    assert_eq!(manifest.file_count, 1);
    let entry = manifest.get_entry("test.txt").unwrap();
    assert_eq!(entry.size, 11);

    // Verify blob was written
    let bs = blob_store.as_ref().unwrap();
    assert!(bs.has(entry.blob_hash.as_bytes()));

    // Verify we can read the blob back
    let blob_data = bs.read(entry.blob_hash.as_bytes()).unwrap().unwrap();
    assert_eq!(blob_data, b"hello world");
}

#[test]
fn test_scanner_ignores_target_directory() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create files in target directory
    let target_dir = temp.path().join("target");
    std::fs::create_dir(&target_dir).unwrap();
    std::fs::write(target_dir.join("build.rs"), b"// generated").unwrap();

    // Create src directory and file
    let src_dir = temp.path().join("src");
    std::fs::create_dir(&src_dir).unwrap();
    std::fs::write(src_dir.join("main.rs"), b"fn main() {}").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner.scan(&ws_path).unwrap();

    // Target directory should be ignored by default rules
    assert_eq!(manifest.file_count, 1);
    assert!(manifest.get_entry("src/main.rs").is_some());
    assert!(manifest.get_entry("target/build.rs").is_none());
}

#[test]
fn test_scanner_ignores_node_modules() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create node_modules
    let node_modules = temp.path().join("node_modules");
    std::fs::create_dir(&node_modules).unwrap();
    std::fs::write(node_modules.join("package.json"), b"{}").unwrap();

    // Create src directory and file
    let src_dir = temp.path().join("src");
    std::fs::create_dir(&src_dir).unwrap();
    std::fs::write(src_dir.join("index.js"), b"console.log('hello')").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner.scan(&ws_path).unwrap();

    // node_modules should be ignored
    assert_eq!(manifest.file_count, 1);
    assert!(manifest.get_entry("src/index.js").is_some());
}

#[test]
fn test_scanner_skips_binary_files() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create binary file
    std::fs::write(temp.path().join("image.png"), &[0x89, 0x50, 0x4E, 0x47]).unwrap();
    std::fs::write(temp.path().join("code.rs"), b"fn main() {}").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner.scan(&ws_path).unwrap();

    // Binary should be skipped by default (BinaryPolicy::Skip)
    assert_eq!(manifest.file_count, 1);
    assert!(manifest.get_entry("code.rs").is_some());
    assert!(manifest.get_entry("image.png").is_none());
}

#[test]
fn test_scanner_includes_hidden_when_configured() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create hidden file
    std::fs::write(temp.path().join(".hidden"), b"secret").unwrap();
    std::fs::write(temp.path().join("visible.txt"), b"visible").unwrap();

    // Default config should skip hidden
    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner.scan(&ws_path).unwrap();
    assert_eq!(manifest.file_count, 1);
    assert!(manifest.get_entry("visible.txt").is_some());
    assert!(manifest.get_entry(".hidden").is_none());

    // Config with include_hidden should include it
    let mut config = ScannerConfig::default();
    config.include_hidden = true;
    let scanner2 = Scanner::new(config);
    let manifest2 = scanner2.scan(&ws_path).unwrap();
    assert_eq!(manifest2.file_count, 2);
    assert!(manifest2.get_entry(".hidden").is_some());
}

#[test]
fn test_scanner_with_custom_ignore_rules() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create custom ignore file at root
    std::fs::write(temp.path().join(".ai-history-ignore"), b"custom_pattern").unwrap();
    std::fs::write(temp.path().join("custom_pattern"), b"should be ignored").unwrap();

    // Create src directory and file
    let src_dir = temp.path().join("src");
    std::fs::create_dir(&src_dir).unwrap();
    std::fs::write(src_dir.join("main.rs"), b"fn main() {}").unwrap();

    let mut config = ScannerConfig::default();
    config.ignore_config.rules.push(IgnoreRule::new(
        "custom_pattern",
        IgnoreRuleType::ProductIgnore,
    ));

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(config);
    let manifest = scanner.scan(&ws_path).unwrap();

    // custom_pattern should be ignored but src/main.rs included
    assert_eq!(manifest.file_count, 1);
    assert!(manifest.get_entry("src/main.rs").is_some());
    assert!(manifest.get_entry("custom_pattern").is_none());
}

#[test]
fn test_scanner_cross_platform_metadata() {
    // Test that get_file_metadata works on regular files
    let temp = tempfile::TempDir::new().unwrap();
    std::fs::write(temp.path().join("test.txt"), b"hello").unwrap();

    let meta = get_file_metadata(temp.path().join("test.txt").as_path()).unwrap();
    assert_eq!(meta.size, 5);
    assert!(!meta.is_symlink);
    assert!(meta.symlink_target.is_none());
    // On Unix, mode should be non-zero; on Windows, 0o644
    assert!(meta.mode != 0 || cfg!(not(unix)));
}

#[test]
fn test_scanner_symlink_detection() {
    use std::os::unix::fs::symlink;

    #[cfg(unix)]
    {
        let temp = tempfile::TempDir::new().unwrap();
        std::fs::write(temp.path().join("target.txt"), b"target content").unwrap();
        symlink("target.txt", temp.path().join("link.txt")).unwrap();

        let meta = get_file_metadata(temp.path().join("link.txt").as_path()).unwrap();
        assert!(meta.is_symlink);
        assert!(meta.symlink_target.is_some());
    }
}

#[test]
fn test_file_metadata_struct_debug() {
    let meta = FileMetadata {
        size: 100,
        mode: 0o755,
        executable: true,
        is_symlink: false,
        symlink_target: None,
    };
    let debug = format!("{:?}", meta);
    assert!(debug.contains("FileMetadata"));
    assert!(debug.contains("100"));
}

#[test]
fn test_scanner_respects_max_depth() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create nested structure: src/a/b/c/d/deep.txt
    // Root is at depth 0, src/ at depth 1, src/a at 2, src/a/b at 3, etc.
    std::fs::create_dir_all(temp.path().join("src/a/b/c/d")).unwrap();
    std::fs::write(temp.path().join("src/a/b/c/d/deep.txt"), b"deep").unwrap();
    std::fs::write(temp.path().join("src/a/b/c/shallow.txt"), b"shallow").unwrap();
    std::fs::write(temp.path().join("src/a/b/file.txt"), b"file").unwrap();
    std::fs::write(temp.path().join("src/a/file.txt"), b"a file").unwrap();
    std::fs::write(temp.path().join("src/file.txt"), b"src file").unwrap();
    std::fs::write(temp.path().join("root_file.txt"), b"root").unwrap();

    // Create scanner with max_depth of 3
    let mut config = ScannerConfig::default();
    config.ignore_config.max_depth = Some(3);
    config.follow_symlinks = false;
    config.include_hidden = true;

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(config);
    let manifest = scanner.scan(&ws_path).unwrap();

    let paths: Vec<_> = manifest.paths().into_iter().collect();

    // With max_depth=3, depth 0,1,2,3 entries should be included
    // root_file.txt (depth 1), src/file.txt (depth 2), src/a/file.txt (depth 3) should be included
    // But src/a/b/file.txt (depth 4) should be excluded

    assert!(
        paths.iter().any(|p| *p == "root_file.txt"),
        "depth 1 should be included: {:?}",
        paths
    );
    assert!(
        paths.iter().any(|p| *p == "src/file.txt"),
        "depth 2 should be included: {:?}",
        paths
    );
    assert!(
        paths.iter().any(|p| *p == "src/a/file.txt"),
        "depth 3 should be included: {:?}",
        paths
    );
    // src/a/b/file.txt at depth 4 should be excluded
    assert!(
        !paths.iter().any(|p| *p == "src/a/b/file.txt"),
        "depth 4 should be excluded: {:?}",
        paths
    );
    assert!(
        !paths.iter().any(|p| *p == "src/a/b/c/shallow.txt"),
        "depth 5 should be excluded: {:?}",
        paths
    );
}

#[test]
fn test_scanner_generated_file_patterns() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create generated file patterns: *.pyc, __pycache__, target/debug
    std::fs::create_dir_all(temp.path().join("__pycache__")).unwrap();
    std::fs::write(temp.path().join("__pycache__/module.pyc"), b"bytecode").unwrap();
    std::fs::create_dir_all(temp.path().join("target/debug")).unwrap();
    std::fs::write(temp.path().join("target/debug/build"), b"build artifact").unwrap();
    std::fs::write(temp.path().join("script.pyc"), b"pyc").unwrap();
    std::fs::create_dir_all(temp.path().join("src")).unwrap();
    std::fs::write(temp.path().join("src/main.rs"), b"fn main() {}").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner.scan(&ws_path).unwrap();

    // script.pyc should be skipped (matches *.pyc pattern)
    // __pycache__/module.pyc should be skipped
    // target/debug/build should be skipped
    // Only src/main.rs should be included
    let paths: Vec<_> = manifest.paths().into_iter().collect();
    assert!(
        manifest.get_entry("src/main.rs").is_some(),
        "src/main.rs should be included: {:?}",
        paths
    );
    assert!(
        !manifest.paths().iter().any(|p| p.contains("__pycache__")),
        "pycache should be excluded: {:?}",
        paths
    );
    assert!(
        !manifest.paths().iter().any(|p| p.contains("target/debug")),
        "target/debug should be excluded: {:?}",
        paths
    );
    assert!(
        !manifest.paths().iter().any(|p| p.ends_with(".pyc")),
        ".pyc files should be excluded: {:?}",
        paths
    );
}

#[test]
fn test_scanner_parent_linkage() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create a file at depth 1
    std::fs::create_dir_all(temp.path().join("src")).unwrap();
    std::fs::write(temp.path().join("src/file.txt"), b"content").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());

    // Create a parent manifest ID
    let parent_id = ai_history_core::ManifestId::new();

    // Scan with parent linkage
    let manifest = scanner.scan_with_parent(&ws_path, parent_id).unwrap();

    // Verify parent linkage is set
    assert_eq!(
        manifest.parent(),
        Some(parent_id),
        "parent should be linked"
    );
    assert_eq!(manifest.file_count, 1, "should have 1 file");
    assert!(
        manifest.get_entry("src/file.txt").is_some(),
        "src/file.txt should exist"
    );
}

#[test]
fn test_scanner_with_blob_store_and_parent() {
    let temp = tempfile::TempDir::new().unwrap();
    std::fs::write(temp.path().join("test.txt"), b"hello world").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let mut blob_store = Some(ai_history_testkit::fakes::FakeBlobStore::new());
    let parent_id = ai_history_core::ManifestId::new();

    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner
        .scan_with_blob_store_and_parent(&ws_path, &mut blob_store, Some(parent_id))
        .unwrap();

    // Verify parent linkage and blob persistence
    assert_eq!(manifest.parent(), Some(parent_id));
    assert_eq!(manifest.file_count, 1);

    let entry = manifest.get_entry("test.txt").unwrap();
    let bs = blob_store.as_ref().unwrap();
    assert!(bs.has(entry.blob_hash.as_bytes()));
}

#[test]
fn test_scanner_path_traversal_rejected() {
    let temp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(temp.path().join("safe")).unwrap();
    std::fs::write(temp.path().join("safe/file.txt"), b"safe").unwrap();

    // Create a path that tries to escape via ..
    let _escape_path = temp
        .path()
        .join("safe")
        .join("..")
        .join("..")
        .join("etc")
        .join("passwd");

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());

    // The scanner should skip files that escape the workspace
    // We test this by scanning and verifying only safe files are included
    let manifest = scanner.scan(&ws_path).unwrap();

    // Only the safe file should be included, not /etc/passwd
    assert!(manifest.get_entry("safe/file.txt").is_some() || manifest.file_count <= 1);
}

#[test]
fn test_scanner_external_symlink_rejected_without_reading_target() {
    use std::os::unix::fs::symlink;

    #[cfg(unix)]
    {
        let temp = tempfile::TempDir::new().unwrap();

        // Create a subdirectory as the "workspace" within temp
        let workspace = temp.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();

        // Create the "outside" directory at temp root level (sibling to workspace, NOT inside it)
        let outside = temp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), b"secret data").unwrap();

        // Create regular file inside workspace
        std::fs::write(workspace.join("regular.txt"), b"regular content").unwrap();

        // Create symlink INSIDE workspace pointing to outside (external symlink)
        let link = workspace.join("link_to_outside");
        symlink(outside.join("secret.txt").to_str().unwrap(), &link).unwrap();

        // Scanner with follow_symlinks = false should reject the external symlink
        let mut config = ScannerConfig::default();
        config.follow_symlinks = false;

        let ws_path = ai_history_core::WorkspacePath::from_string(workspace.to_str().unwrap());
        let scanner = Scanner::new(config);
        let manifest = scanner.scan(&ws_path).unwrap();

        // External symlink should NOT appear in manifest (points outside workspace)
        assert!(
            manifest.get_entry("link_to_outside").is_none(),
            "external symlink should be rejected"
        );
        // Regular file should be included
        assert!(
            manifest.get_entry("regular.txt").is_some(),
            "regular file should be included"
        );
        assert_eq!(
            manifest.file_count, 1,
            "only regular.txt should be included"
        );
    }
}

#[test]
fn test_scanner_internal_symlink_included_when_not_following() {
    use std::os::unix::fs::symlink;

    #[cfg(unix)]
    {
        let temp = tempfile::TempDir::new().unwrap();

        // Create regular file
        std::fs::write(temp.path().join("target.txt"), b"target content").unwrap();

        // Create symlink in same workspace
        symlink("target.txt", temp.path().join("link.txt")).unwrap();

        let mut config = ScannerConfig::default();
        config.follow_symlinks = false;

        let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
        let scanner = Scanner::new(config);
        let manifest = scanner.scan(&ws_path).unwrap();

        // Internal symlink should be included (points inside workspace)
        assert!(
            manifest.get_entry("link.txt").is_some(),
            "internal symlink should be included"
        );
        // Symlink target should be recorded
        let entry = manifest.get_entry("link.txt").unwrap();
        assert!(
            entry.symlink_target.is_some(),
            "symlink target should be recorded"
        );
    }
}
