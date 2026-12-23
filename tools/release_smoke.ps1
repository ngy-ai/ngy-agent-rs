# Release smoke test for the dist/ artifacts (ADR-302..305 / ADR-307 / ADR-311 /
# ADR-312 / ADR-314 / ADR-317 / ADR-318 / ADR-335). Helpers live in
# release_smoke_lib.ps1; signing in signing.ps1.
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/release_smoke.ps1
#   powershell -ExecutionPolicy Bypass -File tools/release_smoke.ps1 -NoInstaller
#   powershell -ExecutionPolicy Bypass -File tools/release_smoke.ps1 -Dist <folder>
#
# Checks, in order:
#   1. latest.json names the Cargo.toml version; every listed artifact is a
#      plain file name with matching size and SHA-256; an optional "signer"
#      pin must be 40 hex digits (ADR-312); an optional "signature" is 128 hex
#      digits and must verify against NGY_UPDATE_PUBLIC_KEY when that is set
#      (ADR-335; derived from NGY_UPDATE_SIGN_KEY when only the key is set).
#   2. The portable zip holds exactly ngy-rust-agent.exe, README.md and
#      portable.txt, with the manifest's FileVersion; when signed, the manifest
#      signer, zip exe and installer must share the same signer.
#   3. tools/installer.iss declares the six languages with English first and
#      ShowLanguageDialog=auto.
#   4. A synthetic next-version portable zip (trailing marker bytes change the
#      exe hash; README gets a marker line) is served from a local manifest. A
#      temp portable copy with NGY_UPDATE_AUTO=1 must download + verify it,
#      swap the exe, refresh README.md, relaunch, clean .old, keep portable.txt
#      and the database, and stay up.
#   5. When the release is signed (manifest "signer") and the signing
#      certificate is available (NGY_SIGN_CERT or the certificate store), a
#      synthetic next-version exe is re-signed with the same certificate. A
#      portable copy with the matching NGY_UPDATE_SIGNER must verify the
#      Authenticode signer and update end to end; a mismatched pin, a manifest
#      without "signer", and an unsigned artifact must be rejected without
#      replacing the exe (ADR-314).
#   5b. When NGY_UPDATE_SIGN_KEY is set, a synthetic next-version zip is served
#      from a signed manifest: the app with NGY_UPDATE_PUBLIC_KEY must update
#      end to end, while a manifest tampered after signing, one without
#      "signature", and one signed by another key are refused at check time
#      (ADR-335).
#   6. Unless -NoInstaller: each of en / zh_CN / zh_TW / fr / de / ru is
#      silent-installed into its own temp folder; the uninstall key records the
#      language, hashes match the zip, no portable.txt is installed, the start
#      menu shortcut points at the exe, and en is reinstalled without /DIR or
#      /LANG to exercise the upgrade path (same folder/language, one entry);
#      every copy is uninstalled and verified gone.
#   7. Unless -NoInstaller: a synthetic next-version installer is compiled from
#      installer.iss (AppVersion bumped, stage dir = extracted zip) with ISCC
#      (skipped when missing), installed with /LANG=fr and upgraded with the
#      auto-update helper's arguments (/VERYSILENT /SUPPRESSMSGBOXES /NORESTART),
#      checking DisplayVersion, the reused folder/language and one entry.
#   8. Unless -NoInstaller (and ISCC exists): the installed app runs against a
#      local manifest for the synthetic next version with NGY_UPDATE_AUTO=1; it
#      must download + verify the installer, spawn the real helper, quit, let
#      Inno upgrade in place, and relaunch a process that stays up (the manifest
#      is rolled back after verification so the synthetic build does not loop).
#      On a signed release the synthetic installer is re-signed with the same
#      certificate and the installed app pins it with NGY_UPDATE_SIGNER; a
#      mismatched pin and a manifest without "signer" are rejected at check
#      time, and an unsigned installer is rejected after the download — none
#      may exit, upgrade or spawn the helper (ADR-317 / ADR-318).
#
# Safety: refuses to run while ngy-rust-agent is running. The installer part
# additionally refuses while an ngy agent uninstall key exists (the AppId is
# fixed, so a smoke install would overwrite a real one) or while the start menu
# shortcut ngy agent.lnk exists. The installer creates that shortcut on every
# smoke install and its uninstaller removes it; the script asserts the target
# and the removal. /NOICONS does not suppress it ([Icons] uses {autoprograms},
# and the wizard's group page is disabled). All installs and the portable copy
# go to a unique temp folder removed in finally; the real database and
# %LOCALAPPDATA% / %APPDATA% data folders are never touched.
param(
    [string]$Dist = "",
    [switch]$NoInstaller
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "signing.ps1")
. (Join-Path $PSScriptRoot "release_smoke_lib.ps1")
$root = Split-Path -Parent $PSScriptRoot
if (-not $Dist) {
    $Dist = Join-Path $root "dist"
}
if (-not (Test-Path -LiteralPath $Dist)) {
    throw "dist folder not found: $Dist"
}
$Dist = (Resolve-Path -LiteralPath $Dist).Path

$appId = "{276E09DD-B428-4393-8800-57880E1D6372}_is1"
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$appId"
$machineUninstallKey = "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$appId"
$defaultInstallDir = Join-Path $env:LOCALAPPDATA "Programs\ngy agent"
$startMenuShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\ngy agent.lnk"
$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("ngy-release-smoke-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$languages = @("en", "zh_CN", "zh_TW", "fr", "de", "ru")
$languageFiles = @{
    "en"    = "compiler:Default.isl"
    "zh_CN" = "compiler:Languages\ChineseSimplified.isl"
    "zh_TW" = "compiler:Languages\ChineseTraditional.isl"
    "fr"    = "compiler:Languages\French.isl"
    "de"    = "compiler:Languages\German.isl"
    "ru"    = "compiler:Languages\Russian.isl"
}

$smokeOwnsShortcut = $false

try {
    # ---- Manifest, portable zip and installer language declarations. ----
    $manifestPath = Join-Path $Dist "latest.json"
    Assert-True (Test-Path -LiteralPath $manifestPath) "latest.json not found in $Dist"
    $manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $cargoVersion = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
    Assert-True ($manifest.version -eq $cargoVersion) "latest.json version '$($manifest.version)' != Cargo.toml '$cargoVersion'"
    Assert-True ($null -ne $manifest.PSObject.Properties["notes"]) "latest.json is missing 'notes'"
    $signerProperty = $manifest.PSObject.Properties["signer"]
    $manifestSigner = if ($null -ne $signerProperty -and $null -ne $signerProperty.Value) { ([string]$signerProperty.Value).Trim().ToUpperInvariant() } else { "" }
    if ($manifestSigner) { Assert-True ($manifestSigner -match '^[0-9A-F]{40}$') "latest.json signer is not a 40-character certificate thumbprint" }
    $signatureProperty = $manifest.PSObject.Properties["signature"]
    $manifestSignature = if ($null -ne $signatureProperty -and $null -ne $signatureProperty.Value) { ([string]$signatureProperty.Value).Trim().ToLowerInvariant() } else { "" }
    if ($manifestSignature) { Assert-True ($manifestSignature -match '^[0-9a-f]{128}$') "latest.json signature is not 128 hex characters" }

    # Manifest Ed25519 signature (ADR-335): verify latest.json when a public key
    # is pinned, or when only the signing key is configured (derive its public
    # key so the smoke always exercises verification).
    $updateSignKey = if ($env:NGY_UPDATE_SIGN_KEY) { $env:NGY_UPDATE_SIGN_KEY.Trim() } else { "" }
    $updatePublicKey = if ($env:NGY_UPDATE_PUBLIC_KEY) { ($env:NGY_UPDATE_PUBLIC_KEY.Trim() -replace '[\s:-]', '').ToLowerInvariant() } else { "" }
    if ($updatePublicKey) { Assert-True ($updatePublicKey -match '^[0-9a-f]{64}$') "NGY_UPDATE_PUBLIC_KEY is not a 64-character Ed25519 public key" }
    $updateSigner = ""
    if ($updateSignKey) {
        Assert-True (Test-Path -LiteralPath $updateSignKey -PathType Leaf) "NGY_UPDATE_SIGN_KEY does not exist: $updateSignKey"
        $updateSigner = Get-UpdateSignerPath
        $keyOutput = & $updateSigner public-key $updateSignKey
        $keyExit = $LASTEXITCODE
        $derivedPublicKey = ([string]($keyOutput | Select-Object -Last 1)).Trim().ToLowerInvariant()
        Assert-True ($keyExit -eq 0 -and $derivedPublicKey -match '^[0-9a-f]{64}$') "could not derive the public key from NGY_UPDATE_SIGN_KEY"
        if (-not $updatePublicKey) {
            $updatePublicKey = $derivedPublicKey
        } else {
            Assert-True ($derivedPublicKey -eq $updatePublicKey) "NGY_UPDATE_PUBLIC_KEY $updatePublicKey does not match NGY_UPDATE_SIGN_KEY ($derivedPublicKey)"
        }
    }
    if ($updatePublicKey) {
        Assert-True ($manifestSignature -ne "") "latest.json has no Ed25519 signature, but NGY_UPDATE_PUBLIC_KEY is set"
        if (-not $updateSigner) { $updateSigner = Get-UpdateSignerPath }
        & $updateSigner verify $manifestPath $updatePublicKey | Out-Null
        Assert-True ($LASTEXITCODE -eq 0) "latest.json signature does not verify with the pinned Ed25519 public key"
        Write-Host "ok manifest signature (Ed25519 $($updatePublicKey.Substring(0, 16))...)"
    }
    $portable = Read-Artifact -Manifest $manifest -Name "portable" -Folder $Dist -Required $true
    Assert-True ((Split-Path -Leaf $portable.Path) -eq "ngy-agent-$cargoVersion-windows-x64.zip") "portable.url must be ngy-agent-$cargoVersion-windows-x64.zip"
    $installer = Read-Artifact -Manifest $manifest -Name "installer" -Folder $Dist -Required $false
    if ($null -ne $installer) {
        Assert-True ((Split-Path -Leaf $installer.Path) -eq "ngy-agent-$cargoVersion-windows-x64-setup.exe") "installer.url must be ngy-agent-$cargoVersion-windows-x64-setup.exe"
    }
    if (-not $NoInstaller) {
        Assert-True ($null -ne $installer) "latest.json has no installer entry (pass -NoInstaller for a zip-only release)"
    }
    Write-Host "ok manifest latest.json (version $cargoVersion)"
    $parts = @($cargoVersion.Split('.'))
    Assert-True ($parts.Count -eq 3) "Cargo version must be MAJOR.MINOR.PATCH (got '$cargoVersion')"
    $nextVersion = "{0}.{1}.{2}" -f $parts[0], $parts[1], ([int]$parts[2] + 1)

    New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null
    $zipDir = Join-Path $tempRoot "portable"
    Expand-Archive -LiteralPath $portable.Path -DestinationPath $zipDir -Force
    $zipFiles = @(Get-ChildItem -LiteralPath $zipDir -Recurse -File |
        ForEach-Object { $_.FullName.Substring($zipDir.Length).TrimStart('\') } | Sort-Object)
    $expectedZipFiles = @("README.md", "ngy-rust-agent.exe", "portable.txt") | Sort-Object
    Assert-True (($zipFiles -join "|") -eq ($expectedZipFiles -join "|")) "portable zip files differ: $($zipFiles -join ', ')"
    $zipExe = Join-Path $zipDir "ngy-rust-agent.exe"
    $zipReadme = Join-Path $zipDir "README.md"
    $zipExeSha = Get-Sha256 -Path $zipExe
    $zipReadmeSha = Get-Sha256 -Path $zipReadme
    $fileVersion = (Get-Item -LiteralPath $zipExe).VersionInfo.FileVersion.Trim()
    Assert-True ($fileVersion -eq "$cargoVersion.0") "portable exe FileVersion '$fileVersion' != '$cargoVersion.0'"
    Write-Host "ok portable zip (3 files, exe $fileVersion)"
    Assert-Signature -Exe $zipExe -Setup $(if ($installer) { $installer.Path } else { "" }) -Signer $manifestSigner

    Assert-InstallerLanguages

    # ---- Portable auto-update end-to-end: build a synthetic next-version zip
    # from the extracted dist zip (the exe gets trailing marker bytes so its
    # hash changes while it stays a runnable PE; the README gets a marker line
    # so we can prove it is refreshed), publish it in a local manifest, and
    # let a temp portable copy update itself through the walkthrough hook. ----
    $running = @(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue)
    Assert-True ($running.Count -eq 0) "close ngy-rust-agent before running the release smoke (found $($running.Count) process(es))"

    $portableAppDir = Join-Path $tempRoot "portable-auto-update"
    New-Item -ItemType Directory -Path $portableAppDir -Force | Out-Null
    Copy-Item -Path (Join-Path $zipDir "*") -Destination $portableAppDir -Recurse
    $portableExe = Join-Path $portableAppDir "ngy-rust-agent.exe"
    $portableReadme = Join-Path $portableAppDir "README.md"
    $portableMarker = Join-Path $portableAppDir "portable.txt"
    $portableMarkerSha = Get-Sha256 -Path $portableMarker
    Assert-True ((Get-Sha256 -Path $portableExe) -eq $zipExeSha) "portable auto-update: copied exe differs from the zip"
    Assert-True ((Get-Sha256 -Path $portableReadme) -eq $zipReadmeSha) "portable auto-update: copied README differs from the zip"

    $nextStage = Join-Path $tempRoot "portable-next-stage"
    New-Item -ItemType Directory -Path $nextStage -Force | Out-Null
    Copy-Item -Path (Join-Path $zipDir "*") -Destination $nextStage -Recurse
    $nextExe = Join-Path $nextStage "ngy-rust-agent.exe"
    [System.IO.File]::AppendAllText($nextExe, "`nngy-synthetic-portable-$nextVersion`n", (New-Object System.Text.UTF8Encoding($false)))
    $nextExeSha = Get-Sha256 -Path $nextExe
    Assert-True ($nextExeSha -ne $zipExeSha) "portable auto-update: synthetic exe did not change"
    $nextReadme = Join-Path $nextStage "README.md"
    [System.IO.File]::AppendAllText($nextReadme, "`nSynthetic next-version README: the portable update must refresh README.md.`n", (New-Object System.Text.UTF8Encoding($false)))
    $nextReadmeSha = Get-Sha256 -Path $nextReadme
    Assert-True ($nextReadmeSha -ne $zipReadmeSha) "portable auto-update: synthetic README did not change"

    $portableUpdateSource = Join-Path $tempRoot "portable-update-source"
    New-Item -ItemType Directory -Path $portableUpdateSource -Force | Out-Null
    $nextZipName = "ngy-agent-$nextVersion-windows-x64.zip"
    $nextZip = Join-Path $portableUpdateSource $nextZipName
    Compress-Archive -Path (Join-Path $nextStage "*") -DestinationPath $nextZip
    $nextZipSha = Get-Sha256 -Path $nextZip
    $nextZipSize = (Get-Item -LiteralPath $nextZip).Length
    $portableArtifact = [ordered]@{ url = $nextZipName; sha256 = $nextZipSha; size = $nextZipSize }
    $portableManifest = Join-Path $portableUpdateSource "latest.json"
    Write-JsonFile -Path $portableManifest -Value ([ordered]@{ version = $nextVersion; notes = "release smoke portable auto-update"; portable = $portableArtifact })

    $portableAppData = Join-Path $tempRoot "portable-update-appdata"
    $portableLocalAppData = Join-Path $tempRoot "portable-update-localappdata"
    New-Item -ItemType Directory -Path $portableAppData -Force | Out-Null
    New-Item -ItemType Directory -Path $portableLocalAppData -Force | Out-Null

    $portableEnvNames = @("NGY_DB", "NGY_UI", "NGY_LANG", "NGY_UPDATE_URL", "NGY_UPDATE_SIGNER", "NGY_UPDATE_PUBLIC_KEY", "NGY_UPDATE_AUTO", "LOCALAPPDATA", "APPDATA")
    $portableSavedEnv = @{}
    foreach ($name in $portableEnvNames) {
        $portableSavedEnv[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
    }
    $portableApp = $null
    try {
        # Portable mode takes its data paths from portable.txt beside the exe,
        # so NGY_DB / NGY_UI must stay unset for this launch.
        Remove-Item -Path "Env:NGY_DB" -ErrorAction SilentlyContinue
        Remove-Item -Path "Env:NGY_UI" -ErrorAction SilentlyContinue
        Remove-Item -Path "Env:NGY_UPDATE_SIGNER" -ErrorAction SilentlyContinue
        Remove-Item -Path "Env:NGY_UPDATE_PUBLIC_KEY" -ErrorAction SilentlyContinue
        $env:NGY_LANG = "en"
        $env:NGY_UPDATE_URL = $portableManifest
        $env:NGY_UPDATE_AUTO = "1"
        $env:LOCALAPPDATA = $portableLocalAppData
        $env:APPDATA = $portableAppData
        $portableApp = Start-Process -FilePath $portableExe -PassThru
    } finally {
        foreach ($name in $portableEnvNames) {
            if ($null -eq $portableSavedEnv[$name]) {
                Remove-Item -Path "Env:$name" -ErrorAction SilentlyContinue
            } else {
                Set-Item -Path "Env:$name" -Value $portableSavedEnv[$name]
            }
        }
    }

    $portableUpdatesDir = Join-Path $portableAppDir "updates"
    $portableStagedZip = Join-Path $portableUpdatesDir $nextZipName
    # `download_and_verify` creates the updates folder only after the running
    # app has parsed the next-version manifest into memory. Roll the manifest
    # back to the current version as soon as the folder appears: the running
    # app finishes its in-memory update, while the relaunched instance reads
    # the rolled-back manifest and reports up to date (the synthetic exe still
    # carries the current version, so a leftover next version would loop).
    Wait-Until -Message "portable auto-update: the app never started downloading into $portableUpdatesDir" -Condition {
        Test-Path -LiteralPath $portableUpdatesDir
    }
    Write-JsonFile -Path $portableManifest -Value ([ordered]@{ version = $cargoVersion; notes = ""; portable = $portableArtifact })
    Wait-Until -Message "portable auto-update: the app never downloaded the next zip to $portableStagedZip" -Condition {
        Test-Path -LiteralPath $portableStagedZip
    }
    Assert-True ((Get-Sha256 -Path $portableStagedZip) -eq $nextZipSha) "portable auto-update: staged zip sha256 differs from the manifest"
    Assert-True (-not (Test-Path -LiteralPath "$portableStagedZip.part")) "portable auto-update: .part file survived the verified download"
    Write-Host "ok portable auto-update download + sha256 verify"

    Wait-Until -Message "portable auto-update: the running app did not exit after the swap" -Condition {
        $portableApp.HasExited
    }
    Wait-Until -Message "portable auto-update: the exe was not swapped for the synthetic next-version binary" -Condition {
        (Get-Sha256 -Path $portableExe) -eq $nextExeSha
    }
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $portableAppDir "ngy-rust-agent.exe.$nextVersion.new"))) "portable auto-update: staged .new exe survived the swap"
    Write-Host "ok portable auto-update swapped the exe"

    $portableRelaunched = $null
    $deadline = (Get-Date).AddSeconds(60)
    while (-not $portableRelaunched) {
        $candidate = @(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue | Where-Object {
                $_.Id -ne $portableApp.Id -and $_.Path -and ([System.IO.Path]::GetFullPath($_.Path).TrimEnd('\') -eq [System.IO.Path]::GetFullPath($portableExe).TrimEnd('\'))
            })
        if ($candidate.Count -gt 0) {
            $portableRelaunched = $candidate[0]
            break
        }
        Assert-True ((Get-Date) -lt $deadline) "portable auto-update: the helper did not relaunch the app from $portableExe"
        Start-Sleep -Milliseconds 200
    }
    Wait-Until -Message "portable auto-update: the relaunched window never appeared" -Condition {
        $current = Get-Process -Id $portableRelaunched.Id -ErrorAction SilentlyContinue
        $null -ne $current -and $current.MainWindowTitle -eq "ngy agent"
    }
    Wait-Until -Message "portable auto-update: the parked .old exe was not cleaned up on startup" -Condition {
        -not (Test-Path -LiteralPath (Join-Path $portableAppDir "ngy-rust-agent.exe.old"))
    }
    Start-Sleep -Seconds 2
    Assert-True (-not $portableRelaunched.HasExited) "portable auto-update: the relaunched app exited (update loop?)"
    Assert-True (@(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue).Count -eq 1) "portable auto-update: expected exactly one running app after the restart"
    Write-Host "ok portable auto-update relaunched the app and cleaned .old (pid $($portableApp.Id) -> $($portableRelaunched.Id))"

    # Portable mode replaces the exe and refreshes README.md; portable.txt and
    # the portable data beside the exe must stay where they were.
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $portableAppDir "README.md.$nextVersion.new"))) "portable auto-update: staged .new README survived the swap"
    Assert-True ((Get-Sha256 -Path $portableReadme) -eq $nextReadmeSha) "portable auto-update: README.md was not refreshed"
    Assert-True ((Get-Sha256 -Path $portableMarker) -eq $portableMarkerSha) "portable auto-update: portable.txt changed"
    Assert-True (Test-Path -LiteralPath (Join-Path $portableAppDir "monitor_tasks.db")) "portable auto-update: database did not stay beside the exe"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $portableLocalAppData "ngy-rust-agent"))) "portable auto-update: LOCALAPPDATA data dir was created"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $portableAppData "ngy-rust-agent"))) "portable auto-update: APPDATA data dir was created"
    Write-Host "ok portable auto-update refreshed README and kept portable data beside the exe"

    Stop-Process -Id $portableRelaunched.Id -Force
    Wait-Until -Message "portable auto-update: the relaunched app did not stop" -Condition {
        $null -eq (Get-Process -Id $portableRelaunched.Id -ErrorAction SilentlyContinue)
    }

    # ---- Signed update manifest (ADR-335): only when a signing key is
    # configured. The synthetic next-version zip is served from an Ed25519
    # signed manifest; the app pins the public key with NGY_UPDATE_PUBLIC_KEY.
    if ($updateSignKey) {
        Invoke-ManifestSignatureSmoke -TempRoot $tempRoot -ZipDir $zipDir -NextVersion $nextVersion -CargoVersion $cargoVersion -ZipPath $nextZip -ZipSha $nextZipSha -ZipSize $nextZipSize -SignKey $updateSignKey -PublicKey $updatePublicKey
    } else {
        Write-Host "skipped manifest-signature smoke (set NGY_UPDATE_SIGN_KEY to run it)"
    }

    # ---- Signed portable auto-update + signer pinning (ADR-314): only when the
    # release itself is signed. Re-sign a synthetic next-version exe with the
    # same certificate so the smoke exercises the in-app WinVerifyTrust check
    # and NGY_UPDATE_SIGNER: the matching pin must update, while a mismatched
    # pin, a manifest without "signer" and an unsigned artifact are rejected. ----
    $signedSignConfig = $null
    if (-not $manifestSigner) {
        Write-Host "skipped signed-update smoke (unsigned release)"
    } else {
        $signerAvailable = ($env:NGY_SIGN_CERT -and $env:NGY_SIGN_CERT.Trim()) -or
            (Test-Path -LiteralPath "Cert:\CurrentUser\My\$manifestSigner") -or
            (Test-Path -LiteralPath "Cert:\LocalMachine\My\$manifestSigner")
        if (-not $signerAvailable) {
            Write-Host "skipped signed-update smoke (certificate $manifestSigner is not available; set NGY_SIGN_CERT)"
        } else {
            # The synthetic exe is a temp file: do not require a network
            # timestamp unless the caller configured one explicitly.
            $savedTimestamp = [Environment]::GetEnvironmentVariable("NGY_SIGN_TIMESTAMP", "Process")
            try {
                if (-not $savedTimestamp -or -not $savedTimestamp.Trim()) {
                    $env:NGY_SIGN_TIMESTAMP = "none"
                }
                $signedSignConfig = Get-SignConfig -DefaultThumbprint $manifestSigner
            } finally {
                if ($null -eq $savedTimestamp) {
                    Remove-Item -Path "Env:NGY_SIGN_TIMESTAMP" -ErrorAction SilentlyContinue
                } else {
                    Set-Item -Path "Env:NGY_SIGN_TIMESTAMP" -Value $savedTimestamp
                }
            }
            Assert-True ($null -ne $signedSignConfig) "signed auto-update: signing certificate $manifestSigner could not be resolved"
            Invoke-SignedPortableUpdateSmoke -TempRoot $tempRoot -ZipDir $zipDir -NextVersion $nextVersion -CargoVersion $cargoVersion -ManifestSigner $manifestSigner -SignConfig $signedSignConfig -UnsignedZipPath $nextZip -UnsignedZipSha $nextZipSha -UnsignedZipSize $nextZipSize
        }
    }

    if ($NoInstaller) {
        Write-Host "skipped installer smoke (-NoInstaller)"
    } else {
        # ---- Safety guards: never touch a real install or a running app. ----
        $running = @(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue)
        Assert-True ($running.Count -eq 0) "close ngy-rust-agent before running the release smoke (found $($running.Count) process(es))"
        Assert-True (-not (Test-Path -LiteralPath $uninstallKey)) "ngy agent is already installed for this user (uninstall key exists); uninstall it first"
        Assert-True (-not (Test-Path -LiteralPath $machineUninstallKey)) "ngy agent is already installed for all users (uninstall key exists); uninstall it first"
        Assert-True (-not (Test-Path -LiteralPath $defaultInstallDir)) "default install folder already exists: $defaultInstallDir"
        Assert-True (-not (Test-Path -LiteralPath $startMenuShortcut)) "a start menu shortcut already exists: $startMenuShortcut (remove it first)"
        $smokeOwnsShortcut = $true
        $userDataDirs = @(
            (Join-Path $env:LOCALAPPDATA "ngy-rust-agent"),
            (Join-Path $env:APPDATA "ngy-rust-agent")
        )
        $userDataBefore = @($userDataDirs | ForEach-Object { Test-Path -LiteralPath $_ })

        $setup = $installer.Path
        foreach ($lang in $languages) {
            $dir = Join-Path $tempRoot "install-$lang"
            Invoke-Setup -Path $setup -Label "install ($lang)" -Arguments @(
                "/VERYSILENT", "/CURRENTUSER", "/SUPPRESSMSGBOXES", "/NORESTART",
                "/LANG=$lang", "/DIR=`"$dir`""
            )
            Assert-True (Test-Path -LiteralPath $uninstallKey) "uninstall key missing after install ($lang)"
            $item = Get-ItemProperty -LiteralPath $uninstallKey
            Assert-True ($item."Inno Setup: Language" -eq $lang) "install ($lang): installer recorded language '$($item."Inno Setup: Language")'"
            Assert-True ($item.DisplayName -eq "ngy agent") "install ($lang): DisplayName '$($item.DisplayName)'"
            Assert-True ($item.DisplayVersion -eq $cargoVersion) "install ($lang): DisplayVersion '$($item.DisplayVersion)'"
            $installedDir = [System.IO.Path]::GetFullPath([string]$item.InstallLocation).TrimEnd('\')
            Assert-True ($installedDir -eq [System.IO.Path]::GetFullPath($dir).TrimEnd('\')) "install ($lang): InstallLocation '$installedDir' != '$dir'"
            foreach ($file in @("ngy-rust-agent.exe", "README.md", "unins000.exe", "unins000.dat")) {
                Assert-True (Test-Path -LiteralPath (Join-Path $dir $file)) "install ($lang): missing $file"
            }
            Assert-True (-not (Test-Path -LiteralPath (Join-Path $dir "portable.txt"))) "install ($lang): portable.txt must not be installed"
            Assert-True ((Get-Sha256 -Path (Join-Path $dir "ngy-rust-agent.exe")) -eq $zipExeSha) "install ($lang): installed exe differs from the portable zip"
            Assert-True ((Get-Sha256 -Path (Join-Path $dir "README.md")) -eq $zipReadmeSha) "install ($lang): installed README differs from the portable zip"
            Assert-Shortcut -LinkPath $startMenuShortcut -ExpectedTarget (Join-Path $dir "ngy-rust-agent.exe")
            Write-Host "ok install $lang"

            if ($lang -eq "en") {
                # Upgrade path: no /DIR and no /LANG — Inno Setup must reuse the
                # previous app dir and language and keep a single uninstall entry.
                Invoke-Setup -Path $setup -Label "upgrade (en)" -Arguments @("/VERYSILENT", "/CURRENTUSER", "/SUPPRESSMSGBOXES", "/NORESTART")
                $item = Get-ItemProperty -LiteralPath $uninstallKey
                $appPath = [string]$item."Inno Setup: App Path"
                Assert-True ($appPath -ne "") "upgrade (en): Inno Setup: App Path is missing"
                Assert-True ([System.IO.Path]::GetFullPath($appPath).TrimEnd('\') -eq [System.IO.Path]::GetFullPath($dir).TrimEnd('\')) "upgrade (en): previous install dir was not reused ($appPath)"
                Assert-True ($item."Inno Setup: Language" -eq "en") "upgrade (en): previous language was not reused ($($item."Inno Setup: Language"))"
                Assert-True (-not (Test-Path -LiteralPath $defaultInstallDir)) "upgrade (en): default install dir was created unexpectedly"
                Assert-True (@(Get-AppUninstallEntries).Count -eq 1) "upgrade (en): expected exactly one uninstall entry"
                Assert-True ((Get-Sha256 -Path (Join-Path $dir "ngy-rust-agent.exe")) -eq $zipExeSha) "upgrade (en): exe changed after reinstall"
                Assert-Shortcut -LinkPath $startMenuShortcut -ExpectedTarget (Join-Path $dir "ngy-rust-agent.exe")
                Write-Host "ok upgrade en (same dir, same language, one uninstall entry)"
            }

            Invoke-Uninstall -Dir $dir -Label $lang
            Write-Host "ok uninstall $lang"
        }

        # ---- Cross-version upgrade: compile a synthetic next-version installer
        # from the same installer.iss (AppVersion bumped, stage dir = the
        # extracted portable zip) and upgrade this version with the exact
        # arguments the auto-update helper uses. ----
        $iscc = Get-IsccPath
        if (-not $iscc) {
            Write-Host "skipped cross-version upgrade smoke (ISCC.exe not found; set NGY_ISCC)"
        } else {
            $nextOut = Join-Path $tempRoot "next-installer"
            New-Item -ItemType Directory -Path $nextOut -Force | Out-Null
            $compileOutput = & $iscc "-dAppVersion=$nextVersion" "-dStageDir=`"$zipDir`"" "-o$nextOut" (Join-Path $root "tools\installer.iss") 2>&1
            Assert-True ($LASTEXITCODE -eq 0) "ISCC failed to compile the $nextVersion installer: $($compileOutput | Select-Object -Last 3)"
            $nextSetup = Join-Path $nextOut "ngy-agent-$nextVersion-windows-x64-setup.exe"
            Assert-True (Test-Path -LiteralPath $nextSetup) "next-version installer missing: $nextSetup"
            $unsignedNextSetup = $null
            $nextSetupSigner = $null
            if ($signedSignConfig) {
                # Keep an unsigned copy for the ADR-318 rejection case before
                # signing the installer used by the positive upgrade path.
                $unsignedNextDir = Join-Path $tempRoot "unsigned-next-installer"
                New-Item -ItemType Directory -Path $unsignedNextDir -Force | Out-Null
                $unsignedNextSetup = Join-Path $unsignedNextDir (Split-Path -Leaf $nextSetup)
                Copy-Item -LiteralPath $nextSetup -Destination $unsignedNextSetup
                $nextSetupSigner = Invoke-SignFile -Config $signedSignConfig -Path $nextSetup -Label "synthetic next-version installer"
                Assert-True ($nextSetupSigner -eq $manifestSigner) "auto-update: synthetic installer signer '$nextSetupSigner' != release signer '$manifestSigner'"
            }

            $upgradeDir = Join-Path $tempRoot "install-cross-version"
            Invoke-Setup -Path $setup -Label "cross-version base install ($cargoVersion)" -Arguments @(
                "/VERYSILENT", "/CURRENTUSER", "/SUPPRESSMSGBOXES", "/NORESTART",
                "/LANG=fr", "/DIR=`"$upgradeDir`""
            )
            $item = Get-ItemProperty -LiteralPath $uninstallKey
            Assert-True ($item.DisplayVersion -eq $cargoVersion) "cross-version base: DisplayVersion '$($item.DisplayVersion)' != '$cargoVersion'"
            Assert-True ($item."Inno Setup: Language" -eq "fr") "cross-version base: language '$($item."Inno Setup: Language")' != 'fr'"
            Invoke-Setup -Path $nextSetup -Label "cross-version upgrade ($nextVersion)" -Arguments @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")
            $item = Get-ItemProperty -LiteralPath $uninstallKey
            Assert-True ($item.DisplayVersion -eq $nextVersion) "cross-version upgrade: DisplayVersion '$($item.DisplayVersion)' != '$nextVersion'"
            $appPath = [string]$item."Inno Setup: App Path"
            Assert-True ($appPath -ne "") "cross-version upgrade: Inno Setup: App Path is missing"
            Assert-True ([System.IO.Path]::GetFullPath($appPath).TrimEnd('\') -eq [System.IO.Path]::GetFullPath($upgradeDir).TrimEnd('\')) "cross-version upgrade: previous install dir was not reused ($appPath)"
            Assert-True ($item."Inno Setup: Language" -eq "fr") "cross-version upgrade: previous language was not reused ($($item."Inno Setup: Language"))"
            Assert-True (@(Get-AppUninstallEntries).Count -eq 1) "cross-version upgrade: expected exactly one uninstall entry"
            Assert-True (-not (Test-Path -LiteralPath $defaultInstallDir)) "cross-version upgrade: default install dir was created unexpectedly"
            Assert-True ((Get-Sha256 -Path (Join-Path $upgradeDir "ngy-rust-agent.exe")) -eq $zipExeSha) "cross-version upgrade: exe changed after upgrade"
            Assert-Shortcut -LinkPath $startMenuShortcut -ExpectedTarget (Join-Path $upgradeDir "ngy-rust-agent.exe")
            Write-Host "ok cross-version upgrade $cargoVersion -> $nextVersion (same dir, same language, DisplayVersion updated)"
            Invoke-Uninstall -Dir $upgradeDir -Label "cross-version upgrade"
            Write-Host "ok uninstall cross-version upgrade"

            # ---- Auto-update end-to-end with the real installer: launch the
            # installed app against a local manifest for the synthetic next
            # version; the walkthrough hook must download + verify, spawn the
            # helper, quit, let the real Inno setup upgrade in place, and
            # relaunch the app. ----
            $updateSource = Join-Path $tempRoot "update-source"
            New-Item -ItemType Directory -Path $updateSource -Force | Out-Null
            $updateSetupName = Split-Path -Leaf $nextSetup
            $updateSetup = Join-Path $updateSource $updateSetupName
            Copy-Item -LiteralPath $nextSetup -Destination $updateSetup
            $updateSha = Get-Sha256 -Path $updateSetup
            $updateSize = (Get-Item -LiteralPath $updateSetup).Length
            $updateManifest = Join-Path $updateSource "latest.json"
            $updateArtifact = [ordered]@{
                url    = $updateSetupName
                sha256 = $updateSha
                size   = $updateSize
            }
            $updateManifestValue = [ordered]@{
                version   = $nextVersion
                notes     = "release smoke auto-update"
                installer = $updateArtifact
            }
            if ($nextSetupSigner) { $updateManifestValue.signer = $manifestSigner }
            Write-JsonFile -Path $updateManifest -Value $updateManifestValue

            $updateDir = Join-Path $tempRoot "install-auto-update"
            Invoke-Setup -Path $setup -Label "auto-update base install ($cargoVersion)" -Arguments @(
                "/VERYSILENT", "/CURRENTUSER", "/SUPPRESSMSGBOXES", "/NORESTART",
                "/LANG=fr", "/DIR=`"$updateDir`""
            )
            $updateExe = Join-Path $updateDir "ngy-rust-agent.exe"
            $updateAppData = Join-Path $tempRoot "update-appdata"
            $updateLocalAppData = Join-Path $tempRoot "update-localappdata"
            New-Item -ItemType Directory -Path $updateAppData -Force | Out-Null
            New-Item -ItemType Directory -Path $updateLocalAppData -Force | Out-Null

            $updatePin = if ($nextSetupSigner) { $manifestSigner } else { "" }
            $updateApp = Start-InstalledSmokeApp -Exe $updateExe -Manifest $updateManifest -Pin $updatePin -AppData $updateAppData -LocalAppData $updateLocalAppData

            $stagedSetup = Join-Path $updateLocalAppData "ngy-rust-agent\updates\$updateSetupName"
            Wait-Until -Message "auto-update: the app never downloaded the next installer to $stagedSetup" -Condition {
                Test-Path -LiteralPath $stagedSetup
            }
            Assert-True ((Get-Sha256 -Path $stagedSetup) -eq $updateSha) "auto-update: staged installer sha256 differs from the manifest"
            Assert-True (-not (Test-Path -LiteralPath "$stagedSetup.part")) "auto-update: .part file survived the verified download"
            Write-Host "ok auto-update download + sha256 verify"

            # The synthetic installer carries the current exe, so the relaunched
            # app would see the same next version again. Roll the manifest back
            # to the current version once the download is verified: the running
            # app already holds the next manifest in memory, and the new
            # instance must report up to date instead of looping.
            $rollbackManifest = [ordered]@{
                version   = $cargoVersion
                notes     = ""
                installer = $updateArtifact
            }
            if ($nextSetupSigner) { $rollbackManifest.signer = $manifestSigner }
            Write-JsonFile -Path $updateManifest -Value $rollbackManifest

            Wait-Until -Message "auto-update: the running app did not exit after spawning the installer helper" -Condition {
                $updateApp.HasExited
            }
            Wait-Until -Message "auto-update: DisplayVersion never became $nextVersion" -Condition {
                $current = Get-ItemProperty -LiteralPath $uninstallKey -ErrorAction SilentlyContinue
                $null -ne $current -and $current.DisplayVersion -eq $nextVersion
            }
            $item = Get-ItemProperty -LiteralPath $uninstallKey
            Assert-True ($item."Inno Setup: Language" -eq "fr") "auto-update: installer language changed to '$($item."Inno Setup: Language")'"
            $appPath = [string]$item."Inno Setup: App Path"
            Assert-True ([System.IO.Path]::GetFullPath($appPath).TrimEnd('\') -eq [System.IO.Path]::GetFullPath($updateDir).TrimEnd('\')) "auto-update: install dir changed ($appPath)"
            Assert-True (@(Get-AppUninstallEntries).Count -eq 1) "auto-update: expected exactly one uninstall entry"
            Assert-True ((Get-Sha256 -Path $updateExe) -eq $zipExeSha) "auto-update: installed exe differs from the portable zip"
            Assert-Shortcut -LinkPath $startMenuShortcut -ExpectedTarget $updateExe
            Write-Host "ok auto-update helper upgraded with the real Inno installer (same dir, same language)"

            $updateRelaunched = $null
            $deadline = (Get-Date).AddSeconds(60)
            while (-not $updateRelaunched) {
                $candidate = @(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue | Where-Object {
                        $_.Id -ne $updateApp.Id -and $_.Path -and ([System.IO.Path]::GetFullPath($_.Path).TrimEnd('\') -eq [System.IO.Path]::GetFullPath($updateExe).TrimEnd('\'))
                    })
                if ($candidate.Count -gt 0) {
                    $updateRelaunched = $candidate[0]
                    break
                }
                Assert-True ((Get-Date) -lt $deadline) "auto-update: the helper did not relaunch the app from $updateExe"
                Start-Sleep -Milliseconds 200
            }
            Wait-Until -Message "auto-update: the relaunched window never appeared" -Condition {
                $current = Get-Process -Id $updateRelaunched.Id -ErrorAction SilentlyContinue
                $null -ne $current -and $current.MainWindowTitle -eq "ngy agent"
            }
            Start-Sleep -Seconds 2
            Assert-True (-not $updateRelaunched.HasExited) "auto-update: the relaunched app exited (update loop?)"
            Assert-True (@(Get-Process -Name "ngy-rust-agent" -ErrorAction SilentlyContinue).Count -eq 1) "auto-update: expected exactly one running app after the restart"
            $item = Get-ItemProperty -LiteralPath $uninstallKey
            Assert-True ($item.DisplayVersion -eq $nextVersion) "auto-update: DisplayVersion changed after the restart ('$($item.DisplayVersion)')"
            Write-Host "ok auto-update relaunched the app (pid $($updateApp.Id) -> $($updateRelaunched.Id))"

            Stop-Process -Id $updateRelaunched.Id -Force
            Wait-Until -Message "auto-update: the relaunched app did not stop" -Condition {
                $null -eq (Get-Process -Id $updateRelaunched.Id -ErrorAction SilentlyContinue)
            }
            Invoke-Uninstall -Dir $updateDir -Label "auto-update"
            Write-Host "ok uninstall auto-update"

            if ($nextSetupSigner) {
                # ---- Negative (ADR-317 / ADR-318): mismatched pin, manifest
                # without "signer", and unsigned installer artifact must all be
                # rejected without exiting, upgrading or spawning the helper. ----
                Invoke-InstalledUpdateRejectionSmoke -TempRoot $tempRoot -BaseSetup $setup -CargoVersion $cargoVersion -NextVersion $nextVersion -ManifestSigner $manifestSigner -SignedSetup $nextSetup -UnsignedSetup $unsignedNextSetup -ZipExeSha $zipExeSha
            }
        }

        Assert-True (-not (Test-Path -LiteralPath $defaultInstallDir)) "default install dir was created by the smoke test"
        Assert-True (-not (Test-Path -LiteralPath $uninstallKey)) "uninstall key still present after all smoke installs"
        Assert-True (-not (Test-Path -LiteralPath $startMenuShortcut)) "start menu shortcut still present after all smoke installs"
        Assert-True (@(Get-AppUninstallEntries).Count -eq 0) "an ngy agent uninstall entry is still present"
        $userDataAfter = @($userDataDirs | ForEach-Object { Test-Path -LiteralPath $_ })
        Assert-True (($userDataAfter -join "|") -eq ($userDataBefore -join "|")) "smoke test changed a real user data folder"
        Write-Host "ok installer smoke (6 languages, reinstall, cross-version upgrade, uninstall)"
    }
    Write-Host "release smoke passed (version $cargoVersion)"
} finally {
    # A temp-installed app, its update helper or the Inno setup it spawned may
    # still be running after a failed auto-update step (and may relaunch itself
    # if a wrongly accepted update leaves the manifest at the next version);
    # stop only processes tied to this smoke's temp root and wait for their file
    # handles to be released.
    if ($tempRoot) {
        $tempPrefix = [System.IO.Path]::GetFullPath($tempRoot).TrimEnd('\') + '\'
        $stopTempProcesses = {
            $leftover = @(Get-Process -ErrorAction SilentlyContinue | Where-Object {
                    $path = $null
                    try { $path = $_.Path } catch { }
                    $path -and [System.IO.Path]::GetFullPath($path).StartsWith($tempPrefix, [System.StringComparison]::OrdinalIgnoreCase)
                })
            $helpers = @(Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe'" -ErrorAction SilentlyContinue | Where-Object {
                    $_.CommandLine -and $_.CommandLine.Contains($tempRoot)
                })
            foreach ($process in $leftover) { Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue }
            foreach ($helper in $helpers) { Stop-Process -Id $helper.ProcessId -Force -ErrorAction SilentlyContinue }
            return ($leftover.Count -gt 0 -or $helpers.Count -gt 0)
        }
        $deadline = (Get-Date).AddSeconds(10)
        while ($true) {
            $stopped = & $stopTempProcesses
            if (-not $stopped) { break }
            if ((Get-Date) -ge $deadline) { break }
            Start-Sleep -Milliseconds 200
        }
    }
    # If an install failed halfway, remove its uninstall entry before deleting
    # the temp folder. Only touch an install located inside tempRoot.
    if ($tempRoot -and (Test-Path -LiteralPath $uninstallKey)) {
        $leftover = Get-ItemProperty -LiteralPath $uninstallKey -ErrorAction SilentlyContinue
        $location = if ($leftover) { [string]$leftover.InstallLocation } else { "" }
        if ($location -and ([System.IO.Path]::GetFullPath($location).StartsWith($tempPrefix, [System.StringComparison]::OrdinalIgnoreCase))) {
            $unins = Join-Path $location "unins000.exe"
            if (Test-Path -LiteralPath $unins) {
                try {
                    $process = Start-Process -FilePath $unins -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART") -PassThru
                    [void]$process.WaitForExit(60000)
                    $deadline = (Get-Date).AddSeconds(20)
                    while ((Test-Path -LiteralPath $uninstallKey) -and ((Get-Date) -lt $deadline)) {
                        Start-Sleep -Milliseconds 250
                    }
                } catch { }
            }
        }
    }
    # The guard ensured no shortcut existed before the run, so a leftover after
    # a failed smoke (with the uninstall key already gone) is ours to remove.
    if ($smokeOwnsShortcut -and (Test-Path -LiteralPath $startMenuShortcut) -and -not (Test-Path -LiteralPath $uninstallKey)) {
        Remove-Item -LiteralPath $startMenuShortcut -Force -ErrorAction SilentlyContinue
    }
    if ($tempRoot -and (Test-Path -LiteralPath $tempRoot)) {
        $tempBase = [System.IO.Path]::GetFullPath([System.IO.Path]::GetTempPath()).TrimEnd('\') + '\'
        $resolved = [System.IO.Path]::GetFullPath($tempRoot)
        if ($resolved.StartsWith($tempBase, [System.StringComparison]::OrdinalIgnoreCase)) {
            $deadline = (Get-Date).AddSeconds(10)
            while ((Test-Path -LiteralPath $resolved) -and ((Get-Date) -lt $deadline)) {
                if ($stopTempProcesses) { [void](& $stopTempProcesses) }
                Remove-Item -LiteralPath $resolved -Recurse -Force -ErrorAction SilentlyContinue
                if (Test-Path -LiteralPath $resolved) { Start-Sleep -Milliseconds 250 }
            }
        }
    }
}
