# One-command self-signed release smoke (ADR-316 / ADR-335).
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/self_sign_smoke.ps1
#   powershell -ExecutionPolicy Bypass -File tools/self_sign_smoke.ps1 -NoInstaller
#
# What it does:
#   1. creates a temporary code-signing certificate in CurrentUser\My;
#   2. creates a temporary Ed25519 manifest key (update-sign keygen);
#   3. runs tools/package.ps1 with NGY_SIGN_CERT pointing at that certificate,
#      NGY_UPDATE_SIGN_KEY at the temp key and -Dist pointing at a temp folder,
#      so the real dist/ is untouched;
#   4. runs tools/release_smoke.ps1 against the signed temp dist with
#      NGY_UPDATE_PUBLIC_KEY set, exercising the signed-update +
#      NGY_UPDATE_SIGNER paths (ADR-314) and the signed-manifest paths
#      (ADR-335);
#   5. always removes the temporary certificate, key and temp folder, and
#      restores any NGY_SIGN_CERT / NGY_SIGN_PASS / NGY_SIGN_TIMESTAMP /
#      NGY_UPDATE_SIGN_KEY / NGY_UPDATE_PUBLIC_KEY that was set.
#
# The temporary certificate is self-signed: Authenticode reports UnknownError
# for trust, which is expected; the updater pins the thumbprint instead of
# trusting the chain (ADR-312 / ADR-313).
param(
    [switch]$NoInstaller
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "signing.ps1")
$root = Split-Path -Parent $PSScriptRoot
$tempBase = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath()).TrimEnd('\') + '\'
$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("ngy-self-sign-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$tempDist = Join-Path $tempRoot "dist"

$running = @(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) {
    throw "close ngy-rust-agent before running the self-signed smoke (found $($running.Count) process(es))"
}
if (-not (Get-Command "New-SelfSignedCertificate" -ErrorAction SilentlyContinue)) {
    throw "New-SelfSignedCertificate is not available (install the PowerShell PKI module)"
}

$savedEnv = @{}
foreach ($name in @("NGY_SIGN_CERT", "NGY_SIGN_PASS", "NGY_SIGN_TIMESTAMP", "NGY_UPDATE_SIGN_KEY", "NGY_UPDATE_PUBLIC_KEY")) {
    $savedEnv[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
}

$thumbprint = ""
try {
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=ngy agent self-sign smoke" -CertStoreLocation Cert:\CurrentUser\My -KeyExportPolicy Exportable -NotAfter (Get-Date).AddDays(2)
    $thumbprint = $cert.Thumbprint
    Write-Host "created temporary code-signing certificate $thumbprint"

    # Temporary Ed25519 key for signing latest.json (ADR-335).
    $updateSignKey = Join-Path $tempRoot "update-sign.key"
    $updateSigner = Get-UpdateSignerPath
    $keyOutput = & $updateSigner keygen $updateSignKey
    $keyExit = $LASTEXITCODE
    $updatePublicKey = ([string]($keyOutput | Select-Object -Last 1)).Trim()
    if ($keyExit -ne 0 -or $updatePublicKey -notmatch '^[0-9a-f]{64}$') {
        throw "update-sign keygen failed (exit code $keyExit)"
    }
    Write-Host "created temporary Ed25519 manifest key $updatePublicKey"

    $env:NGY_SIGN_CERT = $thumbprint
    $env:NGY_SIGN_TIMESTAMP = "none"
    $env:NGY_UPDATE_SIGN_KEY = $updateSignKey
    $env:NGY_UPDATE_PUBLIC_KEY = $updatePublicKey
    Remove-Item -Path "Env:NGY_SIGN_PASS" -ErrorAction SilentlyContinue

    New-Item -ItemType Directory -Path $tempDist -Force | Out-Null
    $packageArgs = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", (Join-Path $PSScriptRoot "package.ps1"), "-Dist", $tempDist)
    if ($NoInstaller) { $packageArgs += "-NoInstaller" }
    & powershell.exe @packageArgs
    if ($LASTEXITCODE -ne 0) {
        throw "package.ps1 failed with exit code $LASTEXITCODE"
    }

    $manifestPath = Join-Path $tempDist "latest.json"
    $manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    if ([string]$manifest.signer -ne $thumbprint) {
        throw "signed build manifest signer '$($manifest.signer)' != temporary certificate '$thumbprint'"
    }
    $signatureProperty = $manifest.PSObject.Properties["signature"]
    if ($null -eq $signatureProperty -or [string]$signatureProperty.Value -notmatch '^[0-9a-f]{128}$') {
        throw "signed build manifest has no Ed25519 signature"
    }
    & $updateSigner verify $manifestPath $updatePublicKey | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "signed build manifest signature does not verify with $updatePublicKey"
    }
    Write-Host "ok manifest signature ($updatePublicKey)"

    $smokeArgs = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", (Join-Path $PSScriptRoot "release_smoke.ps1"), "-Dist", $tempDist)
    if ($NoInstaller) { $smokeArgs += "-NoInstaller" }
    & powershell.exe @smokeArgs
    if ($LASTEXITCODE -ne 0) {
        throw "release_smoke.ps1 failed with exit code $LASTEXITCODE"
    }
    Write-Host "self-signed release smoke passed ($thumbprint)"
} finally {
    foreach ($name in @("NGY_SIGN_CERT", "NGY_SIGN_PASS", "NGY_SIGN_TIMESTAMP", "NGY_UPDATE_SIGN_KEY", "NGY_UPDATE_PUBLIC_KEY")) {
        if ($null -eq $savedEnv[$name]) {
            Remove-Item -Path "Env:$name" -ErrorAction SilentlyContinue
        } else {
            Set-Item -Path "Env:$name" -Value $savedEnv[$name]
        }
    }
    if ($thumbprint) {
        $certPath = "Cert:\CurrentUser\My\$thumbprint"
        if (Test-Path -LiteralPath $certPath) {
            Remove-Item -LiteralPath $certPath -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path -LiteralPath $certPath) {
            Write-Warning "temporary certificate $thumbprint could not be removed; delete it from Cert:\CurrentUser\My"
        } else {
            Write-Host "removed temporary certificate $thumbprint"
        }
    }
    if (Test-Path -LiteralPath $tempRoot) {
        $resolved = [System.IO.Path]::GetFullPath($tempRoot)
        if ($resolved.StartsWith($tempBase, [System.StringComparison]::OrdinalIgnoreCase)) {
            Remove-Item -LiteralPath $resolved -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
