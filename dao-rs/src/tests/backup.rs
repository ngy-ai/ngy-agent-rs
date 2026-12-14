//! The write channel's one safety net: a copy that opens and still has the rows.
//!
//! The window refuses to write when this fails, so the property worth testing is
//! not "a file appeared" but "the file is a database whose contents survived".
use super::*;

#[test]
fn backup_to_writes_a_database_that_opens() {
    let directory = std::env::temp_dir().join(format!("ngy-backup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("temp dir");
    let source = directory.join("monitor_tasks.db");
    let store = Store::open(&source).expect("write connection");
    store
        .conn
        .execute_batch(
            "CREATE TABLE probe (value TEXT NOT NULL);
             INSERT INTO probe VALUES ('kept');",
        )
        .expect("schema");

    let target = directory.join("copy.db");
    store.backup_to(&target).expect("backup runs");

    let copy = Store::open_read_only(&target).expect("copy opens read-only");
    let value: String = copy
        .conn
        .query_row("SELECT value FROM probe", [], |row| row.get(0))
        .expect("row survived");
    assert_eq!(value, "kept");
    drop(copy);
    drop(store);
    let _ = std::fs::remove_dir_all(&directory);
}
