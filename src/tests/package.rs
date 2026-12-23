//! 打包发布资源（ADR-283）：应用图标能解码、窗口带上它，Windows 资源脚本与
//! 打包脚本都接在这条线上。

#[test]
fn app_icon_decodes_and_is_attached_to_the_window() {
    let icon = crate::assets::app_icon();
    assert_eq!((icon.width(), icon.height()), (256, 256));
    assert!(icon.pixels().any(|pixel| pixel.0[3] > 0));
    let main = include_str!("../main.rs");
    assert!(
        main.contains("icon: Some(assets::app_icon())"),
        "main.rs 必须把应用图标交给 WindowOptions"
    );
}

#[test]
fn windows_resources_and_packaging_script_are_wired() {
    let build = include_str!("../../build.rs");
    for needle in [
        "winresource::WindowsResource::new()",
        "assets/icon.ico",
        "ProductName",
        "ProductVersion",
        "FileVersion",
    ] {
        assert!(build.contains(needle), "build.rs missing {needle}");
    }
    let cargo = include_str!("../../Cargo.toml");
    assert!(cargo.contains("[build-dependencies]"));
    assert!(cargo.contains("winresource"));
    assert!(cargo.contains("[profile.release]"));
    let package = include_str!("../../tools/package.ps1");
    for needle in [
        "cargo build --release",
        "cargo build --release failed",
        "target\\release\\ngy-rust-agent.exe",
        "README.md",
        "portable.txt",
        "Compress-Archive",
        "-Dist",
        "$zip = Join-Path $Dist \"$name.zip\"",
    ] {
        assert!(
            package.contains(needle),
            "tools/package.ps1 missing {needle}"
        );
    }
    assert!(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.ico")).is_file()
    );
    let readme = include_str!("../../README.md");
    for needle in [
        "NGY_DB",
        "%LOCALAPPDATA%",
        "portable.txt",
        "tools\\package.ps1",
    ] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}

// ADR-298: Inno Setup 安装器。脚本钉住升级身份（AppId）、默认按当前用户安装、
// 只装 exe + README（不带 portable.txt），打包脚本在找得到 ISCC 时编译它。
#[test]
fn windows_installer_is_wired() {
    let iss = include_str!("../../tools/installer.iss");
    for needle in [
        "AppId={{276E09DD-B428-4393-8800-57880E1D6372}",
        "DefaultDirName={autopf}\\ngy agent",
        "PrivilegesRequired=lowest",
        "PrivilegesRequiredOverridesAllowed=dialog commandline",
        "ArchitecturesAllowed=x64compatible",
        "ArchitecturesInstallIn64BitMode=x64compatible",
        "OutputBaseFilename=ngy-agent-{#AppVersion}-windows-x64-setup",
        "SetupIconFile=..\\assets\\icon.ico",
        "UninstallDisplayIcon={app}\\{#AppExe}",
        "Source: \"{#StageDir}\\{#AppExe}\"",
        "Source: \"{#StageDir}\\README.md\"",
        "#ifndef StageDir",
        "Name: \"{autoprograms}\\{#AppName}\"",
        "Name: \"{autodesktop}\\{#AppName}\"",
        "Tasks: desktopicon",
        "Flags: unchecked",
        "Flags: nowait postinstall skipifsilent",
    ] {
        assert!(iss.contains(needle), "tools/installer.iss missing {needle}");
    }
    // 安装版不携带 portable.txt：数据落在用户数据目录（ADR-285/290）。
    let files = iss.split("[Files]").nth(1).expect("[Files] section");
    let files = files.split("[Icons]").next().expect("[Icons] section");
    assert!(
        !files.contains("portable"),
        "[Files] must not ship portable.txt"
    );
    let package = include_str!("../../tools/package.ps1");
    for needle in [
        "installer.iss",
        "NGY_ISCC",
        "ISCC.exe",
        "NoInstaller",
        "$setupPath = Join-Path $Dist \"$name-setup.exe\"",
        "/DAppVersion=$version",
        "/DStageDir=",
        "/DOutputDir=",
    ] {
        assert!(
            package.contains(needle),
            "tools/package.ps1 missing {needle}"
        );
    }
    let readme = include_str!("../../README.md");
    for needle in ["setup.exe", "Inno Setup", "NGY_ISCC"] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}

// ADR-299: 打包脚本顺带写出更新清单 latest.json（版本 + 各产物相对地址、SHA-256、
// 大小），README 说明 NGY_UPDATE_URL 的用法；没有安装器时清单里只列 zip。
#[test]
fn update_manifest_is_published_with_the_release() {
    let package = include_str!("../../tools/package.ps1");
    for needle in [
        "$manifestPath = Join-Path $Dist \"latest.json\"",
        "Get-FileHash",
        "sha256",
        "portable",
        "installer",
        "$builtInstaller",
        "notes",
        "signer",
        "$manifest.signer",
        "UTF8Encoding($false)",
    ] {
        assert!(
            package.contains(needle),
            "tools/package.ps1 missing {needle}"
        );
    }
    let readme = include_str!("../../README.md");
    for needle in [
        "NGY_UPDATE_URL",
        "latest.json",
        "自动更新",
        "SHA-256",
        "signer",
    ] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}

// ADR-301: 安装器六语本地化。六份 Inno Setup 自带语言包与应用六种界面语言一一对应
// （zh-CN / zh-TW 在 .iss 里只能写字母数字下划线，故为 zh_CN / zh_TW），英文排第一
// 作未匹配系统语言的回退；ShowLanguageDialog=auto 只在六种都不匹配时才弹选择框。
#[test]
fn windows_installer_speaks_the_six_app_languages() {
    let iss = include_str!("../../tools/installer.iss");
    let section = iss
        .split("[Languages]")
        .nth(1)
        .expect("[Languages] section")
        .split("[Tasks]")
        .next()
        .expect("[Tasks] section");
    let entries: Vec<&str> = section
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("Name:"))
        .collect();
    let name_of = |line: &str| -> String {
        line.split("Name: \"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_default()
            .to_string()
    };
    let names: Vec<String> = entries.iter().map(|line| name_of(line)).collect();
    let expected = [
        ("en", "compiler:Default.isl"),
        ("zh_CN", "compiler:Languages\\ChineseSimplified.isl"),
        ("zh_TW", "compiler:Languages\\ChineseTraditional.isl"),
        ("fr", "compiler:Languages\\French.isl"),
        ("de", "compiler:Languages\\German.isl"),
        ("ru", "compiler:Languages\\Russian.isl"),
    ];
    assert_eq!(entries.len(), expected.len(), "installer language count");
    for (line, (name, file)) in entries.iter().zip(expected) {
        assert!(line.contains(&format!("Name: \"{name}\"")), "{line}");
        assert!(
            line.contains(&format!("MessagesFile: \"{file}\"")),
            "{line}"
        );
    }
    // 英文第一 = 未匹配时的回退，与 Lang::from_os() 的默认一致。
    assert_eq!(
        names[0], "en",
        "English must stay the first (fallback) language"
    );
    // 应用六种界面语言每一种都要有对应安装器语言；多语言时只允许字母数字下划线。
    for lang in crate::i18n::LOCALES {
        let code = lang.code().replace('-', "_");
        assert!(
            names.iter().any(|name| name == &code),
            "installer missing app locale {code}"
        );
        assert!(
            code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "Inno Setup language name {code} has invalid characters"
        );
    }
    assert!(
        iss.lines()
            .any(|line| line.trim() == "ShowLanguageDialog=auto"),
        "installer must only show the language picker when no system language matches"
    );
    let readme = include_str!("../../README.md");
    for needle in [
        "六种语言",
        "简体中文",
        "繁體中文",
        "Français",
        "Deutsch",
        "Русский",
    ] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}

// ADR-302 / ADR-303 / ADR-305 / ADR-311: 发布前冒烟脚本。读 latest.json 校验版本 /
// 大小 / SHA-256，解压 zip 核对文件集与版本资源，静态核对安装器六语声明；用合成下一
// 版本便携 zip 跑便携版自动更新（下载校验、换 exe 并刷新 README、助手重启、.old 清理、
// portable.txt 与数据留在 exe 旁、不循环）；再逐语静默安装、覆盖升级、卸载并确认清理；
// 安装必须建出指向 exe 的开始菜单
// 快捷方式并在卸载后消失（/NOICONS 不会阻止它），跨版本升级用 ISCC 临时编一个下一版本
// 安装器、按自动更新助手的实参覆盖安装并核对 DisplayVersion / 目录 / 语言 / 单一卸载项。
#[test]
fn release_smoke_script_is_wired() {
    let script = format!(
        "{}\n{}\n{}",
        include_str!("../../tools/release_smoke.ps1"),
        include_str!("../../tools/release_smoke_lib.ps1"),
        include_str!("../../tools/signing.ps1"),
    );
    for needle in [
        "latest.json",
        "ConvertFrom-Json",
        "Get-FileHash",
        "sha256",
        "Expand-Archive",
        "portable.txt",
        "VersionInfo.FileVersion",
        "ShowLanguageDialog=auto",
        "Inno Setup: Language",
        "Inno Setup: App Path",
        "unins000.exe",
        "/VERYSILENT",
        "/CURRENTUSER",
        "/LANG=$lang",
        "Get-AppUninstallEntries",
        "Get-Process -Name \"ngy-rust-agent\"",
        "Programs\\ngy agent",
        "HKLM:",
        "NoInstaller",
        "$startMenuShortcut",
        "WScript.Shell",
        "Assert-Shortcut",
        "start menu shortcut already exists",
        "Get-IsccPath",
        "-dAppVersion=$nextVersion",
        "-dStageDir=",
        "cross-version upgrade",
        "NGY_UPDATE_AUTO",
        "NGY_UPDATE_URL",
        "NGY_UPDATE_SIGNER",
        "auto-update download + sha256 verify",
        "auto-update helper upgraded with the real Inno installer",
        "auto-update relaunched the app",
        "Start-InstalledSmokeApp",
        "auto-update rejected a mismatched installer pin",
        "auto-update (mismatched pin)",
        "Invoke-InstalledUpdateRejectionSmoke",
        "auto-update rejected an installer manifest without signer",
        "auto-update rejected an unsigned installer after download",
        "manifest-without-signer",
        "unsigned-installer",
        "install-reject-source-",
        "unsigned-next-installer",
        "an installer helper was spawned despite the rejection",
        "update-localappdata",
        "portable-auto-update",
        "ngy-synthetic-portable",
        "portable auto-update download + sha256 verify",
        "portable auto-update swapped the exe",
        "portable auto-update relaunched the app and cleaned .old",
        "portable auto-update refreshed README and kept portable data beside the exe",
        "README.md was not refreshed",
        "README.md.$nextVersion.new",
        "ngy-rust-agent.exe.old",
        "portable-update-localappdata",
        "DisplayVersion",
        "Invoke-SignedPortableUpdateSmoke",
        "Assert-PortableUpdateRejected",
        "Remove-SignFile",
        "Start-PortableSmokeApp",
        "signed auto-update re-signed the synthetic exe",
        "signed auto-update download + sha256 verify",
        "signed auto-update verified the Authenticode signer and swapped the exe",
        "signed auto-update relaunched with the pinned signer",
        "signed auto-update rejected a mismatched pin",
        "signed auto-update rejected a manifest without signer",
        "signed auto-update rejected an unsigned artifact after download",
        "skipped signed-update smoke (unsigned release)",
        "synthetic next-version installer",
        "DefaultThumbprint",
        "Assert-Signature",
        "Get-AuthenticodeSignature",
        "ok unsigned release",
        "signed by different certificates",
        "Authenticode signature",
        "manifestSigner",
        "latest.json signer",
        "pins a signer",
        "portable exe signer",
        "release smoke passed",
    ] {
        assert!(
            script.contains(needle),
            "release smoke scripts missing {needle}"
        );
    }
    for lang in ["en", "zh_CN", "zh_TW", "fr", "de", "ru"] {
        assert!(
            script.contains(&format!("\"{lang}\"")),
            "release smoke scripts missing language {lang}"
        );
    }
    for isl in [
        "compiler:Default.isl",
        "ChineseSimplified.isl",
        "ChineseTraditional.isl",
        "French.isl",
        "German.isl",
        "Russian.isl",
    ] {
        assert!(script.contains(isl), "release smoke scripts missing {isl}");
    }
    let readme = include_str!("../../README.md");
    for needle in [
        "tools\\release_smoke.ps1",
        "-NoInstaller",
        "Inno Setup: Language",
        "跨版本",
        "NGY_UPDATE_AUTO",
        "自动更新",
        "便携版自动更新",
        "README.md` 更新为合成版本",
        "ngy agent.lnk",
        "NGY_SIGN_CERT",
        "Authenticode",
        "ok unsigned release",
        "NGY_UPDATE_SIGNER",
        "WinVerifyTrust",
        "签名段",
    ] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}

// ADR-319: 一键发布脚本串起版本一致性检查、质量门、打包与发布冒烟。
#[test]
fn release_script_is_wired() {
    let script = include_str!("../../tools/release.ps1");
    for needle in [
        "close ngy-rust-agent before releasing",
        "Cargo.toml",
        "Cargo.lock",
        "installer.iss",
        "MAJOR.MINOR.PATCH",
        "Get-CargoVersion",
        "Get-LockVersion",
        "Get-InstallerVersion",
        "Get-SignConfig",
        "unsigned release",
        "check.ps1",
        "package.ps1",
        "release_smoke.ps1",
        "-NoInstaller",
        "-Notes",
        "-Dist",
        "Invoke-ReleaseStep",
        "release $version passed (check, package, smoke)",
    ] {
        assert!(
            script.contains(needle),
            "tools/release.ps1 missing {needle}"
        );
    }
    let readme = include_str!("../../README.md");
    assert!(
        readme.contains("tools\\release.ps1"),
        "README.md missing tools\\release.ps1"
    );
}

// ADR-307: 可选 Authenticode 签名。NGY_SIGN_CERT 给证书指纹（CurrentUser/LocalMachine
// 的 My 存储）或 .pfx 路径，NGY_SIGN_PASS / NGY_SIGN_TIMESTAMP 可选，signtool 从
// NGY_SIGNTOOL、PATH 或 Windows Kits 查找；exe 在压缩 zip 前签，setup 在编译后、
// 写 latest.json 前签；没配证书时跳过并提示。
#[test]
fn optional_code_signing_is_wired() {
    let package = include_str!("../../tools/package.ps1");
    let signing = include_str!("../../tools/signing.ps1");
    let signing_source = format!("{package}\n{signing}");
    for needle in [
        "NGY_SIGN_CERT",
        "NGY_SIGN_PASS",
        "NGY_SIGN_TIMESTAMP",
        "NGY_SIGNTOOL",
        "signtool.exe",
        "Invoke-SignFile",
        "/fd",
        "sha256",
        "/sha1",
        "/sm",
        "/tr",
        "/td",
        "Get-AuthenticodeSignature",
        "SignerCertificate",
        "code signing not configured; skipped signing",
        "signtool failed to sign",
        "$signerThumbprint",
        "$manifest.signer",
        "signer thumbprint is invalid",
        "return $thumbprint",
    ] {
        assert!(
            signing_source.contains(needle),
            "signing scripts missing {needle}"
        );
    }
    let sign_exe = package
        .find("Invoke-SignFile -Config $sign -Path (Join-Path $stage \"ngy-rust-agent.exe\")")
        .expect("portable exe signing call");
    let zip = package.find("Compress-Archive").expect("zip step");
    assert!(
        sign_exe < zip,
        "the portable exe must be signed before zipping"
    );
    let sign_setup = package
        .find("Invoke-SignFile -Config $sign -Path (Join-Path $Dist \"$name-setup.exe\")")
        .expect("installer signing call");
    let manifest = package
        .find("$manifestPath = Join-Path $Dist \"latest.json\"")
        .expect("manifest step");
    assert!(
        sign_setup < manifest,
        "the installer must be signed before latest.json is written"
    );
    let readme = include_str!("../../README.md");
    for needle in [
        "NGY_SIGN_CERT",
        "NGY_SIGN_PASS",
        "NGY_SIGN_TIMESTAMP",
        "signtool",
        "Authenticode",
    ] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}

// ADR-320: GitHub Actions 在 Windows runner 上跑质量门与完整自签冒烟。
#[test]
fn ci_workflow_is_wired() {
    let workflow = include_str!("../../.github/workflows/ci.yml");
    for needle in [
        "windows-latest",
        "actions/checkout@v7",
        "dtolnay/rust-toolchain@1.100.1",
        "components: rustfmt, clippy",
        "Swatinem/rust-cache@v2",
        "tools\\check.ps1",
        "tools\\self_sign_smoke.ps1",
        "Ensure Inno Setup 7",
        "innosetup-7.1.1-x64.exe",
        "Inno Setup 7 installer sha256 mismatch",
        "Inno Setup 7 (ISCC.exe) not found",
        "NGY_ISCC=$iscc",
        "workflow_dispatch",
        "pull_request",
        "permissions:",
        "contents: read",
        "concurrency:",
        "timeout-minutes:",
        "Quality gate",
        "Signed release smoke",
    ] {
        assert!(workflow.contains(needle), "ci.yml missing {needle}");
    }
    let readme = include_str!("../../README.md");
    for needle in [
        "GitHub Actions",
        ".github\\workflows\\ci.yml",
        "self_sign_smoke.ps1",
    ] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
    let attributes = include_str!("../../.gitattributes");
    assert!(
        attributes.contains("*.sql text eol=lf"),
        ".gitattributes must keep SQL fixtures LF for Windows CI"
    );
}

// ADR-335: 更新清单 Ed25519 签名：package.ps1 用 NGY_UPDATE_SIGN_KEY 签 latest.json，
// 应用用 NGY_UPDATE_PUBLIC_KEY 固定公钥，自签冒烟生成临时密钥并跑签名清单冒烟。
#[test]
fn manifest_signature_is_wired() {
    let package = include_str!("../../tools/package.ps1");
    for needle in [
        "NGY_UPDATE_SIGN_KEY",
        "Get-UpdateSignerPath",
        "update-sign",
        "manifest signed (Ed25519 public key",
    ] {
        assert!(
            package.contains(needle),
            "tools/package.ps1 missing {needle}"
        );
    }
    let signing = include_str!("../../tools/signing.ps1");
    for needle in [
        "function Get-UpdateSignerPath",
        "target\\release\\update-sign.exe",
        "cargo build --release --bin update-sign",
    ] {
        assert!(
            signing.contains(needle),
            "tools/signing.ps1 missing {needle}"
        );
    }
    let smoke = include_str!("../../tools/release_smoke.ps1");
    for needle in [
        "NGY_UPDATE_PUBLIC_KEY",
        "NGY_UPDATE_SIGN_KEY",
        "Invoke-ManifestSignatureSmoke",
        "ok manifest signature",
    ] {
        assert!(smoke.contains(needle), "release_smoke.ps1 missing {needle}");
    }
    let lib = include_str!("../../tools/release_smoke_lib.ps1");
    for needle in [
        "Invoke-ManifestSignatureSmoke",
        "update-sign",
        "tampered manifest",
        "manifest without signature",
        "manifest signed by another key",
        "manifest signature accepted and updated the portable app",
    ] {
        assert!(
            lib.contains(needle),
            "release_smoke_lib.ps1 missing {needle}"
        );
    }
    let self_sign = include_str!("../../tools/self_sign_smoke.ps1");
    for needle in [
        "NGY_UPDATE_SIGN_KEY",
        "NGY_UPDATE_PUBLIC_KEY",
        "keygen",
        "update-sign",
        "ok manifest signature",
    ] {
        assert!(
            self_sign.contains(needle),
            "self_sign_smoke.ps1 missing {needle}"
        );
    }
    let release = include_str!("../../tools/release.ps1");
    assert!(
        release.contains("manifest signing configured (NGY_UPDATE_SIGN_KEY)"),
        "tools/release.ps1 missing manifest signing status"
    );
    let readme = include_str!("../../README.md");
    for needle in ["NGY_UPDATE_PUBLIC_KEY", "NGY_UPDATE_SIGN_KEY", "Ed25519"] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}

// ADR-316: 一键自签冒烟。临时证书 → package.ps1 -Dist 临时目录签名打包 →
// release_smoke.ps1 -Dist 同一目录跑签名/pin 全链路 → 清理证书与临时目录；
// 真实 dist 与调用者的签名环境变量都不受影响。
#[test]
fn self_signed_smoke_is_wired() {
    let script = include_str!("../../tools/self_sign_smoke.ps1");
    for needle in [
        "New-SelfSignedCertificate",
        "Cert:\\CurrentUser\\My",
        "$env:NGY_SIGN_CERT = $thumbprint",
        "$env:NGY_SIGN_TIMESTAMP = \"none\"",
        "\"-Dist\", $tempDist",
        "package.ps1",
        "release_smoke.ps1",
        "Remove-Item -LiteralPath $certPath",
        "Remove-Item -LiteralPath $resolved -Recurse",
        "-NoInstaller",
        "self-signed release smoke passed",
        "$savedEnv",
    ] {
        assert!(
            script.contains(needle),
            "tools/self_sign_smoke.ps1 missing {needle}"
        );
    }
    let iss = include_str!("../../tools/installer.iss");
    for needle in ["#ifndef OutputDir", "OutputDir={#OutputDir}"] {
        assert!(iss.contains(needle), "tools/installer.iss missing {needle}");
    }
    let readme = include_str!("../../README.md");
    for needle in ["tools\\self_sign_smoke.ps1", "自签"] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}

// ADR-338: 发布构建以体积为优先。opt-level = "s" 把 exe 压到约 99 MiB、zip 约 24 MiB；
// 不用 fat LTO（构建时间翻倍只多省约 3 MB），不用 panic = "abort"（html_text 的
// catch_unwind 回退会失效）。
#[test]
fn release_profile_is_size_optimized() {
    let cargo = include_str!("../../Cargo.toml");
    let start = cargo
        .find("[profile.release]")
        .expect("Cargo.toml missing [profile.release]");
    let section = &cargo[start..];
    let end = section.find("\n[").unwrap_or(section.len());
    let profile = &section[..end];
    for needle in [
        "lto = \"thin\"",
        "codegen-units = 1",
        "strip = \"symbols\"",
        "opt-level = \"s\"",
    ] {
        assert!(
            profile.contains(needle),
            "release profile missing {needle}: {profile}"
        );
    }
    assert!(
        !profile.contains("panic = \"abort\""),
        "panic=abort breaks html_text catch_unwind fallback"
    );
    assert!(
        !profile.contains("lto = \"fat\""),
        "fat LTO doubles release build time for ~3 MB"
    );
    let readme = include_str!("../../README.md");
    for needle in ["opt-level = \"s\"", "ADR-338"] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}
