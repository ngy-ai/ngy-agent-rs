# Shared signing helpers (ADR-307 / ADR-312 / ADR-314 / ADR-335).
#
# Dot-sourced by tools/package.ps1 (signing the release) and
# tools/release_smoke.ps1 (re-signing the synthetic next-version exe so the
# smoke can exercise the updater's signature check). NGY_SIGN_CERT is a
# certificate SHA-1 thumbprint (CurrentUser\My or LocalMachine\My) or a .pfx
# path; NGY_SIGN_PASS is the .pfx password and NGY_SIGN_TIMESTAMP the RFC 3161
# URL (default http://timestamp.digicert.com, "none" disables it). signtool.exe
# is taken from NGY_SIGNTOOL, PATH, or the Windows Kits install.
#
# Get-UpdateSignerPath locates the Ed25519 manifest helper (`update-sign.exe`,
# ADR-335): a bin of the root package, built on demand when a release or smoke
# needs it before the next `cargo build --release`.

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
    param([string]$DefaultThumbprint = "")
    $raw = $env:NGY_SIGN_CERT
    if (-not $raw -or -not $raw.Trim()) {
        if (-not $DefaultThumbprint) {
            return $null
        }
        $raw = $DefaultThumbprint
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

function Remove-SignFile {
    param([hashtable]$Config, [string]$Path, [string]$Label)
    $output = & $Config.SignTool remove /s $Path 2>&1
    if ($LASTEXITCODE -ne 0) {
        $detail = ($output | Select-Object -Last 2) -join "; "
        throw "signtool failed to remove the existing signature from $Label (exit code $LASTEXITCODE): $detail"
    }
}

function Get-UpdateSignerPath {
    $root = Split-Path -Parent $PSScriptRoot
    $exe = Join-Path $root "target\release\update-sign.exe"
    if (Test-Path -LiteralPath $exe) {
        return $exe
    }
    Push-Location $root
    try {
        cargo build --release --bin update-sign
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release --bin update-sign failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
    if (-not (Test-Path -LiteralPath $exe)) {
        throw "update-sign.exe was not built at $exe"
    }
    return $exe
}
