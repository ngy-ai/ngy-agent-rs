# Build the release executable and stage it under dist/ as a zip (ADR-283).
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1 -NoInstaller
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
    [string]$Notes = ""
)

function Find-SignTool {
    $candidate = $env:NGY_SIGNTOOL
    if ($candidate) {
        if (-not (Test-Path -LiteralPath $candidate)) {
            throw "NGY_SIGNTOOL does not exist: $candidate"
        }
        return $candidate
    }
    $command = Get-Command "signtool.exe" -ErrorAction SilentlyContinue
    if ($command) {
        return $command.Source
    }
    $bases = @()
    if (${env:ProgramFiles(x86)}) {
        $bases += (Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin")
    }
    if ($env:ProgramFiles) {
        $bases += (Join-Path $env:ProgramFiles "Windows Kits\10\bin")
    }
    foreach ($base in $bases) {
        if (Test-Path -LiteralPath $base) {
            $found = Get-ChildItem -Path (Join-Path $base "*\x64\signtool.exe") -ErrorAction SilentlyContinue |
                Sort-Object FullName -Descending | Select-Object -First 1
            if ($found) {
                return $found.FullName
            }
        }
    }
    return $null
}

function Get-SignConfig {
    $raw = $env:NGY_SIGN_CERT
    if (-not $raw -or -not $raw.Trim()) {
        return $null
    }
    $cert = $raw.Trim()
    $signtool = Find-SignTool
    if (-not $signtool) {
        throw "NGY_SIGN_CERT is set but signtool.exe was not found (set NGY_SIGNTOOL or install the Windows SDK)"
    }
    $config = @{
        SignTool   = $signtool
        Pfx        = $null
        Password   = $env:NGY_SIGN_PASS
        Thumbprint = $null
        Machine    = $false
        Timestamp  = $null
    }
    $isPfx = ($cert -match '[\\/]' -or $cert -match '\.(pfx|p12)$' -or (Test-Path -LiteralPath $cert))
    if ($isPfx) {
        if (-not (Test-Path -LiteralPath $cert -PathType Leaf)) {
            throw "NGY_SIGN_CERT points to a missing .pfx file: $cert"
        }
        $config.Pfx = (Resolve-Path -LiteralPath $cert).Path
        try {
            $pfx = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($config.Pfx, [string]$config.Password)
            $config.Thumbprint = $pfx.Thumbprint
        } catch {
            # A wrong password or unreadable PFX is reported by signtool below.
        }
    } else {
        $thumb = ($cert -replace '\s', '').ToUpperInvariant()
        if ($thumb -notmatch '^[0-9A-F]{40}$') {
            throw "NGY_SIGN_CERT must be a 40-character certificate thumbprint or a .pfx path (got '$cert')"
        }
        $config.Thumbprint = $thumb
        if (Test-Path -LiteralPath "Cert:\CurrentUser\My\$thumb") {
            $config.Machine = $false
        } elseif (Test-Path -LiteralPath "Cert:\LocalMachine\My\$thumb") {
            $config.Machine = $true
        } else {
            throw "code signing certificate $thumb was not found in CurrentUser\My or LocalMachine\My"
        }
    }
    $timestamp = $env:NGY_SIGN_TIMESTAMP
    if ($null -eq $timestamp -or -not $timestamp.Trim()) {
        $timestamp = "http://timestamp.digicert.com"
    }
    $timestamp = $timestamp.Trim()
    if ($timestamp -notin @("none", "off", "-")) {
        $config.Timestamp = $timestamp
    }
    return $config
}

function Invoke-SignFile {
    param([hashtable]$Config, [string]$Path, [string]$Label)
    $arguments = @("sign", "/fd", "sha256", "/d", "ngy agent")
    if ($Config.Pfx) {
        $arguments += @("/f", $Config.Pfx)
        if ($Config.Password) {
            $arguments += @("/p", $Config.Password)
        }
    } else {
        $arguments += @("/sha1", $Config.Thumbprint)
        if ($Config.Machine) {
            $arguments += "/sm"
        }
    }
    if ($Config.Timestamp) {
        $arguments += @("/tr", $Config.Timestamp, "/td", "sha256")
    }
    $arguments += $Path
    $signOutput = & $Config.SignTool @arguments 2>&1
    if ($LASTEXITCODE -ne 0) {
        $detail = ($signOutput | Select-Object -Last 2) -join "; "
        throw "signtool failed to sign $Label (exit code $LASTEXITCODE): $detail"
    }
    $signature = Get-AuthenticodeSignature -LiteralPath $Path
    if (-not $signature.SignerCertificate) {
        throw "signtool reported success but $Label has no Authenticode signature"
    }
    if ($Config.Thumbprint -and $signature.SignerCertificate.Thumbprint -ne $Config.Thumbprint) {
        throw "signed $Label with certificate $($signature.SignerCertificate.Thumbprint), expected $($Config.Thumbprint)"
    }
    $thumbprint = $signature.SignerCertificate.Thumbprint
    Write-Host "signed $Label ($thumbprint)"
    return $thumbprint
}

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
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
    $stage = Join-Path $root "dist\$name"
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
    $zip = Join-Path $root "dist\$name.zip"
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
            & $iscc "/DAppVersion=$version" (Join-Path $root "tools\installer.iss")
            if ($LASTEXITCODE -ne 0) {
                throw "ISCC failed with exit code $LASTEXITCODE"
            }
            $builtInstaller = $true
            if ($sign) {
                $signerThumbprint = Invoke-SignFile -Config $sign -Path (Join-Path $root "dist\$name-setup.exe") -Label "installer"
            }
            Write-Host "installer $(Join-Path $root "dist\$name-setup.exe")"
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
        $setupPath = Join-Path $root "dist\$name-setup.exe"
        $manifest.installer = [ordered]@{
            url    = (Split-Path -Leaf $setupPath)
            sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $setupPath).Hash.ToLowerInvariant()
            size   = (Get-Item -LiteralPath $setupPath).Length
        }
    }
    $manifestPath = Join-Path $root "dist\latest.json"
    $manifestJson = $manifest | ConvertTo-Json -Depth 4
    [System.IO.File]::WriteAllText($manifestPath, $manifestJson, (New-Object System.Text.UTF8Encoding($false)))
    Write-Host "manifest $manifestPath"
} finally {
    Pop-Location
}
