//! 自动更新（ADR-299）的窗口侧：更新条文案与按钮的状态机、六语言文案、接线。

use agent_rs::update::{UpdateArtifact, UpdateManifest};

use crate::*;

fn manifest() -> UpdateManifest {
    UpdateManifest {
        version: "0.2.0".to_string(),
        notes: Some("修复若干问题\n第二行不展示".to_string()),
        signer: None,
        installer: Some(UpdateArtifact {
            url: "https://example.test/ngy-agent-0.2.0-setup.exe".to_string(),
            sha256: "0".repeat(64),
            size: None,
        }),
        portable: None,
    }
}

#[test]
fn banner_only_appears_for_actionable_or_manual_states() {
    let lang = Lang::ZhCn;
    assert!(banner_model(&UpdatePhase::Idle, lang).is_none());
    assert!(banner_model(&UpdatePhase::Dismissed, lang).is_none());
    // 启动时的自动检查不闪烁；手动检查才说「正在检查…」。
    assert!(banner_model(&UpdatePhase::Checking { manual: false }, lang).is_none());
    let checking = banner_model(&UpdatePhase::Checking { manual: true }, lang).unwrap();
    assert_eq!(checking.text, tr(lang, "guiUpdateChecking"));
    assert!(checking.actions.is_empty());

    let no_source = banner_model(&UpdatePhase::NoSource, lang).unwrap();
    assert!(no_source.text.contains("NGY_UPDATE_URL"));

    let up_to_date = banner_model(
        &UpdatePhase::UpToDate {
            version: "0.1.0".to_string(),
        },
        lang,
    )
    .unwrap();
    assert!(up_to_date.text.contains("0.1.0"));
    assert!(up_to_date.actions.is_empty());

    let available = banner_model(&UpdatePhase::Available(manifest()), lang).unwrap();
    assert!(available.text.contains("0.2.0"));
    // 说明只取第一行。
    assert_eq!(available.detail.as_deref(), Some("修复若干问题"));
    assert_eq!(
        available.actions,
        vec![UpdateAction::Download, UpdateAction::Later]
    );
    assert!(!available.danger);

    let downloading = banner_model(&UpdatePhase::Downloading(manifest()), lang).unwrap();
    assert!(downloading.text.contains("0.2.0"));
    assert!(downloading.actions.is_empty());

    let ready = banner_model(
        &UpdatePhase::Ready {
            manifest: manifest(),
            artifact: PathBuf::from("setup.exe"),
        },
        lang,
    )
    .unwrap();
    assert!(ready.text.contains("0.2.0"));
    assert_eq!(ready.actions, vec![UpdateAction::Install]);

    let installing = banner_model(&UpdatePhase::Installing(manifest()), lang).unwrap();
    assert!(installing.text.contains("0.2.0"));
    assert!(installing.actions.is_empty());

    let failed = banner_model(&UpdatePhase::Failed("boom".to_string()), lang).unwrap();
    assert!(failed.text.contains("boom"));
    assert!(failed.danger);
    assert_eq!(failed.actions, vec![UpdateAction::Retry]);
}

#[test]
fn update_copy_is_translated_in_every_language() {
    const KEYS: [&str; 15] = [
        "guiCheckUpdate",
        "guiUpdateChecking",
        "guiUpdateUpToDate",
        "guiUpdateNoSource",
        "guiUpdateAvailable",
        "guiUpdateDownloading",
        "guiUpdateReady",
        "guiUpdateInstalling",
        "guiUpdateFailed",
        "guiUpdateDownload",
        "guiUpdateInstallNow",
        "guiUpdateLater",
        "guiUpdateRetry",
        "guiUpdateNoArtifact",
        "guiUpdateNoStaging",
    ];
    for key in KEYS {
        let mut texts = std::collections::HashSet::new();
        for lang in i18n::LOCALES {
            assert!(i18n::has_key(lang, key), "{} 缺 {key}", lang.code());
            let text = tr(lang, key);
            assert!(!text.trim().is_empty(), "{} 的 {key} 是空的", lang.code());
            texts.insert(text);
        }
        assert!(texts.len() >= 4, "{key} 只有 {} 种写法", texts.len());
    }
}

#[test]
fn update_is_wired_into_the_shell() {
    let chrome = include_str!("../shell/chrome.rs");
    for needle in [
        "self.update_banner(cx)",
        "start_update_check(true, cx)",
        "env!(\"CARGO_PKG_VERSION\")",
        "guiCheckUpdate",
    ] {
        assert!(chrome.contains(needle), "chrome.rs missing {needle}");
    }
    let construct = include_str!("../shell/construct.rs");
    assert!(
        construct.contains("start_update_check(false, cx)"),
        "启动时应当自动检查更新"
    );
    let main = include_str!("../main.rs");
    assert!(
        main.contains("cleanup_old_exe"),
        "启动时要清掉便携版换下来的旧 exe"
    );
    let update = include_str!("../update.rs");
    for needle in [
        "update::MANIFEST_ENV",
        "update::SIGNER_ENV",
        "update::check_pinned(",
        "update::resolve_update_signer(",
        "update::download_and_verify",
        "update::verify_artifact_signature",
        "update::apply(",
        "signer.as_deref()",
        "update::spawn_helper",
        "cx.quit()",
    ] {
        assert!(update.contains(needle), "update.rs missing {needle}");
    }
}

// ADR-313: 应用侧的期望签名者固定来自 `NGY_UPDATE_SIGNER`；空串与未设置一样。
#[test]
fn signer_pin_env_is_optional_and_trimmed() {
    assert_eq!(signer_pin_in(None), None);
    assert_eq!(signer_pin_in(Some("   ")), None);
    assert_eq!(signer_pin_in(Some("  ab:cd  ")), Some("ab:cd".to_string()));
}

// ADR-304: 端到端冒烟用的走查钩子 `NGY_UPDATE_AUTO=1`。默认关闭；打开后自动检查
// 发现新版本会接着走下载与安装，与点击更新条按钮走同一条状态机。
#[test]
fn auto_update_hook_is_explicit_and_wired() {
    assert!(auto_update_enabled_in(Some("1")));
    assert!(auto_update_enabled_in(Some(" 1 ")));
    assert!(!auto_update_enabled_in(Some("0")));
    assert!(!auto_update_enabled_in(Some("true")));
    assert!(!auto_update_enabled_in(None));
    let update = include_str!("../update.rs");
    for needle in [
        "NGY_UPDATE_AUTO",
        "auto_update_enabled() && matches!(this.update, UpdatePhase::Available(_))",
        "auto_update_enabled() && matches!(this.update, UpdatePhase::Ready { .. })",
        "this.download_update(cx)",
        "this.install_update(cx)",
    ] {
        assert!(update.contains(needle), "update.rs missing {needle}");
    }
}
