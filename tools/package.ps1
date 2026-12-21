# Build the release executable and stage it under dist/ as a zip (ADR-283).
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1 -NoInstaller
#
# Output: dist/ngy-agent-<version>-windows-x64/ngy-rust-agent.exe + README.md +
# portable.txt, the matching zip, and — when Inno Setup's ISCC.exe is available
# (NGY_ISCC, PATH, or the usual install folders) — the installer
# dist/ngy-agent-<version>-windows-x64-setup.exe (ADR-298). dist/ is ignored by
# git; release builds embed the icon and version resource from build.rs.
param(
    [switch]$NoInstaller
)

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

    if (-not $NoInstaller) {
        # Inno Setup is not a build dependency of the app: probe for its
        # compiler and skip the installer (with a note) when it is missing.
        $iscc = $env:NGY_ISCC
        if (-not $iscc) {
            $command = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
            if ($command) {
                $iscc = $command.Source
            }
        }
        if (-not $iscc) {
            $probes = @(
                (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 7\ISCC.exe"),
                (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
            )
            foreach ($base in @(${env:ProgramFiles(x86)}, $env:ProgramFiles)) {
                if ($base) {
                    $probes += (Join-Path $base "Inno Setup 7\ISCC.exe")
                    $probes += (Join-Path $base "Inno Setup 6\ISCC.exe")
                }
            }
            $iscc = $probes | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
        }
        if ($iscc) {
            & $iscc "/DAppVersion=$version" (Join-Path $root "tools\installer.iss")
            if ($LASTEXITCODE -ne 0) {
                throw "ISCC failed with exit code $LASTEXITCODE"
            }
            Write-Host "installer $(Join-Path $root "dist\$name-setup.exe")"
        } else {
            Write-Host "Inno Setup (ISCC.exe) not found; skipped installer (set NGY_ISCC to build it)"
        }
    }
} finally {
    Pop-Location
}
