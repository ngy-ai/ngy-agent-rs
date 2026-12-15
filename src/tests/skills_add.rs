//! The skills page's local rules that no fixture can hold: what 添加 / 移除 /
//! 设为默认 do to the root list, the Agent brief handed to the composer, and
//! that the add-skill dialog's labels exist in every language.

use crate::pages::skills_add::{composer_with_prompt, skill_agent_prompt};
use crate::*;

fn roots(entries: &[(&str, bool)]) -> Vec<skill_rs::SkillRoot> {
    entries
        .iter()
        .map(|(path, is_default)| skill_rs::SkillRoot {
            path: path.to_string(),
            is_default: *is_default,
        })
        .collect()
}

#[test]
fn adding_a_root_trims_and_refuses_a_case_insensitive_duplicate() {
    let current = roots(&[("E:/skills", true)]);
    // Blank input is a silent no-op, like the source's `if (!path) return`.
    assert_eq!(added_skill_root(&current, "   "), Ok(None));
    // The source compares `root.path.toLowerCase() === path.toLowerCase()`.
    assert_eq!(
        added_skill_root(&current, "  e:/SKILLS  "),
        Err(SkillRootAddError::Duplicate)
    );
    let next = added_skill_root(&current, "  E:/other  ")
        .expect("not duplicate")
        .expect("not blank");
    assert_eq!(
        next,
        roots(&[("E:/skills", true), ("E:/other", false)])
    );
    // The very first root becomes the default.
    let first = added_skill_root(&[], "E:/skills")
        .expect("not duplicate")
        .expect("not blank");
    assert_eq!(first, roots(&[("E:/skills", true)]));
    // The schema's 1024-character cap is refused before writing.
    let too_long = "a".repeat(dao_rs::MAX_SKILL_ROOT_CHARS + 1);
    assert_eq!(
        added_skill_root(&current, &too_long),
        Err(SkillRootAddError::TooLong)
    );
    let at_limit = "a".repeat(dao_rs::MAX_SKILL_ROOT_CHARS);
    assert!(added_skill_root(&current, &at_limit).is_ok());
}

#[test]
fn removing_a_root_keeps_the_last_one_and_promotes_the_first_survivor() {
    let current = roots(&[("E:/a", true), ("E:/b", false), ("E:/c", false)]);
    // Removing the default hands the flag to the first remaining root.
    assert_eq!(
        removed_skill_root(&current, 0),
        Some(roots(&[("E:/b", true), ("E:/c", false)]))
    );
    // Removing another root leaves the default where it was.
    assert_eq!(
        removed_skill_root(&current, 1),
        Some(roots(&[("E:/a", true), ("E:/c", false)]))
    );
    // The source disables 移除 while one root remains; the list never goes empty.
    let single = roots(&[("E:/a", true)]);
    assert_eq!(removed_skill_root(&single, 0), None);
    assert_eq!(removed_skill_root(&current, 99), None);
}

#[test]
fn setting_the_default_leaves_exactly_one_flag() {
    let current = roots(&[("E:/a", true), ("E:/b", false), ("E:/c", false)]);
    assert_eq!(
        default_skill_root(&current, 2),
        roots(&[("E:/a", false), ("E:/b", false), ("E:/c", true)])
    );
}

#[test]
fn the_agent_brief_replaces_the_placeholder_and_appends_to_the_draft() {
    let template = tr(Lang::ZhCn, "skillAddAgentPrompt");
    assert!(template.contains("{brief}"));
    let prompt = skill_agent_prompt(template, "把周报整理成技能");
    assert!(!prompt.contains("{brief}"));
    assert!(prompt.contains("把周报整理成技能"));
    // TaskComposer.jsx: `current.text ? `${current.text}\n\n${text}` : text`.
    assert_eq!(composer_with_prompt("", "BRIEF"), "BRIEF");
    assert_eq!(composer_with_prompt("draft", "BRIEF"), "draft\n\nBRIEF");
    // An existing whitespace-only draft is still truthy in the source.
    assert_eq!(composer_with_prompt("  ", "BRIEF"), "  \n\nBRIEF");
}

#[test]
fn every_add_skill_label_exists_in_all_six_languages() {
    // The choose step picks its keys through a table, so the literal-key scan
    // cannot see them; these are the dialog's whole vocabulary.
    let keys = [
        "skillAdd",
        "skillAddSubtitle",
        "dialogClose",
        "skillAddBusy",
        "skillAddAgentTitle",
        "skillAddAgentDesc",
        "skillAddLocalTitle",
        "skillAddLocalDesc",
        "skillAddGithubTitle",
        "skillAddGithubDesc",
        "skillAddBack",
        "skillAddAgentPlaceholder",
        "skillAddAgentSend",
        "skillAddAgentPrompt",
        "skillAddLocalHint",
        "skillAddPickZip",
        "skillAddPickFolder",
        "skillAddNoTextFiles",
        "skillAddGithubPlaceholder",
        "skillAddGithubHint",
        "skillAddGithubImport",
        "skillRootTitle",
        "skillRootsHint",
        "skillRootPlaceholder",
        "skillRootAdd",
        "skillRootDefault",
        "skillRootSetDefault",
        "skillRootRemove",
        "skillRootDuplicate",
        "skillListRefresh",
        "skillListDescription",
        "skillSearchPlaceholder",
        "modelDelete",
        "guiSkillRootsEmpty",
        "guiSkillRootMaxChars",
    ];
    for lang in i18n::LOCALES {
        for key in keys {
            assert!(
                i18n::has_key(lang, key),
                "{key} is missing from {}",
                lang.code()
            );
        }
    }
}
