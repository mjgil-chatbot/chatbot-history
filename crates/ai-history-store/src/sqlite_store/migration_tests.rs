use super::*;

#[test]
fn malformed_migration_version_stops_before_creating_or_replacing_tables() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("malformed-version.db");
    {
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch("CREATE TABLE schema_version(version TEXT PRIMARY KEY, applied_at TEXT NOT NULL); INSERT INTO schema_version VALUES('invalid-version','2026-10-25');").unwrap();
    }
    assert!(matches!(
        SqliteStore::open(&path),
        Err(CoreError::Storage(_))
    ));
    let connection = Connection::open(&path).unwrap();
    let versions: i64 = connection
        .query_row("SELECT COUNT(*) FROM schema_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(versions, 1);
    let session_tables: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='sessions'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(session_tables, 0);
}
