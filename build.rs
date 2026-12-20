//! Windows 可执行文件的图标与版本信息（ADR-283）。
//!
//! 资源脚本由 `winresource` 生成并交给 MSVC 的 `rc.exe`；非 Windows 目标直接
//! 跳过。图标来自 `assets/icon.ico`（`tools/gen_icon.py` 按源 favicon 生成）。

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env!("CARGO_PKG_VERSION");
    let numeric = format!("{version}.0");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/icon.ico");
    resource.set("ProductName", "ngy agent");
    resource.set("FileDescription", "ngy agent");
    resource.set("InternalName", "ngy-rust-agent");
    resource.set("OriginalFilename", "ngy-rust-agent.exe");
    resource.set("ProductVersion", &numeric);
    resource.set("FileVersion", &numeric);
    resource.set("LegalCopyright", "Copyright (c) 2026");
    if let Err(error) = resource.compile() {
        if std::env::var("PROFILE").as_deref() == Ok("release") {
            panic!("failed to embed Windows resources: {error}");
        }
        println!("cargo:warning=Windows resource embedding skipped: {error}");
    }
}
