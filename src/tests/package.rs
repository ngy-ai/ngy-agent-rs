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
