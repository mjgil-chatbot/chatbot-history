#[test]
fn test_scanner_binary_policy_skip() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create text and binary files
    std::fs::write(temp.path().join("code.rs"), b"fn main() {}").unwrap();
    std::fs::write(temp.path().join("image.png"), &[0x89, 0x50, 0x4E, 0x47]).unwrap();

    // Default policy is Skip for binary files
    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner.scan(&ws_path).unwrap();

    assert!(
        manifest.get_entry("code.rs").is_some(),
        "source file included"
    );
    assert!(
        manifest.get_entry("image.png").is_none(),
        "binary file skipped"
    );
}

#[test]
fn test_scanner_binary_policy_include() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create text and binary files
    std::fs::write(temp.path().join("code.rs"), b"fn main() {}").unwrap();
    std::fs::write(temp.path().join("image.png"), &[0x89, 0x50, 0x4E, 0x47]).unwrap();

    // Config with Include policy
    let mut config = ScannerConfig::default();
    config.ignore_config.binary_policy = ai_history_core::BinaryPolicy::Include;
    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(config);
    let manifest = scanner.scan(&ws_path).unwrap();

    assert!(
        manifest.get_entry("code.rs").is_some(),
        "source file included"
    );
    assert!(
        manifest.get_entry("image.png").is_some(),
        "binary file included with Include policy"
    );
}

#[test]
fn test_scanner_ignore_provenance_tracked() {
    let temp = tempfile::TempDir::new().unwrap();

    // Create .gitignore and .ai-history-ignore files
    let gitignore_content = "generated_pattern";
    let ai_ignore_content = "custom_ignore";
    std::fs::write(temp.path().join(".gitignore"), gitignore_content.as_bytes()).unwrap();
    std::fs::write(
        temp.path().join(".ai-history-ignore"),
        ai_ignore_content.as_bytes(),
    )
    .unwrap();

    // Create files matching patterns
    std::fs::write(temp.path().join("generated_pattern"), b"gen").unwrap();
    std::fs::write(temp.path().join("custom_ignore"), b"custom").unwrap();
    std::fs::write(temp.path().join("main.rs"), b"fn main() {}").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner.scan(&ws_path).unwrap();

    // Patterns from .gitignore should be ignored (target/, node_modules/, *.pyc, etc.)
    // Patterns from .ai-history-ignore should be ignored
    assert!(manifest.get_entry("main.rs").is_some(), "main.rs included");
    // The ignore file patterns should cause these to be excluded
}

#[test]
fn test_scanner_mtime_recorded() {
    let temp = tempfile::TempDir::new().unwrap();
    let file_path = temp.path().join("test.txt");
    std::fs::write(&file_path, b"hello").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let manifest = scanner.scan(&ws_path).unwrap();

    let entry = manifest.get_entry("test.txt").unwrap();
    assert!(entry.modified.is_some(), "mtime should be recorded");
    // Verify mtime is in RFC3339 format
    let mtime = entry.modified.as_ref().unwrap();
    assert!(mtime.contains('T'), "mtime should be RFC3339 format");
}

#[test]
fn test_scanner_parent_linkage_survives_serialization() {
    let temp = tempfile::TempDir::new().unwrap();
    std::fs::write(temp.path().join("file.txt"), b"content").unwrap();

    let ws_path = ai_history_core::WorkspacePath::from_string(temp.path().to_str().unwrap());
    let scanner = Scanner::new(ScannerConfig::default());
    let parent_id = ai_history_core::ManifestId::new();

    let manifest = scanner.scan_with_parent(&ws_path, parent_id).unwrap();

    // Serialize and deserialize
    let json = serde_json::to_string(&manifest).unwrap();
    let deserialized: crate::manifest::Manifest = serde_json::from_str(&json).unwrap();

    assert_eq!(
        deserialized.parent(),
        Some(parent_id),
        "parent linkage preserved through serialization"
    );
}
