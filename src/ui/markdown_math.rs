//! KaTeX 数学公式的本地排版与栅格化（ADR-282）。
//!
//! 源 `KatexMath.jsx` 在浏览器里用 KaTeX 把 TeX 变成 HTML；GPUI 没有 HTML
//! 渲染器，这里用 `katex-native`（katex-rs 的本地排版层，带 KaTeX 字体）把公式
//! 排成 display list 并栅格化成 `RenderImage`。结果按 (TeX, 行内 / 块级, 颜色,
//! 字号) 缓存，重绘时不重复排版与栅格化。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::RenderImage;
use image::RgbaImage;
use katex_native::katex::KatexContext;

/// 一张排好版的公式图，以及它在目标字号下的像素尺寸。
#[derive(Clone)]
pub(crate) struct MathImage {
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct MathKey {
    tex: String,
    display: bool,
    color: u32,
    px_per_em: u32,
}

fn cache() -> &'static Mutex<HashMap<MathKey, Option<MathImage>>> {
    static CACHE: OnceLock<Mutex<HashMap<MathKey, Option<MathImage>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

thread_local! {
    /// katex-rs 的函数 / 符号表构建一次即可；每个线程各自持有（不要求 Sync）。
    static KATEX: KatexContext = KatexContext::default();
}

/// 把一个 TeX 公式排成图片。`None` 表示 KaTeX 解析 / 排版失败，调用方按源的
/// 错误样式显示原文。
pub(crate) fn math_image(
    color: gpui_kit::Hsla,
    tex: &str,
    display: bool,
    px_per_em: f32,
) -> Option<MathImage> {
    let source = tex.trim();
    if source.is_empty() || px_per_em <= 0. {
        return None;
    }
    let color_key = u32::from(color.to_rgb());
    let key = MathKey {
        tex: source.to_string(),
        display,
        color: color_key,
        px_per_em: (px_per_em * 10.).round() as u32,
    };
    if let Ok(cache) = cache().lock()
        && let Some(hit) = cache.get(&key)
    {
        return hit.clone();
    }
    let rendered = render_math(source, display, color_key, px_per_em);
    if let Ok(mut cache) = cache().lock() {
        cache.insert(key, rendered.clone());
    }
    rendered
}

fn render_math(tex: &str, display: bool, color: u32, px_per_em: f32) -> Option<MathImage> {
    let color = katex_native::Color {
        r: (color >> 24) as u8,
        g: (color >> 16) as u8,
        b: (color >> 8) as u8,
        a: color as u8,
    };
    let layout = KATEX
        .with(|ctx| katex_native::layout(ctx, tex, display))
        .ok()?;
    let raster = katex_native::raster::rasterize(&layout, px_per_em as f64, color)?;
    if raster.width == 0 || raster.height == 0 {
        return None;
    }
    let mut image = RgbaImage::from_raw(raster.width, raster.height, raster.rgba)?;
    // GPUI 的 RenderImage 按 BGRA 上传（与 gpui-pre 解码静态图片后的格式一致）。
    for pixel in image.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let width = raster.width as f32;
    let height = raster.height as f32;
    Some(MathImage {
        image: Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
        width,
        height,
    })
}
