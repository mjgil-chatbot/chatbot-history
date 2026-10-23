use super::*;

#[test]
fn failed_reference_insert_rolls_back_manifest_and_retry_is_atomic() {
    let (mut store, _temporary) = create_store();
    let (hash, id) = referenced_object(&mut store, true);
    let manifest = store.get_manifest(id).unwrap().unwrap();
    store.delete_manifest(id).unwrap();
    let conn = store.metadata_connection().unwrap();
    conn.execute_batch("CREATE TRIGGER reject_refs BEFORE INSERT ON blob_refs BEGIN SELECT RAISE(ABORT,'fixture failure'); END;").unwrap();
    assert!(store.create_manifest(&manifest).is_err());
    assert!(store.get_manifest(id).unwrap().is_none());
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM blob_refs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
    assert!(store.has_blob(hash.as_bytes()));
    conn.execute_batch("DROP TRIGGER reject_refs").unwrap();
    store.create_manifest(&manifest).unwrap();
    assert_eq!(store.garbage_collect_objects(true).unwrap().deleted_rows, 0);
}

#[test]
fn invalid_manifest_shapes_are_rejected_before_persistence() {
    let (mut store, _temporary) = create_store();
    let (hash, id) = referenced_object(&mut store, true);
    let mut manifest = store.get_manifest(id).unwrap().unwrap();
    store.delete_manifest(id).unwrap();
    for malformed in [
        "{",
        "[]",
        r#"{"entries":[]}"#,
        r#"{"entries":{"f":{}}}"#,
        r#"{"entries":{"f":{"blob_hash":"invalid"}}}"#,
        r#"{"entries":{"f":{"blob_hash":[1,2]}}}"#,
    ] {
        manifest.manifest_data = malformed.into();
        assert!(
            store.create_manifest(&manifest).is_err(),
            "accepted {}",
            malformed
        );
        assert!(store.get_manifest(id).unwrap().is_none());
        assert!(store.has_blob(hash.as_bytes()));
    }
}

#[test]
fn missing_orphan_rows_are_reported_and_retry_preserves_live_objects() {
    let (mut store, _temporary) = create_store();
    let (live, _) = referenced_object(&mut store, true);
    let hash = ContentHash::new(b"orphan");
    store.write_blob(hash.as_bytes(), b"orphan").unwrap();
    std::fs::remove_file(store.object_path_for_hash(&hash.to_hex())).unwrap();
    let dry = store.garbage_collect_objects(false).unwrap();
    assert_eq!((dry.missing_object_files, dry.deleted_rows), (1, 0));
    let done = store.garbage_collect_objects(true).unwrap();
    assert_eq!((done.missing_object_files, done.deleted_rows), (1, 1));
    assert!(store.has_blob(live.as_bytes()));
    assert_eq!(store.quota_report().unwrap().object_count, 1);
    assert_eq!(store.garbage_collect_objects(true).unwrap().deleted_rows, 0);
}

#[cfg(unix)]
#[test]
fn object_symlink_escape_cannot_delete_an_outside_file() {
    let (mut store, temporary) = create_store();
    let hash = ContentHash::new(b"orphan");
    store.write_blob(hash.as_bytes(), b"orphan").unwrap();
    let path = store.object_path_for_hash(&hash.to_hex());
    let outside = temporary.path().join("outside.bin");
    std::fs::write(&outside, b"keep").unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    store.set_setting("fresh_write_grace_hours", "0").unwrap();
    assert!(store.garbage_collect_objects(true).is_err());
    assert!(store.delete_blob(hash.as_bytes()).is_err());
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, b"orphan").unwrap();
    assert_eq!(store.garbage_collect_objects(true).unwrap().deleted_rows, 1);
}

#[test]
fn core_gc_rejects_missing_content_references_and_keeps_orphans() {
    use ai_history_core::gc::{GcExecutor, GcOptions};
    let (mut store, _temporary) = create_store();
    let (live, orphan, _, _) = plan_fixture(&mut store, false);
    store.inner.delete_blob(live.as_bytes()).unwrap();
    assert!(GcExecutor::execute(&store.inner, &GcOptions::default().with_execute()).is_err());
    assert!(store.inner.has_blob(orphan.as_bytes()));
}
