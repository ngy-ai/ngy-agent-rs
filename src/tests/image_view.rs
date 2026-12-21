//! 图片查看器（ADR-278）：旋转 / 翻转按 `image_transform.json`（CSS 矩阵语料）
//! 比对像素落点，BGRA 通道交换与工具栏接线扫描。

use std::path::PathBuf;

use image::RgbaImage;
use serde_json::Value;

use crate::pages::code::image_view::{rgba_to_bgra, transform_code_image, transformed_dimensions};

fn fixture() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dao-rs/fixtures/image_transform.json");
    let text = std::fs::read_to_string(&path).expect("image_transform.json");
    serde_json::from_str(&text).expect("fixture is JSON")
}

fn labeled_image() -> RgbaImage {
    let labels = [["A", "B"], ["C", "D"]];
    let mut image = RgbaImage::new(2, 2);
    for (row, line) in labels.iter().enumerate() {
        for (col, label) in line.iter().enumerate() {
            let code = match *label {
                "A" => 1,
                "B" => 2,
                "C" => 3,
                "D" => 4,
                _ => 0,
            };
            image.put_pixel(
                col as u32,
                row as u32,
                image::Rgba([code, row as u8, col as u8, 255]),
            );
        }
    }
    image
}

fn label_grid(image: &RgbaImage) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for row in 0..image.height() {
        let mut line = Vec::new();
        for col in 0..image.width() {
            let code = image.get_pixel(col, row)[0];
            line.push(
                match code {
                    1 => "A",
                    2 => "B",
                    3 => "C",
                    4 => "D",
                    _ => "?",
                }
                .to_string(),
            );
        }
        out.push(line);
    }
    out
}

#[test]
fn rotate_and_flip_land_pixels_where_css_puts_them() {
    let fixture = fixture();
    let source = labeled_image();
    for case in fixture["transforms"].as_array().unwrap() {
        let rotation = case["rotation"].as_u64().unwrap() as u16;
        let flip_x = case["flipX"].as_bool().unwrap();
        let flip_y = case["flipY"].as_bool().unwrap();
        let expected: Vec<Vec<String>> = case["grid"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                row.as_array()
                    .unwrap()
                    .iter()
                    .map(|cell| cell.as_str().unwrap().to_string())
                    .collect()
            })
            .collect();
        let got = transform_code_image(&source, rotation, flip_x, flip_y);
        assert_eq!(
            label_grid(&got),
            expected,
            "rotation={rotation} flipX={flip_x} flipY={flip_y}"
        );
    }
    for case in fixture["dimensions"].as_array().unwrap() {
        let width = case["width"].as_u64().unwrap() as u32;
        let height = case["height"].as_u64().unwrap() as u32;
        let rotation = case["rotation"].as_u64().unwrap() as u16;
        let expected = case["expected"].as_array().unwrap();
        assert_eq!(
            transformed_dimensions(width, height, rotation),
            (
                expected[0].as_u64().unwrap() as u32,
                expected[1].as_u64().unwrap() as u32
            )
        );
    }
}

#[test]
fn render_image_swaps_red_and_blue_to_bgra() {
    let mut image = RgbaImage::new(1, 1);
    image.put_pixel(0, 0, image::Rgba([10, 20, 30, 40]));
    rgba_to_bgra(&mut image);
    assert_eq!(image.get_pixel(0, 0).0, [30, 20, 10, 40]);
}

#[test]
fn image_toolbar_is_wired_into_the_image_tab_lifecycle() {
    let preview = include_str!("../pages/code/preview.rs");
    for needle in [
        "code-image-toolbar",
        "code-image-fit",
        "code-image-actual",
        "code-image-rotate-left",
        "code-image-rotate-right",
        "code-image-flip-h",
        "code-image-flip-v",
        "code-image-info",
        "code-image-delete",
        "codeMediaFit",
        "codeMediaActual",
        "codeMediaRotateLeft",
        "codeMediaRotateRight",
        "codeMediaFlipHorizontal",
        "codeMediaFlipVertical",
        "codeMediaInfo",
        "codeMediaDelete",
        "ObjectFit::Contain",
        "overflow_scroll",
    ] {
        assert!(preview.contains(needle), "preview missing {needle}");
    }
    let control = include_str!("../pages/code/media_control.rs");
    assert!(control.contains("self.start_code_image_session(&path, cx);"));
    assert!(control.contains("self.stop_code_image_session();"));
    let view = include_str!("../pages/code/image_view.rs");
    for needle in [
        "rotate_code_image",
        "flip_code_image",
        "set_code_image_fit",
        "toggle_code_image_info",
        "delete_code_image",
        "delete_pending",
        "transform_code_image",
    ] {
        assert!(view.contains(needle), "image_view missing {needle}");
    }
}
