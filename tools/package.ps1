# Build the release executable and stage it under dist/ as a zip (ADR-283).
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1 -NoInstaller
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1 -Dist <folder>
#
# Optional Authenticode signing (ADR-307): set NGY_SIGN_CERT to a certificate
# thumbprint (CurrentUser\My or LocalMachine\My) or a .pfx path; NGY_SIGN_PASS
# supplies a .pfx password and NGY_SIGN_TIMESTAMP the RFC 3161 timestamp URL
# (default http://timestamp.digicert.com, "none" disables it). signtool.exe is
# taken from NGY_SIGNTOOL, PATH, or the Windows Kits install. Without
# NGY_SIGN_CERT the release is left unsigned.
# When signed, latest.json also carries "signer" (the certificate thumbprint)
# so the updater can verify the downloaded exe / setup before applying it
# (ADR-312).
# Optional manifest signing (ADR-335): set NGY_UPDATE_SIGN_KEY to an Ed25519
# private key file (created by `update-sign keygen`) and latest.json also
# carries a "signature" field over its canonical JSON; the app pins the
# matching NGY_UPDATE_PUBLIC_KEY and refuses a manifest without a valid
# signature. The public key is printed after signing.
#
# Output: dist/ngy-agent-<version>-windows-x64/ngy-rust-agent.exe + README.md +
# portable.txt, the matching zip, and — when Inno Setup's ISCC.exe is available
# (NGY_ISCC, PATH, or the usual install folders) — the installer
# dist/ngy-agent-<version>-windows-x64-setup.exe (ADR-298), plus the update
# manifest dist/latest.json (ADR-299) that the app reads through NGY_UPDATE_URL.
# dist/ is ignored by git; release builds embed the icon and version resource
# from build.rs.
param(
    [switch]$NoInstaller,
    [string]$Notes = "",
    [string]$Dist = ""
)

. (Join-Path $PSScriptRoot "signing.ps1")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $Dist) {
    $Dist = Join-Path $root "dist"
}
if (-not (Test-Path -LiteralPath $Dist)) {
    New-Item -ItemType Directory -Path $Dist -Force | Out-Null
}
$Dist = (Resolve-Path -LiteralPath $Dist).Path
Push-Location $root
try {
    $sign = Get-SignConfig
    $signerThumbprint = $null
    if (-not $sign) {
        Write-Host "code signing not configured; skipped signing (set NGY_SIGN_CERT to a thumbprint or .pfx path)"
    }
    cargo build --release
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed with exit code $LASTEXITCODE"
    }
    $version = (Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1).Matches.Groups[1].Value
    $name = "ngy-agent-$version-windows-x64"
    $stage = Join-Path $Dist $name
    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $root "target\release\ngy-rust-agent.exe") -Destination $stage
    Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $stage
    if ($sign) {
        $signerThumbprint = Invoke-SignFile -Config $sign -Path (Join-Path $stage "ngy-rust-agent.exe") -Label "portable exe"
    }
    # Portable marker (ADR-290, ADR-292): the extracted zip keeps the database,
    # settings, attachments and caches beside the exe; delete this file to store
    # data under %LOCALAPPDATA% instead.
    Set-Content -LiteralPath (Join-Path $stage "portable.txt") -Encoding ascii -Value @(
        "NGY Agent portable mode: database, backups, .env, settings and caches live beside this exe.",
        "Delete this file to store the database under %LOCALAPPDATA%\ngy-rust-agent instead."
    )
    $zip = Join-Path $Dist "$name.zip"
    if (Test-Path -LiteralPath $zip) {
        Remove-Item -LiteralPath $zip -Force
    }
    Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
    Write-Host "packaged $zip"

    $builtInstaller = $false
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
            & $iscc "/DAppVersion=$version" "/DStageDir=`"$stage`"" "/DOutputDir=`"$Dist`"" (Join-Path $root "tools\installer.iss")
            if ($LASTEXITCODE -ne 0) {
                throw "ISCC failed with exit code $LASTEXITCODE"
            }
            $builtInstaller = $true
            if ($sign) {
                $signerThumbprint = Invoke-SignFile -Config $sign -Path (Join-Path $Dist "$name-setup.exe") -Label "installer"
            }
            Write-Host "installer $(Join-Path $Dist "$name-setup.exe")"
        } else {
            Write-Host "Inno Setup (ISCC.exe) not found; skipped installer (set NGY_ISCC to build it)"
        }
    }

    # Update manifest (ADR-299): `NGY_UPDATE_URL` points the app at this file.
    # Artifact URLs are relative to it, so the whole dist folder can be copied
    # to any static host or opened as a local directory. A signed release pins
    # the certificate thumbprint in `signer` (ADR-312).
    $manifest = [ordered]@{
        version = $version
        notes   = $Notes
    }
    if ($signerThumbprint) {
        $signerThumbprint = ([string]$signerThumbprint).Trim().ToUpperInvariant()
        if ($signerThumbprint -notmatch '^[0-9A-F]{40}$') {
            throw "signing succeeded but the signer thumbprint is invalid: '$signerThumbprint'"
        }
        $manifest.signer = $signerThumbprint
    }
    $manifest.portable = [ordered]@{
        url    = (Split-Path -Leaf $zip)
        sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
        size   = (Get-Item -LiteralPath $zip).Length
    }
    if ($builtInstaller) {
        $setupPath = Join-Path $Dist "$name-setup.exe"
        $manifest.installer = [ordered]@{
            url    = (Split-Path -Leaf $setupPath)
            sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $setupPath).Hash.ToLowerInvariant()
            size   = (Get-Item -LiteralPath $setupPath).Length
        }
    }
    $manifestPath = Join-Path $Dist "latest.json"
    $manifestJson = $manifest | ConvertTo-Json -Depth 4
    [System.IO.File]::WriteAllText($manifestPath, $manifestJson, (New-Object System.Text.UTF8Encoding($false)))
    Write-Host "manifest $manifestPath"

    # Manifest signature (ADR-335): sign latest.json with the Ed25519 key in
    # NGY_UPDATE_SIGN_KEY, when configured. Without the key the manifest stays
    # unsigned and the app's NGY_UPDATE_PUBLIC_KEY pin (if any) refuses it.
    $updateSignKey = $env:NGY_UPDATE_SIGN_KEY
    if ($updateSignKey -and $updateSignKey.Trim()) {
        $updateSignKey = $updateSignKey.Trim()
        if (-not (Test-Path -LiteralPath $updateSignKey -PathType Leaf)) {
            throw "NGY_UPDATE_SIGN_KEY points to a missing key file: $updateSignKey"
        }
        $updateSigner = Get-UpdateSignerPath
        $signOutput = & $updateSigner sign $manifestPath $updateSignKey
        $signExit = $LASTEXITCODE
        $updatePublicKey = ([string]($signOutput | Select-Object -Last 1)).Trim()
        if ($signExit -ne 0 -or $updatePublicKey -notmatch '^[0-9a-f]{64}$') {
            throw "update-sign failed to sign $manifestPath (exit code $signExit)"
        }
        Write-Host "manifest signed (Ed25519 public key $updatePublicKey)"
    } else {
        Write-Host "manifest not signed (set NGY_UPDATE_SIGN_KEY to sign latest.json)"
    }
} finally {
    Pop-Location
}
