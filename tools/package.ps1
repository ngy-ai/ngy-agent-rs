# Build the release executable and stage it under dist/ as a zip (ADR-283).
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1
#
# Output: dist/ngy-agent-<version>-windows-x64/ngy-rust-agent.exe + README.md +
# portable.txt and the matching zip beside it. dist/ is ignored by git; release
# builds embed the icon and version resource from build.rs.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo build --release
    $version = (Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1).Matches.Groups[1].Value
    $name = "ngy-agent-$version-windows-x64"
    $stage = Join-Path $root "dist\$name"
    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $root "target\release\ngy-rust-agent.exe") -Destination $stage
    Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $stage
    # Portable marker (ADR-290, ADR-292): the extracted zip keeps the database,
    # settings, attachments and caches beside the exe; delete this file to store
    # data under %LOCALAPPDATA% instead.
    Set-Content -LiteralPath (Join-Path $stage "portable.txt") -Encoding ascii -Value @(
        "NGY Agent portable mode: database, backups, .env, settings and caches live beside this exe.",
        "Delete this file to store the database under %LOCALAPPDATA%\ngy-rust-agent instead."
    )
    $zip = Join-Path $root "dist\$name.zip"
    if (Test-Path -LiteralPath $zip) {
        Remove-Item -LiteralPath $zip -Force
    }
    Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
    Write-Host "packaged $zip"
} finally {
    Pop-Location
}
