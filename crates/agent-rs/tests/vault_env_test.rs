//! Process-wide `VAULT_*` environment switches, in their own test binary so
//! they cannot race the other vault tests.

use std::path::Path;

use agent_rs::tools::vault_http::request::{
    DEFAULT_TIMEOUT_SECONDS, MAX_TIMEOUT_SECONDS, timeout_seconds,
};
use agent_rs::vault_store::{VAULT_FILE_ENV, default_vault_path};
use tempfile::TempDir;

#[test]
fn vault_env_overrides_path_and_timeout() {
    let directory = TempDir::new().unwrap();
    let override_path = directory.path().join("elsewhere.json");
    // SAFETY: this test binary has exactly one test, so no other test thread
    // reads the environment while these values are set.
    unsafe {
        std::env::set_var(VAULT_FILE_ENV, &override_path);
        std::env::set_var("VAULT_HTTP_TIMEOUT_SECONDS", "7.5");
    }
    assert_eq!(
        default_vault_path(Some(Path::new("C:/work/monitor.db"))),
        override_path
    );
    assert_eq!(timeout_seconds(), 7.5);

    unsafe {
        std::env::set_var("VAULT_HTTP_TIMEOUT_SECONDS", "999");
    }
    assert_eq!(timeout_seconds(), MAX_TIMEOUT_SECONDS);

    unsafe {
        std::env::set_var("VAULT_HTTP_TIMEOUT_SECONDS", "not-a-number");
    }
    assert_eq!(timeout_seconds(), DEFAULT_TIMEOUT_SECONDS);

    unsafe {
        std::env::remove_var("VAULT_HTTP_TIMEOUT_SECONDS");
        std::env::remove_var(VAULT_FILE_ENV);
    }
}
