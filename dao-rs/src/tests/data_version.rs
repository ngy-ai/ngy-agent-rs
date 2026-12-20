//! `PRAGMA data_version`: the window's cross-process change detector.

use super::*;

#[test]
fn data_version_moves_only_for_other_connections() {
    let directory = std::env::temp_dir().join(format!(
        "ngy-data-version-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join("monitor_tasks.db");
    let first = Store::open(&path).expect("first connection");
    first
        .conn
        .execute_batch("CREATE TABLE probe (value TEXT NOT NULL);")
        .expect("schema");
    let baseline = first.data_version().expect("baseline");

    let second = Store::open(&path).expect("second connection");
    let second_baseline = second.data_version().expect("second baseline");

    first
        .conn
        .execute("INSERT INTO probe VALUES ('from first')", [])
        .expect("own write");
    assert_eq!(
        first.data_version().expect("after own write"),
        baseline,
        "this connection's own commit must not move its data_version"
    );
    assert_ne!(
        second.data_version().expect("second sees first"),
        second_baseline,
        "another connection must see the commit"
    );

    let second_after_read = second.data_version().expect("second read");
    second
        .conn
        .execute("INSERT INTO probe VALUES ('from second')", [])
        .expect("second write");
    assert_eq!(
        second.data_version().expect("after second own write"),
        second_after_read,
        "second's own commit must not move its data_version"
    );
    assert_ne!(
        first.data_version().expect("first sees second"),
        baseline,
        "first must see the second connection's commit"
    );

    drop(second);
    drop(first);
    let _ = std::fs::remove_dir_all(&directory);
}
