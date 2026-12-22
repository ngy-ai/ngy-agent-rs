//! Optional Authenticode signer pinning for downloaded updates (ADR-312 / ADR-313).
//!
//! `latest.json` may carry `"signer": "<40-hex SHA-1 thumbprint>"`. When it
//! does, the downloaded artifact must be Authenticode-signed by that
//! certificate before it can replace the running copy: the installer checks
//! `setup.exe`, the portable path checks the `ngy-rust-agent.exe` inside the
//! zip. SHA-256 already protects the bytes against transport corruption and a
//! mismatched manifest; pinning the signer makes a swapped artifact fail even
//! if someone can rewrite the manifest's hash. The manifest itself is not
//! signed, so a manifest-only pin is only as trustworthy as the channel serving
//! it. `NGY_UPDATE_SIGNER` pins the expected certificate app-side instead: a
//! manifest that drops or changes `signer` is refused before any download.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Normalise a certificate thumbprint to uppercase hex, accepting the usual
/// spaces, colons and dashes. Returns `None` unless it is 40 hex digits.
pub fn normalize_signer(thumbprint: &str) -> Option<String> {
    let cleaned: String = thumbprint
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':' && *c != '-')
        .collect();
    (cleaned.len() == 40 && cleaned.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| cleaned.to_ascii_uppercase())
}

/// Environment variable (also read from the `.env` beside the database) that
/// pins the expected update signer independently of the manifest (ADR-313).
pub const SIGNER_ENV: &str = "NGY_UPDATE_SIGNER";

/// Parse the app-side signer pin. Blank or absent means "not pinned".
pub fn parse_signer_pin(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    normalize_signer(value)
        .map(Some)
        .ok_or_else(|| format!("{SIGNER_ENV} must be a 40-character certificate thumbprint"))
}

/// Decide which signer the downloaded artifact must carry. With a pin set the
/// manifest must name the same certificate (missing or different is refused);
/// without one the manifest's optional `signer` is used as before.
pub fn resolve_update_signer(
    manifest: &super::UpdateManifest,
    pinned: Option<&str>,
) -> Result<Option<String>, String> {
    let Some(expected) = parse_signer_pin(pinned)? else {
        return Ok(manifest.signer.clone());
    };
    match manifest.signer.as_deref() {
        None => Err(format!(
            "manifest has no \"signer\", but {SIGNER_ENV} pins {expected}"
        )),
        Some(actual) if actual.eq_ignore_ascii_case(&expected) => Ok(Some(expected)),
        Some(actual) => Err(format!(
            "manifest signer {actual} does not match {SIGNER_ENV} {expected}"
        )),
    }
}

/// Verify that `path` carries a valid Authenticode signature whose signer
/// certificate matches `expected` (40-hex SHA-1 thumbprint).
pub fn verify_signed_file(path: &Path, expected: &str) -> Result<(), String> {
    let expected = normalize_signer(expected)
        .ok_or_else(|| format!("invalid signer thumbprint {expected:?}"))?;
    #[cfg(windows)]
    {
        windows_verify::verify(path, &expected)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, expected);
        Err("update signature verification is only supported on Windows".to_string())
    }
}

/// Verify a downloaded artifact when the manifest pins a signer. Portable
/// zips are checked by extracting the exe to a temporary file beside the
/// archive; the temporary file never survives.
pub fn verify_artifact_signature(
    artifact: &Path,
    portable: bool,
    signer: Option<&str>,
) -> Result<(), String> {
    let Some(signer) = signer else {
        return Ok(());
    };
    if !portable {
        return verify_signed_file(artifact, signer);
    }
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let parent = artifact.parent().unwrap_or_else(|| Path::new("."));
    let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(
        "{}.{}.{nonce}.verify.exe",
        super::EXE_NAME,
        std::process::id()
    ));
    if let Err(error) = super::extract_portable_exe(artifact, &temp) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    let result = verify_signed_file(&temp, signer);
    let _ = std::fs::remove_file(&temp);
    result
}

#[cfg(windows)]
mod windows_verify {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::Win32::Foundation::{
        CERT_E_EXPIRED, CERT_E_UNTRUSTEDROOT, HANDLE, HWND, TRUST_E_BAD_DIGEST,
        TRUST_E_CERT_SIGNATURE, TRUST_E_NOSIGNATURE,
    };
    use windows::Win32::Security::Cryptography::{
        CERT_CONTEXT, CERT_SHA1_HASH_PROP_ID, CertGetCertificateContextProperty,
    };
    use windows::Win32::Security::WinTrust::{
        CRYPT_PROVIDER_CERT, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
        WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE,
        WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTD_UICONTEXT_EXECUTE,
        WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
        WTHelperProvDataFromStateData, WinVerifyTrust,
    };
    use windows::core::{GUID, PCWSTR};

    pub(super) fn verify(path: &Path, expected: &str) -> Result<(), String> {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut file_info = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: PCWSTR(wide.as_ptr()),
            hFile: HANDLE::default(),
            pgKnownSubject: std::ptr::null_mut(),
        };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 {
                pFile: &mut file_info,
            },
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwProvFlags: WTD_REVOCATION_CHECK_NONE,
            dwUIContext: WTD_UICONTEXT_EXECUTE,
            ..Default::default()
        };
        let mut action: GUID = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let status = unsafe {
            WinVerifyTrust(
                HWND::default(),
                &mut action,
                &mut data as *mut WINTRUST_DATA as *mut c_void,
            )
        };
        let result = check_status(status, &data, expected);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        unsafe {
            WinVerifyTrust(
                HWND::default(),
                &mut action,
                &mut data as *mut WINTRUST_DATA as *mut c_void,
            );
        }
        result
    }

    fn check_status(status: i32, data: &WINTRUST_DATA, expected: &str) -> Result<(), String> {
        // S_OK means the chain is trusted. CERT_E_UNTRUSTEDROOT means the
        // signature and digest are intact but the root is not in the Windows
        // trust store: the pinned thumbprint is the trust anchor here, so a
        // self-signed or private-CA release is accepted once it matches.
        if status != 0 && status != CERT_E_UNTRUSTEDROOT.0 {
            return Err(describe_failure(status));
        }
        let actual = unsafe { signer_thumbprint(data) }.ok_or_else(|| {
            "signature is valid but the signer certificate could not be read".to_string()
        })?;
        if actual.eq_ignore_ascii_case(expected) {
            Ok(())
        } else {
            Err(format!(
                "signer mismatch: manifest expects {expected}, file is signed by {actual}"
            ))
        }
    }

    fn describe_failure(status: i32) -> String {
        if status == TRUST_E_NOSIGNATURE.0 {
            "the file has no valid Authenticode signature".to_string()
        } else if status == TRUST_E_BAD_DIGEST.0 {
            "the Authenticode signature does not match the file contents".to_string()
        } else if status == TRUST_E_CERT_SIGNATURE.0 {
            "the signer certificate signature is invalid".to_string()
        } else if status == CERT_E_EXPIRED.0 {
            "the signing certificate is expired".to_string()
        } else {
            format!("Authenticode verification failed (0x{:08X})", status as u32)
        }
    }

    unsafe fn signer_thumbprint(data: &WINTRUST_DATA) -> Option<String> {
        if data.hWVTStateData.is_invalid() {
            return None;
        }
        let provider = unsafe { WTHelperProvDataFromStateData(data.hWVTStateData) };
        if provider.is_null() {
            return None;
        }
        let signer = unsafe { WTHelperGetProvSignerFromChain(provider, 0, false, 0) };
        if signer.is_null() {
            return None;
        }
        let provider_cert: *mut CRYPT_PROVIDER_CERT =
            unsafe { WTHelperGetProvCertFromChain(signer, 0) };
        if provider_cert.is_null() {
            return None;
        }
        let cert: *const CERT_CONTEXT = unsafe { (*provider_cert).pCert };
        if cert.is_null() {
            return None;
        }
        let mut hash = [0_u8; 20];
        let mut size = hash.len() as u32;
        unsafe {
            CertGetCertificateContextProperty(
                cert,
                CERT_SHA1_HASH_PROP_ID,
                Some(hash.as_mut_ptr().cast()),
                &mut size,
            )
        }
        .ok()?;
        if size as usize != hash.len() {
            return None;
        }
        Some(hash.iter().map(|byte| format!("{byte:02X}")).collect())
    }
}
