# One-command self-signed release smoke (ADR-316).
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/self_sign_smoke.ps1
#   powershell -ExecutionPolicy Bypass -File tools/self_sign_smoke.ps1 -NoInstaller
#
# What it does:
#   1. creates a temporary code-signing certificate in CurrentUser\My;
#   2. runs tools/package.ps1 with NGY_SIGN_CERT pointing at that certificate
#      and -Dist pointing at a temp folder, so the real dist/ is untouched;
#   3. runs tools/release_smoke.ps1 against the signed temp dist, exercising
#      the signed-update + NGY_UPDATE_SIGNER paths (ADR-314);
#   4. always removes the temporary certificate and temp folder, and restores
#      any NGY_SIGN_CERT / NGY_SIGN_PASS / NGY_SIGN_TIMESTAMP that was set.
#
# The temporary certificate is self-signed: Authenticode reports UnknownError
# for trust, which is expected; the updater pins the thumbprint instead of
# trusting the chain (ADR-312 / ADR-313).
param(
    [switch]$NoInstaller
)

$ErrorActionPreference = "Stop"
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
foreach ($name in @("NGY_SIGN_CERT", "NGY_SIGN_PASS", "NGY_SIGN_TIMESTAMP")) {
    $savedEnv[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
}

$thumbprint = ""
try {
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=ngy agent self-sign smoke" -CertStoreLocation Cert:\CurrentUser\My -KeyExportPolicy Exportable -NotAfter (Get-Date).AddDays(2)
    $thumbprint = $cert.Thumbprint
    Write-Host "created temporary code-signing certificate $thumbprint"

    $env:NGY_SIGN_CERT = $thumbprint
    $env:NGY_SIGN_TIMESTAMP = "none"
    Remove-Item -Path "Env:NGY_SIGN_PASS" -ErrorAction SilentlyContinue

    New-Item -ItemType Directory -Path $tempDist -Force | Out-Null
    $packageArgs = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", (Join-Path $PSScriptRoot "package.ps1"), "-Dist", $tempDist)
    if ($NoInstaller) { $packageArgs += "-NoInstaller" }
    & powershell.exe @packageArgs
    if ($LASTEXITCODE -ne 0) {
        throw "package.ps1 failed with exit code $LASTEXITCODE"
    }

    $manifest = Get-Content -LiteralPath (Join-Path $tempDist "latest.json") -Raw -Encoding UTF8 | ConvertFrom-Json
    if ([string]$manifest.signer -ne $thumbprint) {
        throw "signed build manifest signer '$($manifest.signer)' != temporary certificate '$thumbprint'"
    }

    $smokeArgs = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", (Join-Path $PSScriptRoot "release_smoke.ps1"), "-Dist", $tempDist)
    if ($NoInstaller) { $smokeArgs += "-NoInstaller" }
    & powershell.exe @smokeArgs
    if ($LASTEXITCODE -ne 0) {
        throw "release_smoke.ps1 failed with exit code $LASTEXITCODE"
    }
    Write-Host "self-signed release smoke passed ($thumbprint)"
} finally {
    foreach ($name in @("NGY_SIGN_CERT", "NGY_SIGN_PASS", "NGY_SIGN_TIMESTAMP")) {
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
