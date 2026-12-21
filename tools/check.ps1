# Local quality gate (ADR-286, ADR-291): fmt + check + clippy (-D warnings) + tests + build.
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/check.ps1
#
# Stops at the first failing step. Close any running window first: the build
# cannot replace a locked exe.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    function Invoke-CargoStep {
        param(
            [string]$Label,
            [string[]]$CargoArguments
        )
        Write-Host "==> $Label"
        & cargo @CargoArguments
        if ($LASTEXITCODE -ne 0) {
            throw "$Label failed with exit code $LASTEXITCODE"
        }
    }

    Invoke-CargoStep "cargo fmt" @("fmt", "--all", "--", "--check")
    Invoke-CargoStep "cargo check" @("check", "--workspace", "--all-targets")
    Invoke-CargoStep "cargo clippy" @("clippy", "--workspace", "--all-targets", "--", "-D", "warnings")
    Invoke-CargoStep "cargo test" @("test", "--workspace")
    Invoke-CargoStep "cargo build" @("build")
    Write-Host "all checks passed"
} finally {
    Pop-Location
}
