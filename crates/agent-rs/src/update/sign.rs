//! Ed25519 signing of the update manifest (ADR-335).
//!
//! `NGY_UPDATE_SIGNER` (ADR-313) pins the Authenticode certificate the
//! downloaded artifact must carry, but the manifest itself is plain JSON:
//! without a pin, whoever can replace `latest.json` can swap `signer` and the
//! hashes for their own release. This module closes that hole by signing the
//! manifest itself:
//!
//! * the release tooling (with `NGY_UPDATE_SIGN_KEY` set) adds a `"signature"`
//!   field holding the hex Ed25519 signature of the canonical JSON of the
//!   manifest without that field;
//! * the app (with `NGY_UPDATE_PUBLIC_KEY` pinned in the environment or
//!   `.env`) verifies the signature before comparing versions or downloading
//!   anything: a missing or mismatched signature is refused.
//!
//! Canonical JSON means object keys sorted recursively, arrays kept in order,
//! and no insignificant whitespace. Both the signer and the verifier build it
//! from the parsed `serde_json::Value`, so reformatting or reordering keys
//! does not break the signature while changing any value does.

use std::fs;
use std::path::Path;

use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde_json::{Map, Value};

/// Environment variable (also read from the `.env` beside the database) that
/// pins the expected Ed25519 public key of the update manifest (64 hex chars).
pub const PUBLIC_KEY_ENV: &str = "NGY_UPDATE_PUBLIC_KEY";

/// Normalise an Ed25519 public key to lowercase hex (64 characters),
/// accepting spaces, colons and dashes like the signer thumbprint.
pub fn normalize_public_key(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':' && *c != '-')
        .collect();
    (cleaned.len() == 64 && cleaned.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| cleaned.to_ascii_lowercase())
}

/// Parse the app-side public-key pin. Blank or absent means "not pinned".
pub fn parse_public_key_pin(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    normalize_public_key(value)
        .map(Some)
        .ok_or_else(|| format!("{PUBLIC_KEY_ENV} must be a 64-character Ed25519 public key (hex)"))
}

fn hex_bytes(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).ok())
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Canonical JSON: object keys sorted at every level, compact separators.
fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).expect("string key serialises"));
                out.push(':');
                write_canonical(&map[*key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).expect("JSON value serialises")),
    }
}

/// The bytes covered by `"signature"`: the manifest object without that field,
/// in canonical JSON form.
pub fn canonical_manifest_payload(value: &Value) -> Result<String, String> {
    let object = value.as_object().ok_or("manifest must be a JSON object")?;
    let mut copy = Map::new();
    for (key, item) in object {
        if key != "signature" {
            copy.insert(key.clone(), item.clone());
        }
    }
    let mut out = String::new();
    write_canonical(&Value::Object(copy), &mut out);
    Ok(out)
}

fn parse_manifest_value(text: &str) -> Result<Value, String> {
    serde_json::from_str(text.trim_start_matches('\u{FEFF}'))
        .map_err(|error| format!("manifest is not valid JSON: {error}"))
}

/// Verify `text`'s `"signature"` against `public_key_hex` (64 hex chars).
pub fn verify_manifest_signature(text: &str, public_key_hex: &str) -> Result<(), String> {
    let public_key_hex = normalize_public_key(public_key_hex)
        .ok_or_else(|| "update public key must be 64 hex characters".to_string())?;
    let value = parse_manifest_value(text)?;
    let object = value.as_object().ok_or("manifest must be a JSON object")?;
    let signature = match object.get("signature") {
        Some(Value::String(text)) if !text.trim().is_empty() => text.trim(),
        Some(Value::String(_)) | None => {
            return Err(format!(
                "manifest has no \"signature\", but {PUBLIC_KEY_ENV} pins {public_key_hex}"
            ));
        }
        Some(_) => return Err("manifest \"signature\" must be a string".to_string()),
    };
    let signature = hex_bytes(signature)
        .filter(|bytes| bytes.len() == 64)
        .ok_or_else(|| "manifest \"signature\" must be 128 hex characters".to_string())?;
    let public_key = hex_bytes(&public_key_hex).expect("normalised public key is 64 hex chars");
    let payload = canonical_manifest_payload(&value)?;
    UnparsedPublicKey::new(&ED25519, &public_key)
        .verify(payload.as_bytes(), &signature)
        .map_err(|_| {
            format!("manifest signature does not match the pinned {PUBLIC_KEY_ENV} public key")
        })
}

/// Generate a fresh Ed25519 key pair: PKCS#8 v2 private key bytes and the
/// public key as 64 lowercase hex characters.
pub fn generate_key_pair() -> Result<(Vec<u8>, String), String> {
    let key_pair =
        Ed25519KeyPair::generate().map_err(|_| "generate Ed25519 key failed".to_string())?;
    let pkcs8 = key_pair
        .to_pkcs8()
        .map_err(|_| "encode Ed25519 private key failed".to_string())?;
    Ok((
        pkcs8.as_ref().to_vec(),
        to_hex(key_pair.public_key().as_ref()),
    ))
}

fn key_pair_from_pkcs8(private_key: &[u8]) -> Result<Ed25519KeyPair, String> {
    Ed25519KeyPair::from_pkcs8(private_key)
        .map_err(|_| "not a valid Ed25519 PKCS#8 private key".to_string())
}

/// The public key (64 hex chars) belonging to a PKCS#8 private key.
pub fn public_key_of_private_key(private_key: &[u8]) -> Result<String, String> {
    let key_pair = key_pair_from_pkcs8(private_key)?;
    Ok(to_hex(key_pair.public_key().as_ref()))
}

/// Sign a manifest: adds or replaces the `"signature"` field and returns the
/// new JSON text plus the public key hex.
pub fn sign_manifest_text(text: &str, private_key: &[u8]) -> Result<(String, String), String> {
    let key_pair = key_pair_from_pkcs8(private_key)?;
    let mut value = parse_manifest_value(text)?;
    let payload = canonical_manifest_payload(&value)?;
    let signature = key_pair.sign(payload.as_bytes());
    let object = value
        .as_object_mut()
        .ok_or("manifest must be a JSON object")?;
    object.insert(
        "signature".to_string(),
        Value::String(to_hex(signature.as_ref())),
    );
    let mut text = serde_json::to_string_pretty(&value)
        .map_err(|error| format!("serialise signed manifest: {error}"))?;
    text.push('\n');
    Ok((text, to_hex(key_pair.public_key().as_ref())))
}

/// Write a fresh private key file (raw PKCS#8 bytes) and return its public
/// key hex. An existing file is never overwritten.
pub fn write_new_private_key(path: &Path) -> Result<String, String> {
    if path.exists() {
        return Err(format!(
            "refusing to overwrite existing private key {}",
            path.display()
        ));
    }
    let (bytes, public) = generate_key_pair()?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    fs::write(path, &bytes).map_err(|error| format!("write {}: {error}", path.display()))?;
    Ok(public)
}

/// Sign the manifest file in place with the PKCS#8 private key at `key`.
pub fn sign_manifest_file(manifest: &Path, key: &Path) -> Result<String, String> {
    let text = fs::read_to_string(manifest)
        .map_err(|error| format!("read manifest {}: {error}", manifest.display()))?;
    let private_key =
        fs::read(key).map_err(|error| format!("read private key {}: {error}", key.display()))?;
    let (signed, public) = sign_manifest_text(&text, &private_key)?;
    fs::write(manifest, signed)
        .map_err(|error| format!("write manifest {}: {error}", manifest.display()))?;
    Ok(public)
}

/// Verify the manifest file's signature against a 64-hex public key.
pub fn verify_manifest_file(manifest: &Path, public_key_hex: &str) -> Result<(), String> {
    let text = fs::read_to_string(manifest)
        .map_err(|error| format!("read manifest {}: {error}", manifest.display()))?;
    verify_manifest_signature(&text, public_key_hex)
}
