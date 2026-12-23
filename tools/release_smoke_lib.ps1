# Helper functions for tools/release_smoke.ps1 (ADR-302..305 / ADR-307 /
# ADR-311 / ADR-312 / ADR-314).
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
