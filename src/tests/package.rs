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
        "target\\release\\ngy-rust-agent.exe",
        "README.md",
        "portable.txt",
        "Compress-Archive",
        "dist\\$name.zip",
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
        "dist\\$name-setup.exe",
        "/DAppVersion=$version",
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
        "dist\\latest.json",
        "Get-FileHash",
        "sha256",
        "portable",
        "installer",
        "$builtInstaller",
        "notes",
        "UTF8Encoding($false)",
    ] {
        assert!(
            package.contains(needle),
            "tools/package.ps1 missing {needle}"
        );
    }
    let readme = include_str!("../../README.md");
    for needle in ["NGY_UPDATE_URL", "latest.json", "自动更新", "SHA-256"] {
        assert!(readme.contains(needle), "README.md missing {needle}");
    }
}
