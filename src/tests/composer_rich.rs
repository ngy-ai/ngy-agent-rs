//! 富输入区的纯语义：触发词、行范围、候选排序、发送前展开与图片落盘。

use crate::pages::tasks::composer_rich::{
    ComposerMentionItem, ComposerMentionKind, ComposerSpan, ComposerToken, compose_composer_prompt,
    composer_file_item, composer_token_opens_file, composer_trigger_at, file_token_label,
    filter_composer_files, filter_composer_skills, is_image_path, save_pasted_image_in,
    split_file_range,
};
use crate::pages::tasks::composer_rich_ui::composer_token_chip_cursor;
use crate::*;

#[test]
fn the_trigger_is_the_nearest_mention_in_the_current_line() {
    let text = "请看 @src/main.rs 和 /demo";
    let trigger = composer_trigger_at(text, text.len()).expect("slash trigger");
    assert_eq!(trigger.kind, ComposerMentionKind::Skill);
    assert_eq!(trigger.query, "demo");
    assert_eq!(&text[trigger.start..], "/demo");

    let text = "请看 @src/ma";
    let trigger = composer_trigger_at(text, text.len()).expect("file trigger");
    assert_eq!(trigger.kind, ComposerMentionKind::File);
    assert_eq!(trigger.query, "src/ma");
    assert_eq!(&text[trigger.start..], "@src/ma");

    // 光标停在行中间时只看光标之前。
    let text = "看 @src/main.rs 再问";
    let cursor = text.find(" 再问").unwrap();
    let trigger = composer_trigger_at(text, cursor).expect("mid-line trigger");
    assert_eq!(trigger.query, "src/main.rs");
}

#[test]
fn ordinary_dates_emails_and_paths_do_not_open_a_picker() {
    assert!(composer_trigger_at("12/17 今天", 5).is_none());
    assert!(composer_trigger_at("a@b.com", 7).is_none());
    assert!(composer_trigger_at("/not a skill name", 16).is_none());
    assert!(composer_trigger_at("first line\nsecond", 18).is_none());
    // 新的一行行首仍然可以触发技能。
    let text = "first\n/ski";
    let trigger = composer_trigger_at(text, text.len()).expect("line-start skill");
    assert_eq!(trigger.kind, ComposerMentionKind::Skill);
    assert_eq!(trigger.query, "ski");
}

#[test]
fn a_file_query_can_carry_an_inclusive_line_range() {
    assert_eq!(
        split_file_range("src/a.rs:12"),
        ("src/a.rs".to_string(), Some((12, 12)))
    );
    assert_eq!(
        split_file_range("src/a.rs:12-20"),
        ("src/a.rs".to_string(), Some((12, 20)))
    );
    assert_eq!(
        split_file_range("src/a.rs:20-12"),
        ("src/a.rs".to_string(), Some((12, 20)))
    );
    assert_eq!(
        split_file_range("C:\\work\\a.rs"),
        ("C:\\work\\a.rs".to_string(), None)
    );
    assert_eq!(
        split_file_range("src/a.rs:12-x"),
        ("src/a.rs:12-x".to_string(), None)
    );
}

#[test]
fn file_candidates_prefer_the_name_then_the_shallower_path() {
    let files = vec![
        "crates/agent-rs/src/main_helper.rs".to_string(),
        "src/main.rs".to_string(),
        "src/domain.rs".to_string(),
        "docs/README.md".to_string(),
    ];
    let found = filter_composer_files(&files, "main", 3);
    assert_eq!(found[0], "src/main.rs");
    assert_eq!(found[1], "crates/agent-rs/src/main_helper.rs");
    assert_eq!(found.len(), 3);
    assert_eq!(
        filter_composer_files(&files, "readme", 3),
        vec!["docs/README.md".to_string()]
    );
    assert!(filter_composer_files(&files, "zzz", 3).is_empty());
    assert_eq!(filter_composer_files(&files, "", 2).len(), 2);
}

fn skill(name: &str, display: &str, description: &str) -> Skill {
    Skill {
        name: name.to_string(),
        display_name: display.to_string(),
        description: description.to_string(),
        path: format!("E:/skills/{name}"),
        root: "E:/skills".to_string(),
    }
}

#[test]
fn skill_candidates_match_name_display_and_description() {
    let skills = vec![
        skill("review", "代码审查", "review a diff"),
        skill("debug", "调试", "find the root cause"),
    ];
    let found = filter_composer_skills(&skills, "审查", 10);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "review");
    assert_eq!(filter_composer_skills(&skills, "root", 10).len(), 1);
    assert_eq!(filter_composer_skills(&skills, "", 1).len(), 1);
}

#[test]
fn the_prompt_keeps_file_references_compact_and_expands_skills() {
    let text = "看 @src/a.rs:2-4 然后 /demo";
    let start = text.find("@src").unwrap();
    let skill_start = text.find("/demo").unwrap();
    let spans = vec![
        ComposerSpan {
            range: start..start + "@src/a.rs:2-4".len(),
            id: "file:src/a.rs#2-4".to_string(),
        },
        ComposerSpan {
            range: skill_start..skill_start + "/demo".len(),
            id: "skill:E:/skills/demo".to_string(),
        },
    ];
    let tokens = HashMap::from([
        (
            "file:src/a.rs#2-4".to_string(),
            ComposerToken::File {
                display: "src/a.rs".to_string(),
                path: PathBuf::from("src/a.rs"),
                from: 2,
                to: 4,
            },
        ),
        (
            "skill:E:/skills/demo".to_string(),
            ComposerToken::Skill {
                label: "演示".to_string(),
                description: "把手上的事演示一遍".to_string(),
            },
        ),
    ]);
    let (prompt, images) = compose_composer_prompt(text, &spans, &tokens, Lang::ZhCn);
    assert_eq!(images, Vec::<String>::new());
    assert!(prompt.starts_with("看 @src/a.rs:2-4 然后 使用技能 演示：把手上的事演示一遍"));
    assert!(prompt.contains("Referenced files (read them with read_file"));
    assert!(prompt.contains("- src/a.rs:2-4"));
    // 整段正文不进提示词：8000 字符上限下，路径清单才是可用形态。
    assert!(!prompt.contains("fn main"));
}

#[test]
fn image_tokens_collect_the_absolute_paths_for_the_model_message() {
    let text = "看 @shot.png";
    let start = text.find("@shot").unwrap();
    let path = PathBuf::from("C:/users/me/attachments/shot.png");
    let spans = vec![ComposerSpan {
        range: start..text.len(),
        id: "image:C:/users/me/attachments/shot.png".to_string(),
    }];
    let tokens = HashMap::from([(
        "image:C:/users/me/attachments/shot.png".to_string(),
        ComposerToken::Image {
            path: path.clone(),
            display: "shot.png".to_string(),
        },
    )]);
    let (prompt, images) = compose_composer_prompt(text, &spans, &tokens, Lang::En);
    assert_eq!(images, vec![path.to_string_lossy().to_string()]);
    assert!(prompt.contains("Attached images"));
    assert!(prompt.contains("shot.png"));
}

#[test]
fn a_pasted_image_is_written_under_the_attachments_folder() {
    let dir = std::env::temp_dir().join(format!(
        "ngy-composer-image-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = save_pasted_image_in(&dir, b"\x89PNG\r\n\x1a\n", "PNG").expect("save image");
    assert_eq!(
        path.extension().and_then(|value| value.to_str()),
        Some("png")
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG\r\n\x1a\n");
    assert!(is_image_path(&path));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_chip_label_shows_the_name_and_the_range_not_the_folder() {
    assert_eq!(file_token_label("src/a.rs", 0, 0), "a.rs");
    assert_eq!(file_token_label("src/a.rs", 2, 2), "a.rs:2");
    assert_eq!(file_token_label("src/a.rs", 2, 9), "a.rs:2-9");
}

#[test]
fn the_explorer_menu_and_the_at_picker_build_the_same_file_chip() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let absolute = root.join("AGENTS.md");
    let item = composer_file_item(Some(root), &absolute);
    match &item {
        ComposerMentionItem::File {
            display,
            path,
            from,
            to,
        } => {
            assert_eq!(display, "AGENTS.md");
            assert_eq!(path, &absolute);
            assert_eq!((*from, *to), (0, 0));
        }
        ComposerMentionItem::Skill(_) => panic!("expected a file mention"),
    }
    assert_eq!(item.label(), "AGENTS.md");
    assert_eq!(item.token_text(), "@AGENTS.md");

    // 工作区外的文件仍是正斜杠绝对路径，和回形针 / 粘贴得到同一形态。
    let outside = std::env::temp_dir().join("ngy-composer-outside.png");
    let outside_item = composer_file_item(Some(root), &outside);
    let display = match outside_item {
        ComposerMentionItem::File { display, .. } => display,
        ComposerMentionItem::Skill(_) => panic!("expected a file mention"),
    };
    assert!(!display.contains('\\'), "{display}");
    assert!(display.ends_with("ngy-composer-outside.png"), "{display}");
}

#[test]
fn explorer_menu_adds_the_file_and_a_chip_click_opens_it() {
    let explorer_menu = include_str!("../pages/code/explorer_menu.rs");
    assert!(
        explorer_menu.contains("codeMenuAddToComposer"),
        "资源管理器文件右键菜单要有「添加到当前对话框」"
    );
    assert!(
        explorer_menu.contains("add_code_file_to_composer"),
        "菜单项要走和 @ 相同的 chip 插入路径"
    );
    let composer = include_str!("../pages/tasks/composer.rs");
    assert!(
        composer.contains(".on_token_click("),
        "输入框的 chip 要接点击事件"
    );
    let rich = include_str!("../pages/tasks/composer_rich_ui.rs");
    assert!(rich.contains("open_composer_token"));
    assert!(rich.contains("open_code_file"));
    assert!(rich.contains("request_open_outside_files"));
}

#[test]
fn only_file_and_image_chips_promise_a_click_with_the_hand_cursor() {
    use gpui_kit::CursorStyle;
    use gpui_kit::component::input::InputToken;

    assert!(composer_token_opens_file("file:.python-version#0-0"));
    assert!(composer_token_opens_file("image:C:/tmp/shot.png"));
    assert!(!composer_token_opens_file("skill:E:/skills/demo"));

    let mut file = composer_token_chip_cursor(
        InputToken::label(".python-version"),
        "file:.python-version#0-0",
    );
    assert_eq!(file.style().mouse_cursor, Some(CursorStyle::PointingHand));
    let mut image =
        composer_token_chip_cursor(InputToken::label("shot.png"), "image:C:/tmp/shot.png");
    assert_eq!(image.style().mouse_cursor, Some(CursorStyle::PointingHand));
    let mut skill = composer_token_chip_cursor(InputToken::label("demo"), "skill:E:/skills/demo");
    assert_eq!(skill.style().mouse_cursor, None);

    let rich = include_str!("../pages/tasks/composer_rich_ui.rs");
    assert!(
        rich.contains("composer_token_chip_cursor(InputToken::new(context).icon(icon), id)"),
        "composer_token_chip 必须挂上悬停手型"
    );
}

#[test]
fn the_add_to_composer_menu_label_exists_in_every_language() {
    use crate::i18n::{self, Lang};
    for lang in [
        Lang::En,
        Lang::ZhCn,
        Lang::ZhTw,
        Lang::Fr,
        Lang::De,
        Lang::Ru,
    ] {
        assert!(
            i18n::has_key(lang, "codeMenuAddToComposer"),
            "{lang:?} 缺 codeMenuAddToComposer"
        );
    }
}

#[test]
fn the_attach_button_spawns_the_picker_and_draws_a_plus() {
    let rich = include_str!("../pages/tasks/composer_rich_ui.rs");
    let attach = rich
        .split("fn attach_button")
        .nth(1)
        .and_then(|rest| rest.split("fn attach_composer_path").next())
        .expect("attach_button source");
    assert!(
        attach.contains("IconName::Plus") && !attach.contains("IconName::Paperclip"),
        "附件按钮要改成加号图标（ADR-306）"
    );
    let click = attach
        .split(".on_click(")
        .nth(1)
        .expect("attach button on_click");
    let owner = click
        .find("owner_hwnd(window)")
        .expect("附件按钮要在点击回调里先取好窗口 owner（ADR-173）");
    let spawn = click
        .find(".spawn(")
        .expect("附件按钮必须在前台任务里开原生对话框（ADR-167 / ADR-306）");
    let picker = click
        .find("pick_attachment(owner)")
        .expect("附件按钮要把窗口 owner 交给原生选择器（ADR-173）");
    assert!(
        owner < spawn && spawn < picker,
        "pick_attachment 必须在 spawn 的异步闭包里，不能在 on_click 借用期内直接阻塞"
    );
}
