//! KaTeX 数学公式的本地排版与栅格化（ADR-282）。
//!
//! 源 `KatexMath.jsx` 在浏览器里用 KaTeX 把 TeX 变成 HTML；GPUI 没有 HTML
//! 渲染器，这里用 `katex-native`（katex-rs 的本地排版层，带 KaTeX 字体）把公式
//! 排成 display list 并栅格化成 `RenderImage`。结果按 (TeX, 行内 / 块级, 颜色,
//! 字号) 缓存，重绘时不重复排版与栅格化。
//!
//! 同一份 TeX 还会用 katex-rs 的 MathML 输出做线性化（ADR-295）：屏幕阅读器与
//! 选中复制拿到的都是「a / b」「∑_{i = 1}^n i」这样的语义顺序文本，而不是
//! 排版 display list 的绘制顺序（分式的分母会排在分子前面）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::RenderImage;
use image::RgbaImage;
use katex_native::katex::dom_tree::HtmlDomNode;
use katex_native::katex::mathml_tree::{MathDomNode, MathNode, MathNodeType};
use katex_native::katex::{KatexContext, OutputFormat, Settings};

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

type ImageCache = HashMap<MathKey, Option<MathImage>>;
type ReadingCache = HashMap<(String, bool), Option<String>>;

fn cache() -> &'static Mutex<ImageCache> {
    static CACHE: OnceLock<Mutex<ImageCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn reading_cache() -> &'static Mutex<ReadingCache> {
    static CACHE: OnceLock<Mutex<ReadingCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

thread_local! {
    /// katex-rs 的函数 / 符号表构建一次即可；每个线程各自持有（不要求 Sync）。
    static KATEX: KatexContext = KatexContext::default();
}

/// 公式的线性化读法（ADR-295）：按 MathML 语义顺序拼出可读文本，供无障碍标签
/// 与选中复制使用。解析失败返回 `None`，调用方退回 TeX 原文。
pub(crate) fn math_reading(tex: &str, display: bool) -> Option<String> {
    let source = tex.trim();
    if source.is_empty() {
        return None;
    }
    let key = (source.to_string(), display);
    if let Ok(cache) = reading_cache().lock()
        && let Some(hit) = cache.get(&key)
    {
        return hit.clone();
    }
    let reading = read_math(source, display);
    if let Ok(mut cache) = reading_cache().lock() {
        cache.insert(key, reading.clone());
    }
    reading
}

fn read_math(tex: &str, display: bool) -> Option<String> {
    let settings = Settings::builder()
        .display_mode(display)
        .output(OutputFormat::Mathml)
        .throw_on_error(true)
        .build();
    let dom = KATEX
        .with(|ctx| katex_native::katex::render_to_dom_tree(ctx, tex, &settings))
        .ok()?;
    let math = dom.children.iter().find_map(|child| match child {
        HtmlDomNode::MathML(math) => Some(math),
        _ => None,
    })?;
    let text = linearize_mathml(math)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("( ", "(")
        .replace(" )", ")")
        .replace(" (", "(")
        .replace("[ ", "[")
        .replace(" ]", "]")
        .replace(" [", "[");
    (!text.is_empty()).then_some(text)
}

fn linearize_mathml(node: &MathNode) -> String {
    match node.node_type {
        // `<annotation>` 里是 TeX 原文，不属于读法本身。
        MathNodeType::Annotation => String::new(),
        MathNodeType::Mfrac => {
            let parts = linearize_children(node);
            format!(
                "{} / {}",
                parts.first().cloned().unwrap_or_default(),
                parts.get(1).cloned().unwrap_or_default()
            )
        }
        MathNodeType::Msup => {
            let parts = linearize_children(node);
            format!(
                "{}^{}",
                parts.first().cloned().unwrap_or_default(),
                script(parts.get(1).map(String::as_str).unwrap_or(""))
            )
        }
        MathNodeType::Msub => {
            let parts = linearize_children(node);
            format!(
                "{}_{}",
                parts.first().cloned().unwrap_or_default(),
                script(parts.get(1).map(String::as_str).unwrap_or(""))
            )
        }
        MathNodeType::Msubsup => {
            let parts = linearize_children(node);
            format!(
                "{}_{}^{}",
                parts.first().cloned().unwrap_or_default(),
                script(parts.get(1).map(String::as_str).unwrap_or("")),
                script(parts.get(2).map(String::as_str).unwrap_or(""))
            )
        }
        MathNodeType::Msqrt => format!("√({})", join_children(node)),
        MathNodeType::Mroot => {
            let parts = linearize_children(node);
            format!(
                "√[{}]({})",
                parts.get(1).cloned().unwrap_or_default(),
                parts.first().cloned().unwrap_or_default()
            )
        }
        MathNodeType::Munder | MathNodeType::Mover => {
            let parts = linearize_children(node);
            let base = parts.first().cloned().unwrap_or_default();
            let mark = parts.get(1).cloned().unwrap_or_default();
            let accent = mark.chars().count() == 1 && mark.chars().all(|ch| !ch.is_alphanumeric());
            if accent {
                // `\hat{x}` → `x^`、`\bar{y}` → `yˉ`。
                format!("{base}{mark}")
            } else {
                format!("{base}_{}", script(&mark))
            }
        }
        MathNodeType::Munderover => {
            let parts = linearize_children(node);
            format!(
                "{}_{}^{}",
                parts.first().cloned().unwrap_or_default(),
                script(parts.get(1).map(String::as_str).unwrap_or("")),
                script(parts.get(2).map(String::as_str).unwrap_or(""))
            )
        }
        MathNodeType::Mtable => linearize_children(node)
            .into_iter()
            .filter(|row| !row.is_empty())
            .collect::<Vec<_>>()
            .join("; "),
        _ => join_children(node),
    }
}

fn linearize_children(node: &MathNode) -> Vec<String> {
    node.children.iter().map(linearize_child).collect()
}

fn linearize_child(child: &MathDomNode) -> String {
    match child {
        MathDomNode::Math(node) => linearize_mathml(node),
        MathDomNode::Text(text) => text.text.trim().to_string(),
        MathDomNode::Space(_) => " ".to_string(),
        MathDomNode::Fragment(fragment) => fragment
            .children
            .iter()
            .map(linearize_child)
            .filter(|piece| !piece.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn join_children(node: &MathNode) -> String {
    linearize_children(node)
        .into_iter()
        .filter(|piece| !piece.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 上下标超过一个字符（或含空白）时用花括号括起来：`c^2` 但 `∑_{i = 1}^{n}`。
fn script(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.chars().count() > 1 || trimmed.chars().any(char::is_whitespace) {
        format!("{{{trimmed}}}")
    } else {
        trimmed.to_string()
    }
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
