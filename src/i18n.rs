//! 六种语言的界面文案（ADR-061）。
//!
//! 语言包不是新写的：`locales/*.json` 是从原 Web 端 `web-admin/src/locales/` 原样搬过来
//! 的六份（951 个键 × 6 种语言），译文与源项目逐字相同——同一个键在窗口里和网页里说的
//! 是同一句话，改动也只改一处。
//!
//! 只在每份末尾补了 `gui*` 键：窗口独有的几行字（页脚、页面副标题、侧栏按钮、
//! 各语言对其它语言名称的叫法）在原包里没有对应项。原包按字母序排，补的这批在末尾，
//! 是为了让「哪些是这台窗口自己加的」一眼看得出来，而不是散在 951 行里。
//!
//! 查表规则和源项目的 `t()` 一样：本语言包 → 英文包 → 键名本身。最后那一档不是兜底
//! 文案，是「看得见的缺翻译」：屏幕上出现 `guiFooBar` 比出现一句语言不对的英文更容易
//! 被发现。

use std::collections::HashMap;
use std::sync::OnceLock;

/// 语言，顺序与 `locales/` 里的六份文件一致（`LOCALES[i]` 对应 `RAW[i]`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    ZhCn,
    ZhTw,
    Fr,
    De,
    Ru,
}

/// 侧栏语言菜单里的顺序：中文在前，因为这台窗口的中文用户最多；其余按字母序。
pub const LOCALES: [Lang; 6] = [
    Lang::ZhCn,
    Lang::ZhTw,
    Lang::En,
    Lang::Fr,
    Lang::De,
    Lang::Ru,
];

/// 六份语言包的原文。`include_str!` 意味着打包时就在二进制里：换语言不读盘、不联网，
/// 也不会「语言包没找到，界面变成键名」。
const RAW: [(&str, &str); 6] = [
    ("en", include_str!("../locales/en.json")),
    ("zh-CN", include_str!("../locales/zh-CN.json")),
    ("zh-TW", include_str!("../locales/zh-TW.json")),
    ("fr", include_str!("../locales/fr.json")),
    ("de", include_str!("../locales/de.json")),
    ("ru", include_str!("../locales/ru.json")),
];

impl Lang {
    /// 落盘、`NGY_LANG` 与 BCP 47 里认的那个标签。
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::Fr => "fr",
            Self::De => "de",
            Self::Ru => "ru",
        }
    }

    /// 菜单里显示的名字用**它自己那种语言**（简体中文 / 繁體中文 / English / …），
    /// 否则一个只读得懂俄语的人面对「Russian」也不知道该点哪个。
    pub fn native(self) -> &'static str {
        tr(self, "languageName")
    }

    /// 用本语言怎么称呼 `target` 那门语言（语言页选项面板下的说明用）。
    pub fn language_name_of(self, target: Lang) -> &'static str {
        let key = match target {
            Lang::ZhCn => "guiLanguageNameZhCn",
            Lang::ZhTw => "guiLanguageNameZhTw",
            Lang::En => "guiLanguageNameEn",
            Lang::Fr => "guiLanguageNameFr",
            Lang::De => "guiLanguageNameDe",
            Lang::Ru => "guiLanguageNameRu",
        };
        tr(self, key)
    }

    /// 语言页选项面板下的说明：把面板这门语言的名字用其它五种语言各写一遍。
    /// 标题已经用本语言写了一次，这里不再重复本语言名，避免「简体中文」出现两遍。
    pub fn other_language_notes(self) -> String {
        LOCALES
            .iter()
            .copied()
            .filter(|other| *other != self)
            .map(|other| other.language_name_of(self))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// 把任意 BCP 47 标签映射到这六档之一，认不出返回 `None`。
    ///
    /// 规则照抄源项目 `resolveLocale`：`zh` 一律给简体，带 Hant 或 TW/HK/MO 给繁体；
    /// `fr-CA` 这种「基础语言够用」的退回基础语言；`ja`、`ko` 这些没包的一律 `None`，
    /// 让调用方决定退回哪一档，而不是在这里猜一个。
    pub fn resolve(tag: &str) -> Option<Self> {
        let lower = tag.trim().to_ascii_lowercase().replace('_', "-");
        if let Some(lang) = LOCALES
            .iter()
            .copied()
            .find(|lang| lang.code().eq_ignore_ascii_case(&lower))
        {
            return Some(lang);
        }
        let mut parts = lower.split('-');
        let language = parts.next().unwrap_or("");
        let subtags: Vec<&str> = parts.collect();
        match language {
            "zh" => {
                if subtags.contains(&"hant") {
                    return Some(Self::ZhTw);
                }
                if subtags.contains(&"hans") {
                    return Some(Self::ZhCn);
                }
                let traditional = subtags
                    .iter()
                    .any(|part| matches!(*part, "tw" | "hk" | "mo"));
                Some(if traditional { Self::ZhTw } else { Self::ZhCn })
            }
            "en" => Some(Self::En),
            "fr" => Some(Self::Fr),
            "de" => Some(Self::De),
            "ru" => Some(Self::Ru),
            _ => None,
        }
    }

    /// 从盘上读回来。认不出的值落到系统语言而不是英文：手改坏的偏好不该顺手把界面
    /// 换成另一种文字，那是两件事。
    pub fn from_saved(text: &str) -> Self {
        Self::resolve(text).unwrap_or_else(from_os)
    }
}

/// `NGY_LANG` 指定这一次跑成哪种语言。它**盖过**盘上记住的选择，与 `NGY_DB` /
/// `NGY_UI` 同一个规矩：环境变量说的是「这一次」，文件说的是「以后默认」。
pub fn forced() -> Option<Lang> {
    std::env::var("NGY_LANG")
        .ok()
        .and_then(|value| Lang::resolve(&value))
}

/// 系统语言：`NGY_LANG` 最高；其次看操作系统的首选 UI 语言（Windows 用
/// `GetUserPreferredUILanguages`，取第一个 BCP 47 标签，等价于 Web 端的
/// `navigator.language`）；平台读不到时再看 `LC_ALL` / `LANG`；最后落到简体中文
/// ——那是这扇窗一直以来的默认（ADR-061、ADR-262）。
///
/// 系统报出的首选语言不在六档内时按源 `resolveLocale(...) || "en"` 回退英文，
/// 而不是继续猜第二语言。语言只在启动时读一次；之后用户手动切换并记进 `ui.json`。
pub fn from_os() -> Lang {
    if let Some(lang) = forced() {
        return lang;
    }
    if let Some(lang) = language_from_os_tags(&os_ui_language_tags()) {
        return lang;
    }
    for name in ["LC_ALL", "LANG"] {
        if let Ok(value) = std::env::var(name)
            && let Some(lang) = Lang::resolve(&value)
        {
            return lang;
        }
    }
    Lang::ZhCn
}

/// 把系统报出的首选 UI 语言列表折成一档。列表为空说明平台没给出答案（调用方
/// 继续走环境变量和默认值）；第一项是用户的首选语言，认不出时回退英文，与源
/// Web 端 `resolveLocale(window.navigator?.language) || "en"` 一致。
fn language_from_os_tags(tags: &[String]) -> Option<Lang> {
    tags.first()
        .map(|tag| Lang::resolve(tag).unwrap_or(Lang::En))
}

/// 操作系统的首选 UI 语言标签，按优先级排列；非 Windows 或 API 失败时为空。
#[cfg(windows)]
fn os_ui_language_tags() -> Vec<String> {
    use windows::Win32::Globalization::{
        GetUserDefaultUILanguage, GetUserPreferredUILanguages, LCIDToLocaleName, MUI_LANGUAGE_NAME,
    };
    use windows::core::PWSTR;

    // GetUserPreferredUILanguages returns a double-NUL-terminated list of BCP 47
    // tags. First call asks for the size; a FALSE return with
    // ERROR_INSUFFICIENT_BUFFER is the normal answer here.
    let mut count: u32 = 0;
    let mut size: u32 = 0;
    let _ = unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size) };
    if size > 0 {
        let mut buffer = vec![0u16; size as usize];
        let mut written = size;
        let ok = unsafe {
            GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut count,
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut written,
            )
        };
        if ok.is_ok() {
            let mut tags = Vec::new();
            let mut start = 0usize;
            for (index, unit) in buffer.iter().enumerate() {
                if *unit != 0 {
                    continue;
                }
                if index > start {
                    tags.push(String::from_utf16_lossy(&buffer[start..index]));
                } else if !tags.is_empty() {
                    break;
                }
                start = index + 1;
            }
            if !tags.is_empty() {
                return tags;
            }
        }
    }

    // Fallback for the rare case where the preferred-language list cannot be
    // read: the user's default UI language LANGID mapped to its BCP 47 name.
    // SORT_DEFAULT is zero, so the LCID is the LANGID in the low word.
    let langid = unsafe { GetUserDefaultUILanguage() };
    if langid != 0 {
        let mut buffer = [0u16; 85];
        let written = unsafe { LCIDToLocaleName(langid as u32, Some(buffer.as_mut_slice()), 0) };
        if written > 0 {
            let length = (written as usize).saturating_sub(1);
            let tag = String::from_utf16_lossy(&buffer[..length]);
            if !tag.is_empty() {
                return vec![tag];
            }
        }
    }
    Vec::new()
}

#[cfg(not(windows))]
fn os_ui_language_tags() -> Vec<String> {
    Vec::new()
}

/// 查一句话。键不存在时依次退回英文包、键名本身（见文件头）。
pub fn tr(lang: Lang, key: &'static str) -> &'static str {
    if let Some(text) = lookup(lang, key) {
        return text;
    }
    if let Some(text) = lookup(Lang::En, key) {
        return text;
    }
    key
}

/// 这个键在这一档里有没有译文。源码扫描测试用它把拼错的键挡在编译之后、上线之前。
#[cfg(test)]
pub fn has_key(lang: Lang, key: &str) -> bool {
    lookup(lang, key).is_some()
}

/// 带占位符的译文：句子里每个 `{}` 按顺序换成实参。
///
/// 为什么不是 `format!`：格式串必须是字面量，而这里的那句是查出来的。为什么不让
/// 调用点自己拼 `format!("{} · {}", tr(..), path)`：语序不是每种语言都一样
/// （俄语的「备份到 X」和中文的顺序就不同），能整句换的必须整句换。
/// 实参比 `{}` 少时多出来的占位符原样留着——宁可让人看见一个 `{}`，也不要把
/// 半句话悄悄吞掉。
pub fn trf(lang: Lang, key: &'static str, args: &[&str]) -> String {
    let text = tr(lang, key);
    if !text.contains("{}") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    let mut args = args.iter();
    while let Some(at) = rest.find("{}") {
        out.push_str(&rest[..at]);
        match args.next() {
            Some(arg) => out.push_str(arg),
            None => out.push_str("{}"),
        }
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out
}

fn lookup(lang: Lang, key: &str) -> Option<&'static str> {
    bundles()[index_of(lang)].get(key).map(String::as_str)
}

/// 语言在 `RAW` / 语言包数组里的位置。
fn index_of(lang: Lang) -> usize {
    match lang {
        Lang::En => 0,
        Lang::ZhCn => 1,
        Lang::ZhTw => 2,
        Lang::Fr => 3,
        Lang::De => 4,
        Lang::Ru => 5,
    }
}

/// 六份语言包，第一次查表时解析一次。
///
/// 解析失败直接 panic：这六份是 `include_str!` 编译进来的，解析不了是构建期的错，
/// 不是运行期的意外。悄悄变成空表的话，界面会整片退回英文，而且没有任何提示。
fn bundles() -> &'static [HashMap<String, String>; 6] {
    static BUNDLES: OnceLock<[HashMap<String, String>; 6]> = OnceLock::new();
    BUNDLES.get_or_init(|| {
        RAW.map(|(code, json)| {
            serde_json::from_str(json)
                .unwrap_or_else(|error| panic!("locales/{code}.json 解析失败：{error}"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 六份包必须是同一套键。少一个键不会编译错（`tr` 会退回英文），只会在某个语言的
    /// 界面上突然冒出一行英文——所以在这里先红。
    #[test]
    fn every_bundle_carries_the_same_keys() {
        let english: Vec<&String> = {
            let mut keys: Vec<&String> = bundles()[0].keys().collect();
            keys.sort();
            keys
        };
        for lang in LOCALES {
            if lang == Lang::En {
                continue;
            }
            let mut keys: Vec<&String> = bundles()[index_of(lang)].keys().collect();
            keys.sort();
            assert_eq!(keys, english, "{} 的键和英文包不一致", lang.code());
        }
    }

    /// 窗口自己加的那批键，每一档都得有，而且不能是「抄了隔壁语言」的同义词。
    #[test]
    fn the_gui_only_keys_are_translated_everywhere() {
        const GUI_KEYS: [&str; 51] = [
            "guiLanguageNameZhCn",
            "guiLanguageNameZhTw",
            "guiLanguageNameEn",
            "guiLanguageNameFr",
            "guiLanguageNameDe",
            "guiLanguageNameRu",
            "guiLocalRun",
            "guiFollowSystem",
            "guiAppearance",
            "guiAppearanceAndLanguage",
            "guiSidebar",
            "guiSummaryOverview",
            "guiSummaryTasks",
            "guiSummarySchedules",
            "guiSummaryWorkspaces",
            "guiSummaryAgents",
            "guiSummaryTools",
            "guiSummarySkills",
            "guiSummaryMemories",
            "guiSummaryMcp",
            "guiSummaryModels",
            "guiSummaryProviders",
            "guiSummaryConfig",
            "guiSummaryPermissions",
            "guiSummaryDenylist",
            "guiSummaryAppearance",
            "guiComposerEditUnavailable",
            "guiAgentWorkbenchTitle",
            "guiEventField",
            "guiEventValue",
            "guiEventNoResult",
            "guiPolicyInitFailed",
            "guiSchemaInitFailed",
            "guiView",
            "guiModelViewHint",
            "guiTimestamps",
            "guiProviderId",
            "guiProviderViewHint",
            "guiSkillViewHint",
            "guiAgentId",
            "guiAgentViewHint",
            "guiWorkspaceId",
            "guiWorkspaceViewHint",
            "guiMcpId",
            "guiMcpViewHint",
            "guiScheduleId",
            "guiScheduleViewHint",
            "guiScheduleConfig",
            "guiTrayShow",
            "guiTrayHide",
            "guiTrayQuit",
        ];
        for key in GUI_KEYS {
            for lang in LOCALES {
                let text = lookup(lang, key).unwrap_or_else(|| panic!("{} 缺 {key}", lang.code()));
                assert!(!text.trim().is_empty(), "{} 的 {key} 是空的", lang.code());
            }
            // 六档不能全同：全同说明有语言只是把英文抄了过来。
            let texts: Vec<&str> = LOCALES
                .iter()
                .filter_map(|lang| lookup(*lang, key))
                .collect();
            let distinct: std::collections::HashSet<&&str> = texts.iter().collect();
            assert!(distinct.len() >= 4, "{key} 只有 {} 种写法", distinct.len());
        }
    }

    /// 认不出的键退回英文，英文也没有就退回键名——那是看得见的缺翻译。
    #[test]
    fn an_unknown_key_shows_up_as_itself() {
        assert_eq!(tr(Lang::Ru, "noSuchKeyAnywhere"), "noSuchKeyAnywhere");
        assert_eq!(
            tr(Lang::Ru, "menuOverview"),
            lookup(Lang::Ru, "menuOverview").unwrap()
        );
    }

    /// 六种语言在菜单里各自报自己的名字（源项目就是这个做法，`languageName` 一语言一值）。
    #[test]
    fn every_language_names_itself_in_its_own_words() {
        let names: Vec<&str> = LOCALES.iter().map(|lang| lang.native()).collect();
        assert_eq!(
            names,
            [
                "简体中文",
                "繁體中文",
                "English",
                "Français",
                "Deutsch",
                "Русский"
            ]
        );
    }

    /// 语言页选项下的说明：只用其它五种语言各写一遍面板语言名，不重复标题里的本语言名。
    #[test]
    fn other_language_notes_render_the_panel_name_in_the_other_five_languages() {
        let cases = [
            (
                Lang::ZhCn,
                "簡體中文 · Simplified Chinese · chinois simplifié · Vereinfachtes Chinesisch · упрощённый китайский",
            ),
            (
                Lang::ZhTw,
                "繁体中文 · Traditional Chinese · chinois traditionnel · Traditionelles Chinesisch · традиционный китайский",
            ),
            (Lang::En, "英语 · 英語 · anglais · Englisch · английский"),
            (Lang::Fr, "法语 · 法語 · French · Französisch · французский"),
            (Lang::De, "德语 · 德語 · German · allemand · немецкий"),
            (Lang::Ru, "俄语 · 俄語 · Russian · russe · Russisch"),
        ];
        for (lang, expected) in cases {
            assert_eq!(lang.other_language_notes(), expected, "{}", lang.code());
        }
        for lang in LOCALES {
            let note = lang.other_language_notes();
            assert_eq!(
                note.split(" · ").count(),
                5,
                "{} 应当列其它五种",
                lang.code()
            );
            assert!(
                !note.starts_with(lang.native()),
                "{} 不该重复标题",
                lang.code()
            );
        }
    }

    /// BCP 47 的映射规则：`zh` 的四种写法、`fr-CA` 这种基础语言够用的、以及没包的。
    #[test]
    fn a_tag_maps_onto_one_of_the_six() {
        let cases = [
            ("en", Some(Lang::En)),
            ("en-GB", Some(Lang::En)),
            ("zh", Some(Lang::ZhCn)),
            ("zh-CN", Some(Lang::ZhCn)),
            ("zh-Hans-CN", Some(Lang::ZhCn)),
            ("zh-TW", Some(Lang::ZhTw)),
            ("zh-HK", Some(Lang::ZhTw)),
            ("zh-Hant", Some(Lang::ZhTw)),
            ("zh_Hant_TW", Some(Lang::ZhTw)),
            ("fr-CA", Some(Lang::Fr)),
            ("de-AT", Some(Lang::De)),
            ("ru-RU", Some(Lang::Ru)),
            ("ja", None),
            ("ko-KR", None),
            ("", None),
        ];
        for (tag, expected) in cases {
            assert_eq!(Lang::resolve(tag), expected, "{tag:?} 映射错了");
        }
    }

    /// 系统首选 UI 语言列表：第一项决定界面语言，不支持的语言按源回退英文；
    /// 列表为空表示平台没有给出答案，交给调用方继续回退。
    #[test]
    fn the_os_preferred_language_list_picks_the_first_tag() {
        let cases: &[(&[&str], Option<Lang>)] = &[
            (&["zh-CN", "en-US"], Some(Lang::ZhCn)),
            (&["zh-Hant-TW"], Some(Lang::ZhTw)),
            (&["en-US"], Some(Lang::En)),
            (&["fr-FR"], Some(Lang::Fr)),
            (&["de-DE"], Some(Lang::De)),
            (&["ru-RU"], Some(Lang::Ru)),
            (&["ja-JP", "en-US"], Some(Lang::En)),
            (&[], None),
        ];
        for (tags, expected) in cases {
            let tags: Vec<String> = tags.iter().map(|tag| tag.to_string()).collect();
            assert_eq!(language_from_os_tags(&tags), *expected, "{tags:?}");
        }
    }

    /// 真实 Windows API 至少应给出一个非空的 BCP 47 标签；具体是哪门语言随机器而变，
    /// 不写死。
    #[cfg(windows)]
    #[test]
    fn windows_reports_a_preferred_ui_language() {
        let tags = os_ui_language_tags();
        assert!(!tags.is_empty(), "Windows 没有返回首选 UI 语言");
        assert!(!tags[0].trim().is_empty(), "首选 UI 语言标签是空的");
    }

    /// 落盘的标签要能原样读回来，且是 BCP 47 而不是 `Debug` 名（ADR-054 的同一条教训）。
    #[test]
    fn a_saved_code_reads_back() {
        for lang in LOCALES {
            assert_eq!(Lang::resolve(lang.code()), Some(lang), "{}", lang.code());
        }
        assert_eq!(Lang::from_saved("zh-TW"), Lang::ZhTw);
    }

    /// `RAW` 的顺序就是 `index_of` 的顺序。错位不会编译错，只会让每个键都查到隔壁语言，
    /// 屏幕上出现「俄文界面里写着中文」这种没有任何测试会报的错。
    #[test]
    fn the_bundle_order_matches_the_index() {
        for lang in LOCALES {
            assert_eq!(RAW[index_of(lang)].0, lang.code());
        }
    }
}
