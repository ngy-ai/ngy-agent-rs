# Release smoke test for the dist/ artifacts (ADR-302 / ADR-303).
#
# Usage (from anywhere):
#   powershell -ExecutionPolicy Bypass -File tools/release_smoke.ps1
#   powershell -ExecutionPolicy Bypass -File tools/release_smoke.ps1 -NoInstaller
#   powershell -ExecutionPolicy Bypass -File tools/release_smoke.ps1 -Dist <folder>
#
# Checks, in order:
#   1. latest.json names the Cargo.toml version; every listed artifact is a
#      plain file name inside dist with matching size and SHA-256.
#   2. The portable zip holds exactly ngy-rust-agent.exe, README.md and
#      portable.txt, and the exe version resource matches the manifest.
#   3. tools/installer.iss declares the app's six languages with English first
#      (fallback) and ShowLanguageDialog=auto.
#   4. Unless -NoInstaller: each of en / zh_CN / zh_TW / fr / de / ru is
#      silent-installed into its own temp folder; the uninstall key must record
#      that exact language, the installed exe / README hashes must equal the
#      zip's, and no portable.txt may be installed. The en copy is then
#      reinstalled without /DIR or /LANG to exercise the upgrade path (previous
#      folder and language reused, one uninstall entry). Every install must
#      create the start menu shortcut pointing at its exe, and every copy is
#      uninstalled with folder, uninstall key, shortcut and language value
#      verified gone.
#   5. Unless -NoInstaller: a synthetic next-version installer is compiled from
#      the same installer.iss (AppVersion bumped, stage dir = the extracted
#      zip) with ISCC (skipped with a note when ISCC is missing); this version
#      is installed with /LANG=fr and upgraded with the auto-update helper's
#      exact arguments (/VERYSILENT /SUPPRESSMSGBOXES /NORESTART), checking
#      DisplayVersion, the reused folder and language, and one uninstall entry.
#
# Safety: refuses to run while ngy-rust-agent is running or while an ngy agent
# uninstall key exists (the AppId is fixed, so a smoke install would overwrite
# a real one), or while the start menu shortcut ngy agent.lnk exists. The
# installer creates that shortcut on every smoke install and its uninstaller
# removes it; the script asserts the target and the removal. /NOICONS does not
# suppress it ([Icons] uses {autoprograms}, and the wizard's group page is
# disabled). All installs go to a unique temp folder removed in finally; the
# real database and %LOCALAPPDATA% / %APPDATA% data folders are never touched.
param(
    [string]$Dist = "",
    [switch]$NoInstaller
)

$ErrorActionPreference = "Stop"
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

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw $Message
    }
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
    if ($process.ExitCode -ne 0) {
        throw "$Label failed with exit code $($process.ExitCode)"
    }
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

$smokeOwnsShortcut = $false

try {
    # ---- Manifest, portable zip and installer language declarations. ----
    $manifestPath = Join-Path $Dist "latest.json"
    Assert-True (Test-Path -LiteralPath $manifestPath) "latest.json not found in $Dist"
    $manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $cargoVersion = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1).Matches.Groups[1].Value
    Assert-True ($manifest.version -eq $cargoVersion) "latest.json version '$($manifest.version)' != Cargo.toml '$cargoVersion'"
    Assert-True ($null -ne $manifest.PSObject.Properties["notes"]) "latest.json is missing 'notes'"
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

    Assert-InstallerLanguages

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
                Invoke-Setup -Path $setup -Label "upgrade (en)" -Arguments @(
                    "/VERYSILENT", "/CURRENTUSER", "/SUPPRESSMSGBOXES", "/NORESTART"
                )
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
            $parts = @($cargoVersion.Split('.'))
            Assert-True ($parts.Count -eq 3) "Cargo version must be MAJOR.MINOR.PATCH (got '$cargoVersion')"
            $nextVersion = "{0}.{1}.{2}" -f $parts[0], $parts[1], ([int]$parts[2] + 1)
            $nextOut = Join-Path $tempRoot "next-installer"
            New-Item -ItemType Directory -Path $nextOut -Force | Out-Null
            $compileOutput = & $iscc "-dAppVersion=$nextVersion" "-dStageDir=`"$zipDir`"" "-o$nextOut" (Join-Path $root "tools\installer.iss") 2>&1
            Assert-True ($LASTEXITCODE -eq 0) "ISCC failed to compile the $nextVersion installer: $($compileOutput | Select-Object -Last 3)"
            $nextSetup = Join-Path $nextOut "ngy-agent-$nextVersion-windows-x64-setup.exe"
            Assert-True (Test-Path -LiteralPath $nextSetup) "next-version installer missing: $nextSetup"

            $upgradeDir = Join-Path $tempRoot "install-cross-version"
            Invoke-Setup -Path $setup -Label "cross-version base install ($cargoVersion)" -Arguments @(
                "/VERYSILENT", "/CURRENTUSER", "/SUPPRESSMSGBOXES", "/NORESTART",
                "/LANG=fr", "/DIR=`"$upgradeDir`""
            )
            $item = Get-ItemProperty -LiteralPath $uninstallKey
            Assert-True ($item.DisplayVersion -eq $cargoVersion) "cross-version base: DisplayVersion '$($item.DisplayVersion)' != '$cargoVersion'"
            Assert-True ($item."Inno Setup: Language" -eq "fr") "cross-version base: language '$($item."Inno Setup: Language")' != 'fr'"
            Invoke-Setup -Path $nextSetup -Label "cross-version upgrade ($nextVersion)" -Arguments @(
                "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"
            )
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
    # If an install failed halfway, remove its uninstall entry before deleting
    # the temp folder. Only touch an install located inside tempRoot.
    if ($tempRoot -and (Test-Path -LiteralPath $uninstallKey)) {
        $leftover = Get-ItemProperty -LiteralPath $uninstallKey -ErrorAction SilentlyContinue
        $location = if ($leftover) { [string]$leftover.InstallLocation } else { "" }
        $tempPrefix = [System.IO.Path]::GetFullPath($tempRoot).TrimEnd('\') + '\'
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
            Remove-Item -LiteralPath $resolved -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
