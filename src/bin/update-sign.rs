//! Ed25519 key / manifest helper for the release scripts (ADR-335).
//!
//! Usage:
//!   update-sign keygen <private-key-file>
//!   update-sign public-key <private-key-file>
//!   update-sign sign <manifest.json> <private-key-file>
//!   update-sign verify <manifest.json> <public-key-hex>
//!
//! `keygen`, `public-key` and `sign` print the public key (64 lowercase hex
//! characters) on stdout; `verify` prints `ok`. Errors go to stderr with exit
//! code 1, bad usage with exit code 2.

use std::path::Path;
use std::process::ExitCode;

use agent_rs::update::{
    public_key_of_private_key, sign_manifest_file, verify_manifest_file, write_new_private_key,
};

const USAGE: &str = "usage:\n  update-sign keygen <private-key-file>\n  update-sign public-key <private-key-file>\n  update-sign sign <manifest.json> <private-key-file>\n  update-sign verify <manifest.json> <public-key-hex>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.as_slice() {
        [command, path] if command == "keygen" => write_new_private_key(Path::new(path)),
        [command, path] if command == "public-key" => std::fs::read(path)
            .map_err(|error| format!("read private key {path}: {error}"))
            .and_then(|key| public_key_of_private_key(&key)),
        [command, manifest, key] if command == "sign" => {
            sign_manifest_file(Path::new(manifest), Path::new(key))
        }
        [command, manifest, key] if command == "verify" => {
            verify_manifest_file(Path::new(manifest), key).map(|()| "ok".to_string())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}
