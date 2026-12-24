//! The asset source the window registers: GPUI Kit's default icon bundle plus
//! the icons this app draws that are outside `default-icons.txt`.
//!
//! `gpui_kit::assets::Assets` embeds only the ~106 icons named in that list
//! (ADR-064). An `IconName` outside it still compiles and its `path()` exists,
//! but `load` fails at runtime — the button draws a blank box and only a debug
//! log line says why. The composer's 技能 (`Sparkles`) and send
//! (`SendHorizontal`) buttons hit exactly that (ADR-098).
//!
//! Composing the two extra icons keeps the binary from carrying all 1830
//! Lucide icons while making the ones the pages ask for load.

use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use gpui_kit::assets::Assets;
use gpui_kit::{AssetSource, Result, SharedString};

/// 资源管理的 Material 文件图标（ADR-132），路径前缀 `material-icons/`。
pub(crate) mod material_icons;

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Sparkles,
        SendHorizontal,
        Copy,
        Check,
        GitBranch,
        X,
        Trash,
        Code,
        Save,
        House,
        ChevronsDownUp,
        Pin,
        MessageSquarePlus,
        Pencil,
        FolderSearch,
        Music,
        Film,
        Volume2,
        VolumeX,
        Image,
        FilePlus,
        FolderPlus,
        FilePen,
        FileDiff,
        Columns2,
        Rows2,
        Languages,
        Clock,
        Wrench,
        MessageSquare,
        Clipboard,
        Zap
    ]
);

/// GPUI Kit's defaults with the extra icons on top.
pub(crate) struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = material_icons::load(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        match Assets.load(path) {
            Ok(asset) => Ok(asset),
            Err(_) => ExtraIcons.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names = Assets.list(path)?;
        for name in ExtraIcons.list(path)? {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(names)
    }
}

/// 窗口图标：打包进二进制的 256×256 PNG（`tools/gen_icon.py` 生成），启动时
/// 解码一次；窗口创建与测试共用（ADR-283）。
pub(crate) fn app_icon() -> Arc<image::RgbaImage> {
    static ICON: OnceLock<Arc<image::RgbaImage>> = OnceLock::new();
    ICON.get_or_init(|| {
        let image = image::load_from_memory(include_bytes!("../assets/icon.png"))
            .expect("embedded app icon is a valid PNG")
            .to_rgba8();
        Arc::new(image)
    })
    .clone()
}
