//! Every icon the window names must be loadable from the asset source the
//! window registers (ADR-098).
//!
//! `IconName` carries the whole Lucide catalog (1830 icons), but the registered
//! source embeds only what it lists; a name outside that list compiles, its
//! `path()` returns a string, and the button draws blank with only a debug log
//! line. That is how `Sparkles` and `SendHorizontal` went missing (ADR-064 was
//! the same failure with `Languages`). This scan turns a blank button into a
//! red test.

use crate::assets::AppAssets;
use gpui_kit::AssetSource as _;
use gpui_kit::assets::IconName;

/// Every `IconName::Variant` the non-test sources name, with its file and line.
fn icons_named_in_source() -> Vec<(&'static str, usize, String)> {
    let needle = concat!("Icon", "Name::");
    let mut found = Vec::new();
    for (file, text) in crate::tests::source::FILES {
        for (index, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let mut from = 0;
            while let Some(at) = code[from..].find(needle) {
                let start = from + at + needle.len();
                let name: String = code[start..]
                    .chars()
                    .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect();
                if !name.is_empty() {
                    found.push((file, index + 1, name));
                }
                from = start;
            }
        }
    }
    found
}

#[test]
fn every_named_icon_is_in_the_asset_source() {
    let assets = AppAssets;
    let named = icons_named_in_source();
    for (file, line, name) in &named {
        let icon = IconName::ALL
            .iter()
            .copied()
            .find(|candidate| format!("{candidate:?}") == *name)
            .unwrap_or_else(|| panic!("{file}:{line}: IconName::{name} is not a bundled icon"));
        let path = icon.path();
        let loaded = assets.load(&path).unwrap_or_else(|error| {
            panic!("{file}:{line}: IconName::{name} ({path}) is not in the asset source: {error}")
        });
        assert!(
            matches!(&loaded, Some(bytes) if !bytes.is_empty()),
            "{file}:{line}: IconName::{name} ({path}) loaded empty"
        );
    }
    assert!(
        named.len() >= 10,
        "the scanner lost its bearings: only {} icons found",
        named.len()
    );
    // Pin the two icons that were missing: if someone drops the extra source,
    // the scan above catches it only if a page still names them; this line
    // states the reason the composition exists at all.
    for icon in [IconName::Sparkles, IconName::SendHorizontal] {
        let path = icon.path();
        assert!(
            assets
                .load(&path)
                .is_ok_and(|bytes| bytes.is_some_and(|b| !b.is_empty())),
            "{icon:?} ({path}) must load from the registered asset source"
        );
    }
    // And pin that `main` registers this source rather than the bare default
    // bundle: testing `AppAssets` directly would stay green while the window
    // went back to drawing blank icons.
    let main = crate::tests::source::FILES
        .iter()
        .find(|(file, _)| *file == "main.rs")
        .map(|(_, text)| *text)
        .expect("main.rs is in the source list");
    assert!(
        main.contains(".with_assets(assets::AppAssets)"),
        "main.rs must register assets::AppAssets"
    );
}
