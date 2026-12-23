# One-command release (ADR-319): version consistency -> quality gate -> package
# -> release smoke. Signing is optional and driven by NGY_SIGN_CERT (Authenticode)
# and NGY_UPDATE_SIGN_KEY (Ed25519 manifest signature, ADR-335), exactly as in
# package.ps1 / release_smoke.ps1.
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/release.ps1
#   powershell -ExecutionPolicy Bypass -File tools/release.ps1 -NoInstaller
#   powershell -ExecutionPolicy Bypass -File tools/release.ps1 -Dist <folder> -Notes "..."
#
# Steps:
#   1. Cargo.toml version must be MAJOR.MINOR.PATCH and match both the
#      ngy-rust-agent entry in Cargo.lock and the default AppVersion in
#      tools/installer.iss.
#   2. tools/check.ps1: fmt, check, clippy -D warnings, test, build.
#   3. tools/package.ps1: release build, zip, installer (unless -NoInstaller),
#      optional Authenticode signing, and latest.json.
#   4. tools/release_smoke.ps1: manifest / zip / signature checks, portable and
#      installer auto-update, six-language install / upgrade / uninstall, and
#      the signed-update rejection cases when NGY_SIGN_CERT is configured.
#
# Refuses to run while ngy-rust-agent is running: the check build and release
# packaging both need to replace the exe, and the smoke test requires a clean
# install state.
param(
    [switch]$NoInstaller,
    [string]$Notes = "",
    [string]$Dist = ""
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "signing.ps1")
$root = Split-Path -Parent $PSScriptRoot

$running = @(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) {
    throw "close ngy-rust-agent before releasing (found $($running.Count) process(es))"
}

function Get-CargoVersion {
    $line = Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1
    if (-not $line) { throw "Cargo.toml has no package version" }
    return $line.Matches.Groups[1].Value
}

function Get-LockVersion {
    $lock = Join-Path $root "Cargo.lock"
    if (-not (Test-Path -LiteralPath $lock)) { throw "Cargo.lock not found" }
    $text = Get-Content -LiteralPath $lock -Raw
    if ($text -notmatch '(?m)^name = "ngy-rust-agent"\r?\nversion = "([^"]+)"') {
        throw "Cargo.lock has no ngy-rust-agent package entry"
    }
    return $Matches[1]
}

function Get-InstallerVersion {
    $iss = Join-Path $root "tools\installer.iss"
    $line = Select-String -Path $iss -Pattern '^\s*#define\s+AppVersion\s+"([^"]+)"' |
        Select-Object -First 1
    if (-not $line) { throw "tools\installer.iss has no default AppVersion" }
    return $line.Matches.Groups[1].Value
}

$version = Get-CargoVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Cargo.toml version '$version' is not MAJOR.MINOR.PATCH"
}
$lockVersion = Get-LockVersion
if ($lockVersion -ne $version) {
    throw "Cargo.lock version '$lockVersion' != Cargo.toml version '$version' (run cargo check to refresh the lockfile)"
}
$issVersion = Get-InstallerVersion
if ($issVersion -ne $version) {
    throw "tools/installer.iss default AppVersion '$issVersion' != Cargo.toml version '$version'"
}
Write-Host "ok version $version (Cargo.toml, Cargo.lock, installer.iss)"

$sign = Get-SignConfig
if ($sign) {
    Write-Host "code signing configured ($($sign.Thumbprint))"
} else {
    Write-Host "code signing not configured; unsigned release (set NGY_SIGN_CERT to sign)"
}
if ($env:NGY_UPDATE_SIGN_KEY -and $env:NGY_UPDATE_SIGN_KEY.Trim()) {
    Write-Host "manifest signing configured (NGY_UPDATE_SIGN_KEY)"
} else {
    Write-Host "manifest signing not configured; latest.json will be unsigned (set NGY_UPDATE_SIGN_KEY to sign)"
}

function Invoke-ReleaseStep {
    param(
        [string]$Label,
        [string]$Script,
        [string[]]$ScriptArguments
    )
    Write-Host "==> $Label"
    $arguments = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", (Join-Path $PSScriptRoot $Script)) + $ScriptArguments
    & powershell.exe @arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Label failed with exit code $LASTEXITCODE"
    }
}

$packageArgs = @()
if ($NoInstaller) { $packageArgs += "-NoInstaller" }
if ($Notes) { $packageArgs += @("-Notes", $Notes) }
if ($Dist) { $packageArgs += @("-Dist", $Dist) }

$smokeArgs = @()
if ($NoInstaller) { $smokeArgs += "-NoInstaller" }
if ($Dist) { $smokeArgs += @("-Dist", $Dist) }

Invoke-ReleaseStep "quality gate (tools/check.ps1)" "check.ps1" @()
Invoke-ReleaseStep "package (tools/package.ps1)" "package.ps1" $packageArgs
Invoke-ReleaseStep "release smoke (tools/release_smoke.ps1)" "release_smoke.ps1" $smokeArgs
Write-Host "release $version passed (check, package, smoke)"
