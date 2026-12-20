//! 图片页签的查看器状态与变换（ADR-278），对应源 `ImagePreview.jsx`：
//! 适应窗口 / 1:1、左转 / 右转 90°、水平 / 垂直翻转、详细信息与删除。
//!
//! 变换只在内存里做，不改写磁盘文件。未旋转 / 翻转时仍交给 GPUI 的
//! `img(path)` 渲染（保留 GIF 动画与 EXIF 方向）；一旦有旋转或翻转，就在后台
//! 用 `image` 解码、按 CSS `rotate(θ) scale(sx, sy)` 的先后顺序（先翻转后旋转）
//! 变换像素，再作为 `RenderImage` 绘制。

use std::sync::Arc;

use gpui_kit::RenderImage;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder as _, RgbaImage};

use crate::*;

/// 当前活动图片页签的查看状态。切走页签即丢弃（源组件卸载后状态重置）。
pub(crate) struct CodeImageView {
    pub(crate) path: String,
    pub(crate) fit: bool,
    pub(crate) rotation: u16,
    pub(crate) flip_x: bool,
    pub(crate) flip_y: bool,
    pub(crate) info_open: bool,
    pub(crate) generation: u64,
    pub(crate) transform_serial: u64,
    pub(crate) busy: bool,
    /// 解码后的原图（RGBA），第一次需要变换时才解码；后续旋转 / 翻转复用它。
    pub(crate) original: Option<Arc<RgbaImage>>,
    /// 变换后的当前画面（仅旋转 / 翻转非恒等时存在）。
    pub(crate) image: Option<Arc<RenderImage>>,
    /// 原图尺寸（已按 EXIF 方向校正）。
    pub(crate) natural: Option<(u32, u32)>,
    /// 当前变换后的尺寸（90° / 270° 时宽高互换）。
    pub(crate) display_size: Option<(u32, u32)>,
    pub(crate) error: Option<String>,
}

impl CodeImageView {
    pub(crate) fn new(path: &str, generation: u64) -> Self {
        Self {
            path: path.to_string(),
            fit: true,
            rotation: 0,
            flip_x: false,
            flip_y: false,
            info_open: false,
            generation,
            transform_serial: 0,
            busy: false,
            original: None,
            image: None,
            natural: None,
            display_size: None,
            error: None,
        }
    }

    pub(crate) fn needs_transform(&self) -> bool {
        self.rotation % 360 != 0 || self.flip_x || self.flip_y
    }
}

/// 旋转后的宽高：90° / 270° 互换。
pub(crate) fn transformed_dimensions(width: u32, height: u32, rotation: u16) -> (u32, u32) {
    if rotation % 180 == 90 {
        (height, width)
    } else {
        (width, height)
    }
}

/// 按源 CSS `rotate(θdeg) scale(sx, sy)` 的矩阵顺序变换像素：先翻转，再顺时针
/// 旋转（CSS 的正角度在屏幕坐标里是顺时针）。
pub(crate) fn transform_code_image(
    source: &RgbaImage,
    rotation: u16,
    flip_x: bool,
    flip_y: bool,
) -> RgbaImage {
    let mut out = source.clone();
    if flip_x {
        out = image::imageops::flip_horizontal(&out);
    }
    if flip_y {
        out = image::imageops::flip_vertical(&out);
    }
    match rotation % 360 {
        90 => image::imageops::rotate90(&out),
        180 => image::imageops::rotate180(&out),
        270 => image::imageops::rotate270(&out),
        _ => out,
    }
}

/// `RenderImage` 按 BGRA 上传（与 gpui-pre 解码静态图片后的格式一致）。
pub(crate) fn rgba_to_bgra(image: &mut RgbaImage) {
    for pixel in image.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}

pub(crate) fn code_image_render_image(mut image: RgbaImage) -> Arc<RenderImage> {
    rgba_to_bgra(&mut image);
    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}

fn decode_code_image(path: &Path) -> Result<RgbaImage, String> {
    let reader = image::ImageReader::open(path)
        .map_err(|error| error.to_string())?
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    let orientation = decoder
        .orientation()
        .map_err(|error| error.to_string())?;
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    decoded.apply_orientation(orientation);
    Ok(decoded.to_rgba8())
}

/// 读图片头拿尺寸（不整张解码），按 EXIF 方向校正宽高。
pub(crate) fn code_image_dimensions(path: &Path) -> Result<(u32, u32), String> {
    let reader = image::ImageReader::open(path)
        .map_err(|error| error.to_string())?
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions();
    let orientation = decoder
        .orientation()
        .map_err(|error| error.to_string())?;
    let swapped = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    Ok(if swapped {
        (height, width)
    } else {
        (width, height)
    })
}

impl Shell {
    pub(crate) fn start_code_image_session(&mut self, path: &str, cx: &mut Context<Self>) {
        if self
            .code
            .image
            .as_ref()
            .is_some_and(|view| view.path == path)
        {
            return;
        }
        self.stop_code_image_session();
        let Some(absolute) = self.code_media_abs_path(path) else {
            return;
        };
        self.code.image_generation = self.code.image_generation.wrapping_add(1);
        let generation = self.code.image_generation;
        self.code.image = Some(CodeImageView::new(path, generation));
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { code_image_dimensions(&absolute) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(view) = this.code.image.as_mut() else {
                    return;
                };
                if view.generation != generation {
                    return;
                }
                match result {
                    Ok((width, height)) => {
                        view.natural = Some((width, height));
                        view.display_size =
                            Some(transformed_dimensions(width, height, view.rotation));
                    }
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn stop_code_image_session(&mut self) {
        self.code.image = None;
    }

    pub(crate) fn set_code_image_fit(&mut self, fit: bool, cx: &mut Context<Self>) {
        if let Some(view) = self.code.image.as_mut() {
            view.fit = fit;
            cx.notify();
        }
    }

    pub(crate) fn toggle_code_image_info(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.code.image.as_mut() {
            view.info_open = !view.info_open;
            cx.notify();
        }
    }

    pub(crate) fn rotate_code_image(&mut self, clockwise: bool, cx: &mut Context<Self>) {
        let Some(view) = self.code.image.as_mut() else {
            return;
        };
        view.rotation = if clockwise {
            (view.rotation + 90) % 360
        } else {
            (view.rotation + 270) % 360
        };
        self.refresh_code_image_transform(cx);
    }

    pub(crate) fn flip_code_image(&mut self, horizontal: bool, cx: &mut Context<Self>) {
        let Some(view) = self.code.image.as_mut() else {
            return;
        };
        if horizontal {
            view.flip_x = !view.flip_x;
        } else {
            view.flip_y = !view.flip_y;
        }
        self.refresh_code_image_transform(cx);
    }

    pub(crate) fn delete_code_image(&mut self, path: &str, cx: &mut Context<Self>) {
        self.code.delete_pending = Some(path.to_string());
        cx.notify();
    }

    /// 旋转 / 翻转变化后重算画面：回到恒等变换时丢弃 `RenderImage`（重新交给
    /// `img(path)`，保留 GIF 动画）；已有原图就只重算像素，否则在后台解码一次。
    pub(crate) fn refresh_code_image_transform(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.code.image.as_ref().map(|view| view.path.clone()) else {
            return;
        };
        let absolute = self.code_media_abs_path(&path);
        let Some(view) = self.code.image.as_mut() else {
            return;
        };
        view.transform_serial = view.transform_serial.wrapping_add(1);
        let serial = view.transform_serial;
        let generation = view.generation;
        if !view.needs_transform() {
            view.image = None;
            view.busy = false;
            if let (Some((width, height)), Some(rotation)) =
                (view.natural, Some(view.rotation))
            {
                view.display_size = Some(transformed_dimensions(width, height, rotation));
            }
            cx.notify();
            return;
        }
        view.busy = true;
        let rotation = view.rotation % 360;
        let flip_x = view.flip_x;
        let flip_y = view.flip_y;
        if let Some(original) = view.original.clone() {
            cx.spawn(async move |this, cx| {
                let transformed = cx
                    .background_executor()
                    .spawn(async move {
                        transform_code_image(&original, rotation, flip_x, flip_y)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let Some(view) = this.code.image.as_mut() else {
                        return;
                    };
                    if view.generation != generation || view.transform_serial != serial {
                        return;
                    }
                    let (width, height) = transformed.dimensions();
                    view.display_size = Some((width, height));
                    view.image = Some(code_image_render_image(transformed));
                    view.error = None;
                    view.busy = false;
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
            return;
        }
        let Some(absolute) = absolute else {
            view.busy = false;
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let original = decode_code_image(&absolute)?;
                    let transformed = transform_code_image(&original, rotation, flip_x, flip_y);
                    Ok::<_, String>((original, transformed))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(view) = this.code.image.as_mut() else {
                    return;
                };
                if view.generation != generation || view.transform_serial != serial {
                    return;
                }
                match result {
                    Ok((original, transformed)) => {
                        let (width, height) = transformed.dimensions();
                        view.original = Some(Arc::new(original));
                        view.display_size = Some((width, height));
                        view.image = Some(code_image_render_image(transformed));
                        view.error = None;
                    }
                    Err(error) => view.error = Some(error),
                }
                view.busy = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
