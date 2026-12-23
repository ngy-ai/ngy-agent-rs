# Helper functions for tools/release_smoke.ps1 (ADR-302..305 / ADR-307 /
# ADR-311 / ADR-312 / ADR-314 / ADR-317 / ADR-318 / ADR-335).
#
# Dot-sourced by release_smoke.ps1. The functions read the caller's
# script-scope variables ($root, $languages, $languageFiles, $uninstallKey,
# $startMenuShortcut) when they run.

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw $Message
    }
}

function Wait-Until {
    param([scriptblock]$Condition, [string]$Message, [int]$TimeoutSeconds = 60)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while (-not (& $Condition)) {
        if ((Get-Date) -gt $deadline) {
            throw $Message
        }
        Start-Sleep -Milliseconds 200
    }
}

function Write-JsonFile {
    param([string]$Path, $Value)
    $json = $Value | ConvertTo-Json -Depth 6
    [System.IO.File]::WriteAllText($Path, $json, (New-Object System.Text.UTF8Encoding($false)))
}

function Get-Sha256 {
    param([string]$Path)
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}

function Read-Artifact {
    param($Manifest, [string]$Name, [string]$Folder, [bool]$Required)
    $property = $Manifest.PSObject.Properties[$Name]
    if ($null -eq $property -or $null -eq $property.Value) {
        if ($Required) {
            throw "latest.json is missing '$Name'"
        }
        return $null
    }
    $artifact = $property.Value
    $url = [string]$artifact.url
    Assert-True ($url -and ([System.IO.Path]::GetFileName($url) -eq $url)) "latest.json $Name.url must be a plain file name in dist (got '$url')"
    $path = Join-Path $Folder $url
    Assert-True (Test-Path -LiteralPath $path) "latest.json $Name.url points to missing file: $url"
    $sha = ([string]$artifact.sha256).ToLowerInvariant()
    Assert-True ($sha -match '^[0-9a-f]{64}$') "latest.json $Name.sha256 is not 64 hex characters"
    $actualSha = Get-Sha256 -Path $path
    Assert-True ($actualSha -eq $sha) "$Name sha256 mismatch: manifest $sha, file $actualSha"
    $sizeProperty = $artifact.PSObject.Properties["size"]
    Assert-True ($null -ne $sizeProperty) "latest.json $Name.size is missing"
    $size = [int64]$sizeProperty.Value
    $actualSize = (Get-Item -LiteralPath $path).Length
    Assert-True ($size -eq $actualSize) "$Name size mismatch: manifest $size, file $actualSize"
    return [pscustomobject]@{ Path = $path; Sha256 = $sha; Size = $size }
}

function Get-AppUninstallEntries {
    $rootKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall"
    if (-not (Test-Path -LiteralPath $rootKey)) {
        return @()
    }
    return @(Get-ChildItem -LiteralPath $rootKey | Where-Object {
            $item = Get-ItemProperty -LiteralPath $_.PSPath -ErrorAction SilentlyContinue
            $null -ne $item -and $item.DisplayName -eq "ngy agent"
        })
}

function Invoke-Setup {
    param([string]$Path, [string[]]$Arguments, [string]$Label, [int]$TimeoutSeconds = 120)
    $process = Start-Process -FilePath $Path -ArgumentList $Arguments -PassThru
    if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
        try { $process.Kill() } catch { }
        throw "$Label timed out after $TimeoutSeconds s"
    }
    if ($process.ExitCode -ne 0) { throw "$Label failed with exit code $($process.ExitCode)" }
}

function Get-IsccPath {
    $candidates = @()
    if ($env:NGY_ISCC) {
        $candidates += $env:NGY_ISCC
    }
    $command = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($command) {
        $candidates += $command.Source
    }
    $candidates += (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 7\ISCC.exe")
    $candidates += (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    foreach ($base in @(${env:ProgramFiles(x86)}, $env:ProgramFiles)) {
        if ($base) {
            $candidates += (Join-Path $base "Inno Setup 7\ISCC.exe")
            $candidates += (Join-Path $base "Inno Setup 6\ISCC.exe")
        }
    }
    return ($candidates | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1)
}

function Assert-Shortcut {
    param([string]$LinkPath, [string]$ExpectedTarget)
    Assert-True (Test-Path -LiteralPath $LinkPath) "start menu shortcut missing: $LinkPath"
    $shell = New-Object -ComObject WScript.Shell
    $target = $shell.CreateShortcut($LinkPath).TargetPath
    Assert-True ([System.IO.Path]::GetFullPath($target).TrimEnd('\') -eq [System.IO.Path]::GetFullPath($ExpectedTarget).TrimEnd('\')) "start menu shortcut points to '$target', expected '$ExpectedTarget'"
}

function Invoke-Uninstall {
    param([string]$Dir, [string]$Label)
    $uninstaller = Join-Path $Dir "unins000.exe"
    $process = Start-Process -FilePath $uninstaller -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART") -PassThru
    if (-not $process.WaitForExit(60000)) {
        try { $process.Kill() } catch { }
        throw "uninstall ($Label): timed out"
    }
    $deadline = (Get-Date).AddSeconds(30)
    while ((Test-Path -LiteralPath $Dir) -or (Test-Path -LiteralPath $uninstallKey) -or (Test-Path -LiteralPath $startMenuShortcut)) {
        if ((Get-Date) -gt $deadline) {
            throw "uninstall ($Label): install dir, uninstall key or start menu shortcut still present"
        }
        Start-Sleep -Milliseconds 250
    }
}

function Assert-InstallerLanguages {
    $issPath = Join-Path $root "tools\installer.iss"
    Assert-True (Test-Path -LiteralPath $issPath) "installer.iss not found: $issPath"
    $iss = Get-Content -LiteralPath $issPath -Raw -Encoding UTF8
    $section = (($iss -split '(?m)^\[Languages\]')[1] -split '(?m)^\[Tasks\]')[0]
    $lines = @($section -split "`r?`n" | ForEach-Object { $_.Trim() } | Where-Object { $_ -like "Name:*" })
    Assert-True ($lines.Count -eq $languages.Count) "installer.iss must declare $($languages.Count) languages (found $($lines.Count))"
    for ($index = 0; $index -lt $languages.Count; $index++) {
        $lang = $languages[$index]
        $line = $lines[$index]
        Assert-True ($line -like "Name: `"$lang`";*") "installer.iss language #$($index + 1) must be $lang (got: $line)"
        Assert-True ($line.Contains("MessagesFile: `"$($languageFiles[$lang])`"")) "installer.iss $lang must use $($languageFiles[$lang])"
    }
    $auto = @($iss -split "`r?`n" | Where-Object { $_.Trim() -eq "ShowLanguageDialog=auto" })
    Assert-True ($auto.Count -eq 1) "installer.iss must set ShowLanguageDialog=auto"
    Write-Host "ok installer.iss languages (en, zh_CN, zh_TW, fr, de, ru)"
}

function Assert-Signature {
    param([string]$Exe, [string]$Setup, [string]$Signer)
    $sig = Get-AuthenticodeSignature -LiteralPath $Exe
    if ($sig.Status -eq "NotSigned") {
        Assert-True (-not $Signer) "latest.json pins a signer but the release is unsigned"
        Write-Host "ok unsigned release"
        return
    }
    Assert-True ($null -ne $sig.SignerCertificate) "portable exe has no signer certificate"
    Assert-True ($Signer -eq $sig.SignerCertificate.Thumbprint) "latest.json signer '$Signer' != portable exe signer '$($sig.SignerCertificate.Thumbprint)'"
    if ($Setup) {
        $other = Get-AuthenticodeSignature -LiteralPath $Setup
        Assert-True ($null -ne $other.SignerCertificate) "installer has no signer certificate"
        Assert-True ($other.SignerCertificate.Thumbprint -eq $sig.SignerCertificate.Thumbprint) "installer and portable exe are signed by different certificates"
    }
    Write-Host "ok Authenticode signature ($($sig.SignerCertificate.Thumbprint))"
}

function Start-PortableSmokeApp {
    param(
        [string]$Exe,
        [string]$Manifest,
        [string]$Pin,
        [string]$PublicKey = "",
        [string]$AppData,
        [string]$LocalAppData
    )
    $names = @("NGY_DB", "NGY_UI", "NGY_LANG", "NGY_UPDATE_URL", "NGY_UPDATE_SIGNER", "NGY_UPDATE_PUBLIC_KEY", "NGY_UPDATE_AUTO", "LOCALAPPDATA", "APPDATA")
    $saved = @{}
    foreach ($name in $names) {
        $saved[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
    }
    try {
        # Portable mode takes its data paths from portable.txt beside the exe,
        # so NGY_DB / NGY_UI must stay unset for this launch.
        Remove-Item -Path "Env:NGY_DB" -ErrorAction SilentlyContinue
        Remove-Item -Path "Env:NGY_UI" -ErrorAction SilentlyContinue
        if ($Pin) {
            $env:NGY_UPDATE_SIGNER = $Pin
        } else {
            Remove-Item -Path "Env:NGY_UPDATE_SIGNER" -ErrorAction SilentlyContinue
        }
        if ($PublicKey) {
            $env:NGY_UPDATE_PUBLIC_KEY = $PublicKey
        } else {
            Remove-Item -Path "Env:NGY_UPDATE_PUBLIC_KEY" -ErrorAction SilentlyContinue
        }
        $env:NGY_LANG = "en"
        $env:NGY_UPDATE_URL = $Manifest
        $env:NGY_UPDATE_AUTO = "1"
        $env:LOCALAPPDATA = $LocalAppData
        $env:APPDATA = $AppData
        return Start-Process -FilePath $Exe -PassThru
    } finally {
        foreach ($name in $names) {
            if ($null -eq $saved[$name]) {
                Remove-Item -Path "Env:$name" -ErrorAction SilentlyContinue
            } else {
                Set-Item -Path "Env:$name" -Value $saved[$name]
            }
        }
    }
}

function Start-InstalledSmokeApp {
    param(
        [string]$Exe,
        [string]$Manifest,
        [string]$Pin,
        [string]$PublicKey = "",
        [string]$AppData,
        [string]$LocalAppData
    )
    $names = @("NGY_DB", "NGY_UI", "NGY_LANG", "NGY_UPDATE_URL", "NGY_UPDATE_SIGNER", "NGY_UPDATE_PUBLIC_KEY", "NGY_UPDATE_AUTO", "LOCALAPPDATA", "APPDATA")
    $saved = @{}
    foreach ($name in $names) {
        $saved[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
    }
    try {
        $env:NGY_DB = Join-Path $AppData "monitor_tasks.db"
        $env:NGY_UI = Join-Path $AppData "ui.json"
        if ($Pin) {
            $env:NGY_UPDATE_SIGNER = $Pin
        } else {
            Remove-Item -Path "Env:NGY_UPDATE_SIGNER" -ErrorAction SilentlyContinue
        }
        if ($PublicKey) {
            $env:NGY_UPDATE_PUBLIC_KEY = $PublicKey
        } else {
            Remove-Item -Path "Env:NGY_UPDATE_PUBLIC_KEY" -ErrorAction SilentlyContinue
        }
        $env:NGY_LANG = "en"
        $env:NGY_UPDATE_URL = $Manifest
        $env:NGY_UPDATE_AUTO = "1"
        $env:LOCALAPPDATA = $LocalAppData
        $env:APPDATA = $AppData
        return Start-Process -FilePath $Exe -PassThru
    } finally {
        foreach ($name in $names) {
            if ($null -eq $saved[$name]) {
                Remove-Item -Path "Env:$name" -ErrorAction SilentlyContinue
            } else {
                Set-Item -Path "Env:$name" -Value $saved[$name]
            }
        }
    }
}

function Wait-PortableRelaunch {
    param([System.Diagnostics.Process]$OldProcess, [string]$Exe, [string]$Label)
    $deadline = (Get-Date).AddSeconds(60)
    while ($true) {
        $candidate = @(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue | Where-Object {
                $_.Id -ne $OldProcess.Id -and $_.Path -and ([System.IO.Path]::GetFullPath($_.Path).TrimEnd('\') -eq [System.IO.Path]::GetFullPath($Exe).TrimEnd('\'))
            })
        if ($candidate.Count -gt 0) {
            return $candidate[0]
        }
        Assert-True ((Get-Date) -lt $deadline) "$Label`: the helper did not relaunch the app from $Exe"
        Start-Sleep -Milliseconds 200
    }
}

function Stop-SmokeApp {
    param([System.Diagnostics.Process]$App, [string]$Label)
    Stop-Process -Id $App.Id -Force
    Wait-Until -Message "$Label`: the app did not stop" -Condition {
        $null -eq (Get-Process -Id $App.Id -ErrorAction SilentlyContinue)
    }
}

function Assert-PortableUpdateRejected {
    param(
        [System.Diagnostics.Process]$App,
        [string]$Exe,
        [string]$ExpectedSha,
        [string]$UpdatesDir,
        [string]$Label,
        [switch]$DownloadExpected,
        [string]$ExpectedDownloadSha = ""
    )
    Wait-Until -Message "$Label`: the window never appeared" -Condition {
        $current = Get-Process -Id $App.Id -ErrorAction SilentlyContinue
        $null -ne $current -and $current.MainWindowTitle -eq "ngy agent"
    }
    if ($DownloadExpected) {
        Wait-Until -Message "$Label`: the app never downloaded the artifact into $UpdatesDir" -Condition {
            @(Get-ChildItem -LiteralPath $UpdatesDir -Filter "*.zip" -ErrorAction SilentlyContinue).Count -gt 0
        }
        if ($ExpectedDownloadSha) {
            $staged = @(Get-ChildItem -LiteralPath $UpdatesDir -Filter "*.zip" | Select-Object -First 1)[0]
            Assert-True ((Get-Sha256 -Path $staged.FullName) -eq $ExpectedDownloadSha) "$Label`: downloaded artifact sha256 differs from the manifest"
        }
    }
    Start-Sleep -Seconds 3
    if (-not $DownloadExpected) {
        Assert-True (-not (Test-Path -LiteralPath $UpdatesDir)) "$Label`: the app started downloading despite the rejection"
    } else {
        Assert-True (@(Get-ChildItem -LiteralPath $UpdatesDir -Filter "*.verify.exe" -ErrorAction SilentlyContinue).Count -eq 0) "$Label`: the temporary signature-check exe survived"
    }
    Assert-True ((Get-Sha256 -Path $Exe) -eq $ExpectedSha) "$Label`: the exe was replaced despite the rejection"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path (Split-Path -Parent $Exe) "ngy-rust-agent.exe.old"))) "$Label`: the running exe was parked as .old despite the rejection"
    Assert-True (-not $App.HasExited) "$Label`: the app exited after a rejected update"
    Assert-True (@(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue).Count -eq 1) "$Label`: expected exactly one running app"
    Stop-SmokeApp -App $App -Label $Label
}

# Signed portable auto-update + signer pinning (ADR-314). The caller has
# already verified that the release is signed (manifest signer matches the exe
# and installer) and resolved a signing config for that certificate. This
# builds a synthetic next-version zip whose exe is re-signed with the same
# certificate, then proves that:
#   * the matching NGY_UPDATE_SIGNER pin downloads, verifies the Authenticode
#     signer, swaps the exe / README and relaunches;
#   * a mismatched pin, a manifest without "signer", and an unsigned artifact
#     are all rejected without replacing the exe.
function Invoke-SignedPortableUpdateSmoke {
    param(
        [string]$TempRoot,
        [string]$ZipDir,
        [string]$NextVersion,
        [string]$CargoVersion,
        [string]$ManifestSigner,
        [hashtable]$SignConfig,
        [string]$UnsignedZipPath,
        [string]$UnsignedZipSha,
        [long]$UnsignedZipSize
    )
    $releaseExe = Join-Path $ZipDir "ngy-rust-agent.exe"
    $releaseExeSha = Get-Sha256 -Path $releaseExe

    # Appending marker bytes changes the hash but invalidates the release
    # signature, so sign the synthetic exe again with the same certificate
    # before zipping it.
    $stage = Join-Path $TempRoot "signed-next-stage"
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Copy-Item -Path (Join-Path $ZipDir "*") -Destination $stage -Recurse
    $nextExe = Join-Path $stage "ngy-rust-agent.exe"
    # Strip the release signature first: appending bytes after an existing
    # certificate table makes signtool refuse to sign (0x800700C1).
    Remove-SignFile -Config $SignConfig -Path $nextExe -Label "synthetic signed next-version exe"
    [System.IO.File]::AppendAllText($nextExe, "`nngy-synthetic-signed-portable-$NextVersion`n", (New-Object System.Text.UTF8Encoding($false)))
    $nextReadme = Join-Path $stage "README.md"
    [System.IO.File]::AppendAllText($nextReadme, "`nSynthetic signed next-version README: the signed portable update must refresh README.md.`n", (New-Object System.Text.UTF8Encoding($false)))
    $nextReadmeSha = Get-Sha256 -Path $nextReadme
    $signedThumbprint = Invoke-SignFile -Config $SignConfig -Path $nextExe -Label "synthetic signed next-version exe"
    Assert-True ($signedThumbprint -eq $ManifestSigner) "signed auto-update: synthetic exe signer '$signedThumbprint' != release signer '$ManifestSigner'"
    $nextExeSha = Get-Sha256 -Path $nextExe
    Assert-True ($nextExeSha -ne $releaseExeSha) "signed auto-update: synthetic exe did not change"
    Write-Host "ok signed auto-update re-signed the synthetic exe ($signedThumbprint)"

    $source = Join-Path $TempRoot "signed-update-source"
    New-Item -ItemType Directory -Path $source -Force | Out-Null
    $zipName = "ngy-agent-$NextVersion-windows-x64.zip"
    $zip = Join-Path $source $zipName
    Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
    $zipSha = Get-Sha256 -Path $zip
    $zipSize = (Get-Item -LiteralPath $zip).Length
    $artifact = [ordered]@{ url = $zipName; sha256 = $zipSha; size = $zipSize }
    $manifest = Join-Path $source "latest.json"
    Write-JsonFile -Path $manifest -Value ([ordered]@{
            version  = $NextVersion
            notes    = "release smoke signed portable auto-update"
            signer   = $ManifestSigner
            portable = $artifact
        })

    # ---- Positive: the matching pin updates end to end. ----
    $appDir = Join-Path $TempRoot "signed-portable-app"
    New-Item -ItemType Directory -Path $appDir -Force | Out-Null
    Copy-Item -Path (Join-Path $ZipDir "*") -Destination $appDir -Recurse
    $exe = Join-Path $appDir "ngy-rust-agent.exe"
    $readme = Join-Path $appDir "README.md"
    $marker = Join-Path $appDir "portable.txt"
    $markerSha = Get-Sha256 -Path $marker
    $appData = Join-Path $TempRoot "signed-portable-appdata"
    $localAppData = Join-Path $TempRoot "signed-portable-localappdata"
    New-Item -ItemType Directory -Path $appData -Force | Out-Null
    New-Item -ItemType Directory -Path $localAppData -Force | Out-Null

    $app = Start-PortableSmokeApp -Exe $exe -Manifest $manifest -Pin $ManifestSigner -AppData $appData -LocalAppData $localAppData
    $updatesDir = Join-Path $appDir "updates"
    $stagedZip = Join-Path $updatesDir $zipName
    Wait-Until -Message "signed auto-update: the app never started downloading into $updatesDir" -Condition {
        Test-Path -LiteralPath $updatesDir
    }
    # Roll the manifest back to the current version (keeping the signer: the
    # relaunched app inherits the pin and must report up to date, not fail).
    Write-JsonFile -Path $manifest -Value ([ordered]@{
            version  = $CargoVersion
            notes    = ""
            signer   = $ManifestSigner
            portable = $artifact
        })
    Wait-Until -Message "signed auto-update: the app never downloaded the next zip to $stagedZip" -Condition {
        Test-Path -LiteralPath $stagedZip
    }
    Assert-True ((Get-Sha256 -Path $stagedZip) -eq $zipSha) "signed auto-update: staged zip sha256 differs from the manifest"
    Assert-True (-not (Test-Path -LiteralPath "$stagedZip.part")) "signed auto-update: .part file survived the verified download"
    Write-Host "ok signed auto-update download + sha256 verify"

    Wait-Until -Message "signed auto-update: the running app did not exit after the swap" -Condition {
        $app.HasExited
    }
    Wait-Until -Message "signed auto-update: the exe was not swapped for the signed next-version binary" -Condition {
        (Get-Sha256 -Path $exe) -eq $nextExeSha
    }
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $appDir "ngy-rust-agent.exe.$NextVersion.new"))) "signed auto-update: staged .new exe survived the swap"
    Write-Host "ok signed auto-update verified the Authenticode signer and swapped the exe"

    $relaunched = Wait-PortableRelaunch -OldProcess $app -Exe $exe -Label "signed auto-update"
    Wait-Until -Message "signed auto-update: the relaunched window never appeared" -Condition {
        $current = Get-Process -Id $relaunched.Id -ErrorAction SilentlyContinue
        $null -ne $current -and $current.MainWindowTitle -eq "ngy agent"
    }
    Wait-Until -Message "signed auto-update: the parked .old exe was not cleaned up on startup" -Condition {
        -not (Test-Path -LiteralPath (Join-Path $appDir "ngy-rust-agent.exe.old"))
    }
    Start-Sleep -Seconds 2
    Assert-True (-not $relaunched.HasExited) "signed auto-update: the relaunched app exited (update loop?)"
    Assert-True (@(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue).Count -eq 1) "signed auto-update: expected exactly one running app after the restart"
    Assert-True ((Get-Sha256 -Path $readme) -eq $nextReadmeSha) "signed auto-update: README.md was not refreshed"
    Assert-True ((Get-Sha256 -Path $marker) -eq $markerSha) "signed auto-update: portable.txt changed"
    Assert-True (Test-Path -LiteralPath (Join-Path $appDir "monitor_tasks.db")) "signed auto-update: database did not stay beside the exe"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $localAppData "ngy-rust-agent"))) "signed auto-update: LOCALAPPDATA data dir was created"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $appData "ngy-rust-agent"))) "signed auto-update: APPDATA data dir was created"
    Write-Host "ok signed auto-update relaunched with the pinned signer (pid $($app.Id) -> $($relaunched.Id))"
    Stop-SmokeApp -App $relaunched -Label "signed auto-update"

    # ---- Negative: a different NGY_UPDATE_SIGNER pin is refused at check time. ----
    $wrongPin = if ($ManifestSigner -ne ("0" * 40)) { "0" * 40 } else { "1" * 40 }
    $pinSource = Join-Path $TempRoot "signed-reject-pin-source"
    New-Item -ItemType Directory -Path $pinSource -Force | Out-Null
    Copy-Item -LiteralPath $zip -Destination (Join-Path $pinSource $zipName)
    $pinManifest = Join-Path $pinSource "latest.json"
    Write-JsonFile -Path $pinManifest -Value ([ordered]@{
            version  = $NextVersion
            notes    = "release smoke mismatched pin"
            signer   = $ManifestSigner
            portable = $artifact
        })
    $pinDir = Join-Path $TempRoot "signed-reject-pin"
    New-Item -ItemType Directory -Path $pinDir -Force | Out-Null
    Copy-Item -Path (Join-Path $ZipDir "*") -Destination $pinDir -Recurse
    $pinExe = Join-Path $pinDir "ngy-rust-agent.exe"
    $pinAppData = Join-Path $TempRoot "signed-reject-pin-appdata"
    $pinLocalAppData = Join-Path $TempRoot "signed-reject-pin-localappdata"
    New-Item -ItemType Directory -Path $pinAppData -Force | Out-Null
    New-Item -ItemType Directory -Path $pinLocalAppData -Force | Out-Null
    $pinApp = Start-PortableSmokeApp -Exe $pinExe -Manifest $pinManifest -Pin $wrongPin -AppData $pinAppData -LocalAppData $pinLocalAppData
    Assert-PortableUpdateRejected -App $pinApp -Exe $pinExe -ExpectedSha $releaseExeSha -UpdatesDir (Join-Path $pinDir "updates") -Label "signed auto-update (mismatched pin)"
    Write-Host "ok signed auto-update rejected a mismatched pin ($wrongPin)"

    # ---- Negative: a manifest that dropped "signer" is refused by the pin. ----
    $missingSource = Join-Path $TempRoot "signed-reject-missing-source"
    New-Item -ItemType Directory -Path $missingSource -Force | Out-Null
    Copy-Item -LiteralPath $zip -Destination (Join-Path $missingSource $zipName)
    $missingManifest = Join-Path $missingSource "latest.json"
    Write-JsonFile -Path $missingManifest -Value ([ordered]@{
            version  = $NextVersion
            notes    = "release smoke manifest without signer"
            portable = $artifact
        })
    $missingDir = Join-Path $TempRoot "signed-reject-missing"
    New-Item -ItemType Directory -Path $missingDir -Force | Out-Null
    Copy-Item -Path (Join-Path $ZipDir "*") -Destination $missingDir -Recurse
    $missingExe = Join-Path $missingDir "ngy-rust-agent.exe"
    $missingAppData = Join-Path $TempRoot "signed-reject-missing-appdata"
    $missingLocalAppData = Join-Path $TempRoot "signed-reject-missing-localappdata"
    New-Item -ItemType Directory -Path $missingAppData -Force | Out-Null
    New-Item -ItemType Directory -Path $missingLocalAppData -Force | Out-Null
    $missingApp = Start-PortableSmokeApp -Exe $missingExe -Manifest $missingManifest -Pin $ManifestSigner -AppData $missingAppData -LocalAppData $missingLocalAppData
    Assert-PortableUpdateRejected -App $missingApp -Exe $missingExe -ExpectedSha $releaseExeSha -UpdatesDir (Join-Path $missingDir "updates") -Label "signed auto-update (manifest without signer)"
    Write-Host "ok signed auto-update rejected a manifest without signer"

    # ---- Negative: a matching pin still refuses an unsigned artifact after the
    # download; WinVerifyTrust runs on the extracted exe and fails the digest. ----
    $unsignedSource = Join-Path $TempRoot "signed-reject-unsigned-source"
    New-Item -ItemType Directory -Path $unsignedSource -Force | Out-Null
    Copy-Item -LiteralPath $UnsignedZipPath -Destination (Join-Path $unsignedSource $zipName)
    $unsignedArtifact = [ordered]@{ url = $zipName; sha256 = $UnsignedZipSha; size = $UnsignedZipSize }
    $unsignedManifest = Join-Path $unsignedSource "latest.json"
    Write-JsonFile -Path $unsignedManifest -Value ([ordered]@{
            version  = $NextVersion
            notes    = "release smoke unsigned artifact"
            signer   = $ManifestSigner
            portable = $unsignedArtifact
        })
    $unsignedDir = Join-Path $TempRoot "signed-reject-unsigned"
    New-Item -ItemType Directory -Path $unsignedDir -Force | Out-Null
    Copy-Item -Path (Join-Path $ZipDir "*") -Destination $unsignedDir -Recurse
    $unsignedExe = Join-Path $unsignedDir "ngy-rust-agent.exe"
    $unsignedAppData = Join-Path $TempRoot "signed-reject-unsigned-appdata"
    $unsignedLocalAppData = Join-Path $TempRoot "signed-reject-unsigned-localappdata"
    New-Item -ItemType Directory -Path $unsignedAppData -Force | Out-Null
    New-Item -ItemType Directory -Path $unsignedLocalAppData -Force | Out-Null
    $unsignedApp = Start-PortableSmokeApp -Exe $unsignedExe -Manifest $unsignedManifest -Pin $ManifestSigner -AppData $unsignedAppData -LocalAppData $unsignedLocalAppData
    Assert-PortableUpdateRejected -App $unsignedApp -Exe $unsignedExe -ExpectedSha $releaseExeSha -UpdatesDir (Join-Path $unsignedDir "updates") -Label "signed auto-update (unsigned artifact)" -DownloadExpected -ExpectedDownloadSha $UnsignedZipSha
    Write-Host "ok signed auto-update rejected an unsigned artifact after download"
}

# Installer auto-update rejection cases on a signed release (ADR-318). The
# synthetic next-version installer is signed by the release certificate; these
# cases prove that the installed app refuses a mismatched NGY_UPDATE_SIGNER pin,
# a manifest without "signer", and an unsigned installer artifact — no helper,
# no exit, no upgrade. The unsigned case is rejected after the download and the
# WinVerifyTrust check; the other two are rejected at check time.
function Invoke-InstalledUpdateRejectionSmoke {
    param(
        [string]$TempRoot,
        [string]$BaseSetup,
        [string]$CargoVersion,
        [string]$NextVersion,
        [string]$ManifestSigner,
        [string]$SignedSetup,
        [string]$UnsignedSetup,
        [string]$ZipExeSha
    )
    $wrongPin = if ($ManifestSigner -ne ("0" * 40)) { "0" * 40 } else { "1" * 40 }
    $setupName = Split-Path -Leaf $SignedSetup
    $cases = @(
        [pscustomobject]@{
            Slug             = "mismatched-pin"
            Label            = "mismatched pin"
            Pin              = $wrongPin
            Artifact         = $SignedSetup
            IncludeSigner    = $true
            DownloadExpected = $false
            OkMessage        = "ok auto-update rejected a mismatched installer pin ($wrongPin)"
        },
        [pscustomobject]@{
            Slug             = "manifest-without-signer"
            Label            = "manifest without signer"
            Pin              = $ManifestSigner
            Artifact         = $SignedSetup
            IncludeSigner    = $false
            DownloadExpected = $false
            OkMessage        = "ok auto-update rejected an installer manifest without signer"
        },
        [pscustomobject]@{
            Slug             = "unsigned-installer"
            Label            = "unsigned installer"
            Pin              = $ManifestSigner
            Artifact         = $UnsignedSetup
            IncludeSigner    = $true
            DownloadExpected = $true
            OkMessage        = "ok auto-update rejected an unsigned installer after download"
        }
    )
    foreach ($case in $cases) {
        $source = Join-Path $TempRoot ("install-reject-source-" + $case.Slug)
        New-Item -ItemType Directory -Path $source -Force | Out-Null
        $rejectSetup = Join-Path $source $setupName
        Copy-Item -LiteralPath $case.Artifact -Destination $rejectSetup
        $artifact = [ordered]@{
            url    = $setupName
            sha256 = Get-Sha256 -Path $rejectSetup
            size   = (Get-Item -LiteralPath $rejectSetup).Length
        }
        $manifest = [ordered]@{
            version   = $NextVersion
            notes     = "release smoke installer rejection: $($case.Label)"
            installer = $artifact
        }
        if ($case.IncludeSigner) { $manifest.signer = $ManifestSigner }
        $manifestPath = Join-Path $source "latest.json"
        Write-JsonFile -Path $manifestPath -Value $manifest

        $dir = Join-Path $TempRoot ("install-reject-" + $case.Slug)
        Invoke-Setup -Path $BaseSetup -Label "auto-update reject base install ($($case.Label))" -Arguments @(
            "/VERYSILENT", "/CURRENTUSER", "/SUPPRESSMSGBOXES", "/NORESTART",
            "/LANG=en", "/DIR=`"$dir`""
        )
        $exe = Join-Path $dir "ngy-rust-agent.exe"
        $appData = Join-Path $TempRoot ("install-reject-" + $case.Slug + "-appdata")
        $localAppData = Join-Path $TempRoot ("install-reject-" + $case.Slug + "-localappdata")
        New-Item -ItemType Directory -Path $appData -Force | Out-Null
        New-Item -ItemType Directory -Path $localAppData -Force | Out-Null
        $app = Start-InstalledSmokeApp -Exe $exe -Manifest $manifestPath -Pin $case.Pin -AppData $appData -LocalAppData $localAppData

        Wait-Until -Message "auto-update ($($case.Label)): the window never appeared" -Condition {
            $current = Get-Process -Id $app.Id -ErrorAction SilentlyContinue
            $null -ne $current -and $current.MainWindowTitle -eq "ngy agent"
        }
        $updatesDir = Join-Path $localAppData "ngy-rust-agent\updates"
        if ($case.DownloadExpected) {
            $staged = Join-Path $updatesDir $setupName
            Wait-Until -Message "auto-update ($($case.Label)): the app never downloaded the installer to $staged" -Condition {
                Test-Path -LiteralPath $staged
            }
            Assert-True ((Get-Sha256 -Path $staged) -eq $artifact.sha256) "auto-update ($($case.Label)): downloaded installer sha256 differs from the manifest"
            Assert-True (-not (Test-Path -LiteralPath "$staged.part")) "auto-update ($($case.Label)): .part file survived the verified download"
        }
        Start-Sleep -Seconds 3
        if (-not $case.DownloadExpected) {
            Assert-True (-not (Test-Path -LiteralPath $updatesDir)) "auto-update ($($case.Label)): the app started downloading despite the rejection"
        }
        Assert-True ((Get-Sha256 -Path $exe) -eq $ZipExeSha) "auto-update ($($case.Label)): the installed exe changed"
        $item = Get-ItemProperty -LiteralPath $uninstallKey
        Assert-True ($item.DisplayVersion -eq $CargoVersion) "auto-update ($($case.Label)): DisplayVersion changed to '$($item.DisplayVersion)'"
        Assert-True (-not $app.HasExited) "auto-update ($($case.Label)): the app exited after a rejected update"
        Assert-True (@(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue).Count -eq 1) "auto-update ($($case.Label)): expected exactly one running app"
        $helpers = @(Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
                $_.CommandLine -and $_.CommandLine.Contains($TempRoot)
            })
        Assert-True ($helpers.Count -eq 0) "auto-update ($($case.Label)): an installer helper was spawned despite the rejection"
        Stop-Process -Id $app.Id -Force
        Wait-Until -Message "auto-update ($($case.Label)): the app did not stop" -Condition {
            $null -eq (Get-Process -Id $app.Id -ErrorAction SilentlyContinue)
        }
        Write-Host $case.OkMessage
        Invoke-Uninstall -Dir $dir -Label "auto-update ($($case.Label))"
        Write-Host "ok uninstall auto-update ($($case.Label))"
    }
}

# Signed update manifest (ADR-335). With NGY_UPDATE_SIGN_KEY set, package.ps1
# signs latest.json with Ed25519 and the app pins the matching public key with
# NGY_UPDATE_PUBLIC_KEY. This builds a synthetic next-version zip, signs its
# manifest and proves that:
#   * a valid signature is accepted and updates the portable app end to end;
#   * a manifest tampered with after signing, a manifest without "signature",
#     and a manifest signed by another key are all refused at check time (no
#     download, exe untouched, app stays up).
function Invoke-ManifestSignatureSmoke {
    param(
        [string]$TempRoot,
        [string]$ZipDir,
        [string]$NextVersion,
        [string]$CargoVersion,
        [string]$ZipPath,
        [string]$ZipSha,
        [long]$ZipSize,
        [string]$SignKey,
        [string]$PublicKey
    )
    $signer = Get-UpdateSignerPath
    $zipName = "ngy-agent-$NextVersion-windows-x64.zip"
    $artifact = [ordered]@{ url = $zipName; sha256 = $ZipSha; size = $ZipSize }

    # ---- Positive: a signed manifest updates the portable app end to end. ----
    $source = Join-Path $TempRoot "manifest-sign-source"
    New-Item -ItemType Directory -Path $source -Force | Out-Null
    Copy-Item -LiteralPath $ZipPath -Destination (Join-Path $source $zipName)
    $manifest = Join-Path $source "latest.json"
    Write-JsonFile -Path $manifest -Value ([ordered]@{
            version  = $NextVersion
            notes    = "release smoke signed manifest"
            portable = $artifact
        })
    & $signer sign $manifest $SignKey | Out-Null
    Assert-True ($LASTEXITCODE -eq 0) "manifest-sign: update-sign failed"
    & $signer verify $manifest $PublicKey | Out-Null
    Assert-True ($LASTEXITCODE -eq 0) "manifest-sign: signed manifest does not verify with $PublicKey"
    Write-Host "ok manifest signature signed and verified ($($PublicKey.Substring(0, 16))...)"

    $appDir = Join-Path $TempRoot "manifest-sign-app"
    New-Item -ItemType Directory -Path $appDir -Force | Out-Null
    Copy-Item -Path (Join-Path $ZipDir "*") -Destination $appDir -Recurse
    $exe = Join-Path $appDir "ngy-rust-agent.exe"
    $releaseExeSha = Get-Sha256 -Path $exe
    $appData = Join-Path $TempRoot "manifest-sign-appdata"
    $localAppData = Join-Path $TempRoot "manifest-sign-localappdata"
    New-Item -ItemType Directory -Path $appData -Force | Out-Null
    New-Item -ItemType Directory -Path $localAppData -Force | Out-Null

    $app = Start-PortableSmokeApp -Exe $exe -Manifest $manifest -Pin "" -PublicKey $PublicKey -AppData $appData -LocalAppData $localAppData
    $updatesDir = Join-Path $appDir "updates"
    $stagedZip = Join-Path $updatesDir $zipName
    Wait-Until -Message "manifest-sign: the app never started downloading into $updatesDir" -Condition {
        Test-Path -LiteralPath $updatesDir
    }
    # Roll the manifest back to the current version (signed again) so the
    # relaunched app reports up to date instead of looping.
    Write-JsonFile -Path $manifest -Value ([ordered]@{
            version  = $CargoVersion
            notes    = ""
            portable = $artifact
        })
    & $signer sign $manifest $SignKey | Out-Null
    Assert-True ($LASTEXITCODE -eq 0) "manifest-sign: update-sign failed on rollback"
    Wait-Until -Message "manifest-sign: the app never downloaded the next zip to $stagedZip" -Condition {
        Test-Path -LiteralPath $stagedZip
    }
    Assert-True ((Get-Sha256 -Path $stagedZip) -eq $ZipSha) "manifest-sign: staged zip sha256 differs from the manifest"
    Assert-True (-not (Test-Path -LiteralPath "$stagedZip.part")) "manifest-sign: .part file survived the verified download"
    Write-Host "ok manifest signature download + sha256 verify"

    Wait-Until -Message "manifest-sign: the running app did not exit after the swap" -Condition {
        $app.HasExited
    }
    Wait-Until -Message "manifest-sign: the exe was not swapped for the next-version binary" -Condition {
        (Get-Sha256 -Path $exe) -ne $releaseExeSha
    }
    $relaunched = Wait-PortableRelaunch -OldProcess $app -Exe $exe -Label "manifest-sign"
    Wait-Until -Message "manifest-sign: the relaunched window never appeared" -Condition {
        $current = Get-Process -Id $relaunched.Id -ErrorAction SilentlyContinue
        $null -ne $current -and $current.MainWindowTitle -eq "ngy agent"
    }
    Start-Sleep -Seconds 2
    Assert-True (-not $relaunched.HasExited) "manifest-sign: the relaunched app exited (update loop?)"
    Assert-True (@(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue).Count -eq 1) "manifest-sign: expected exactly one running app after the restart"
    Write-Host "ok manifest signature accepted and updated the portable app"
    Stop-SmokeApp -App $relaunched -Label "manifest-sign"

    # ---- Negative: tampered, unsigned and wrongly-signed manifests are all
    # refused at check time: no updates folder, exe untouched, app stays up. ----
    $otherKey = Join-Path $TempRoot "manifest-sign-other.key"
    & $signer keygen $otherKey | Out-Null
    Assert-True ($LASTEXITCODE -eq 0) "manifest-sign: could not generate the second key"
    $cases = @(
        [pscustomobject]@{
            Slug    = "tampered"
            Label   = "tampered manifest"
            Mode    = "tamper"
            Message = "ok manifest signature rejected a tampered manifest"
        },
        [pscustomobject]@{
            Slug    = "unsigned"
            Label   = "manifest without signature"
            Mode    = "unsigned"
            Message = "ok manifest signature rejected a manifest without signature"
        },
        [pscustomobject]@{
            Slug    = "other-key"
            Label   = "manifest signed by another key"
            Mode    = "other"
            Message = "ok manifest signature rejected a manifest signed by another key"
        }
    )
    foreach ($case in $cases) {
        $caseSource = Join-Path $TempRoot ("manifest-sign-source-" + $case.Slug)
        New-Item -ItemType Directory -Path $caseSource -Force | Out-Null
        Copy-Item -LiteralPath $ZipPath -Destination (Join-Path $caseSource $zipName)
        $caseManifest = Join-Path $caseSource "latest.json"
        $caseNotes = "release smoke manifest signature: $($case.Label)"
        Write-JsonFile -Path $caseManifest -Value ([ordered]@{
                version  = $NextVersion
                notes    = $caseNotes
                portable = $artifact
            })
        if ($case.Mode -eq "tamper") {
            & $signer sign $caseManifest $SignKey | Out-Null
            Assert-True ($LASTEXITCODE -eq 0) "manifest-sign ($($case.Label)): sign failed"
            $text = Get-Content -LiteralPath $caseManifest -Raw -Encoding UTF8
            $tampered = $text.Replace($caseNotes, "tampered after signing")
            Assert-True ($tampered -ne $text) "manifest-sign ($($case.Label)): could not tamper the manifest"
            [System.IO.File]::WriteAllText($caseManifest, $tampered, (New-Object System.Text.UTF8Encoding($false)))
        } elseif ($case.Mode -eq "other") {
            & $signer sign $caseManifest $otherKey | Out-Null
            Assert-True ($LASTEXITCODE -eq 0) "manifest-sign ($($case.Label)): sign failed"
        }
        $caseDir = Join-Path $TempRoot ("manifest-sign-" + $case.Slug)
        New-Item -ItemType Directory -Path $caseDir -Force | Out-Null
        Copy-Item -Path (Join-Path $ZipDir "*") -Destination $caseDir -Recurse
        $caseExe = Join-Path $caseDir "ngy-rust-agent.exe"
        $caseAppData = Join-Path $TempRoot ("manifest-sign-" + $case.Slug + "-appdata")
        $caseLocalAppData = Join-Path $TempRoot ("manifest-sign-" + $case.Slug + "-localappdata")
        New-Item -ItemType Directory -Path $caseAppData -Force | Out-Null
        New-Item -ItemType Directory -Path $caseLocalAppData -Force | Out-Null
        $caseApp = Start-PortableSmokeApp -Exe $caseExe -Manifest $caseManifest -Pin "" -PublicKey $PublicKey -AppData $caseAppData -LocalAppData $caseLocalAppData
        Assert-PortableUpdateRejected -App $caseApp -Exe $caseExe -ExpectedSha $releaseExeSha -UpdatesDir (Join-Path $caseDir "updates") -Label "manifest-sign ($($case.Label))"
        Write-Host $case.Message
    }
}
