; Windows installer for NGY Agent (ADR-298 / ADR-301).
;
; Built by tools/package.ps1 after the portable zip:
;   ISCC.exe /DAppVersion=0.1.0 tools\installer.iss
;
; The installer deliberately does NOT ship portable.txt: an installed copy keeps
; its database, backups, .env, ui.json, attachments and caches under
; %LOCALAPPDATA%\ngy-rust-agent and %APPDATA%\ngy-rust-agent (ADR-285/290).
;
; AppId is the upgrade identity: never change it, or a new version installs
; side by side and leaves the old uninstall entry behind.
;
; Six languages match the app's six UI locales (src/i18n.rs): English is
; listed first so it is the fallback for unmatched system languages, exactly
; like Lang::from_os(). Inno Setup picks the language from the Windows UI
; language: exact LanguageID first, then the primary language (Simplified and
; Traditional Chinese never cross-match), then the first entry. With
; ShowLanguageDialog=auto the picker only appears when none of the six matches.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

#ifndef StageDir
  #define StageDir "..\dist\ngy-agent-" + AppVersion + "-windows-x64"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

#define AppName "ngy agent"
#define AppExe "ngy-rust-agent.exe"

[Setup]
AppId={{276E09DD-B428-4393-8800-57880E1D6372}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
VersionInfoVersion={#AppVersion}.0
VersionInfoProductVersion={#AppVersion}.0
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} Setup
DefaultDirName={autopf}\ngy agent
DefaultGroupName=ngy agent
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename=ngy-agent-{#AppVersion}-windows-x64-setup
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic
ShowLanguageDialog=auto
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zh_CN"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
Name: "zh_TW"; MessagesFile: "compiler:Languages\ChineseTraditional.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
