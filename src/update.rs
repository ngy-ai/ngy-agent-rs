//! 自动更新（ADR-299）：启动时检查、正文顶部的更新条、下载校验与安装替换。
//!
//! 更新源是 `NGY_UPDATE_URL`（环境变量或库旁 `.env`）指向的 `latest.json`；
//! 没配就不联网、界面上也不出现更新条。安装版下载 `setup.exe` 后交给它静默
//! 升级；便携版下载 zip、换掉 exe 与 README 后重启。清单带 `signer` 时先核对
//! 下载产物的 Authenticode 签名者（ADR-312）；`NGY_UPDATE_SIGNER` 在应用侧固定
//! 期望指纹，清单删掉或换掉 `signer` 都会被拒绝（ADR-313）。检查与下载都在后台
//! 线程，界面只读状态；安装是唯一会退出窗口的动作（先起好等待本进程退出的助手脚本）。

use std::path::PathBuf;

use agent_rs::update::{self, CheckOutcome, UpdateManifest};

use crate::*;

/// 更新流程的状态机。`Idle` / `Dismissed` / 自动检查中不画更新条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpdatePhase {
    Idle,
    Checking {
        manual: bool,
    },
    UpToDate {
        version: String,
    },
    NoSource,
    Available(UpdateManifest),
    Downloading(UpdateManifest),
    Ready {
        manifest: UpdateManifest,
        artifact: PathBuf,
    },
    Installing(UpdateManifest),
    /// 失败原因：模块返回的英文句子，或窗口按当前语言取的固定句子。
    Failed(String),
    Dismissed,
}

/// `NGY_UPDATE_URL` 去掉空白后的值；空串与未设置一样。
fn update_source() -> Option<String> {
    let value = std::env::var(update::MANIFEST_ENV).ok()?;
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// `NGY_UPDATE_SIGNER` 去掉空白后的值；空串与未设置一样。`.env` 在启动时已由
/// `env_file::load_env_file` 载入进程环境（ADR-313）。
pub(crate) fn signer_pin_in(value: Option<&str>) -> Option<String> {
    let value = value?;
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn update_signer_pin() -> Option<String> {
    signer_pin_in(std::env::var(update::SIGNER_ENV).ok().as_deref())
}

/// 走查钩子：`NGY_UPDATE_AUTO=1` 时，发现新版本就自动点「下载并安装」，下载校验
/// 完成就自动点「重启并安装」。只给 `tools/release_smoke.ps1` 的端到端冒烟用
/// （ADR-304）；平时不设这个变量，行为与之前完全一致。
pub(crate) fn auto_update_enabled_in(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim() == "1")
}

fn auto_update_enabled() -> bool {
    auto_update_enabled_in(std::env::var("NGY_UPDATE_AUTO").ok().as_deref())
}

/// 说明文字只展示第一行，超长截断：更新条是单行提示，不是变更日志页。
fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if line.chars().count() <= 160 {
        return line.to_string();
    }
    let mut clipped: String = line.chars().take(159).collect();
    clipped.push('…');
    clipped
}

impl Shell {
    /// 启动时的自动检查（`manual == false`）或点「检查更新」。
    pub(crate) fn start_update_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        let Some(source) = update_source() else {
            self.update = if manual {
                UpdatePhase::NoSource
            } else {
                UpdatePhase::Idle
            };
            cx.notify();
            return;
        };
        self.update_epoch = self.update_epoch.wrapping_add(1);
        let epoch = self.update_epoch;
        let pin = update_signer_pin();
        self.update = UpdatePhase::Checking { manual };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    update::check_pinned(&source, env!("CARGO_PKG_VERSION"), pin.as_deref())
                })
                .await;
            let Some(shell) = this.upgrade() else {
                return;
            };
            shell.update(cx, |this, cx| {
                if this.update_epoch != epoch {
                    return;
                }
                this.update = match result {
                    Ok(CheckOutcome::Available(manifest)) => UpdatePhase::Available(manifest),
                    Ok(CheckOutcome::UpToDate { latest }) if manual => {
                        UpdatePhase::UpToDate { version: latest }
                    }
                    // 自动检查发现已是最新：不打扰，更新条不出现。
                    Ok(CheckOutcome::UpToDate { .. }) => UpdatePhase::Idle,
                    Err(error) => UpdatePhase::Failed(error),
                };
                if auto_update_enabled() && matches!(this.update, UpdatePhase::Available(_)) {
                    this.download_update(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 点「下载并安装」：按当前安装方式取清单里的对应文件，后台下载并校验。
    pub(crate) fn download_update(&mut self, cx: &mut Context<Self>) {
        let UpdatePhase::Available(manifest) = &self.update else {
            return;
        };
        let manifest = manifest.clone();
        let portable = portable_dir();
        let is_portable = portable.is_some();
        let Some(artifact) = update::artifact_for(&manifest, is_portable).cloned() else {
            self.update = UpdatePhase::Failed(tr(self.lang, "guiUpdateNoArtifact").to_string());
            cx.notify();
            return;
        };
        let Some(directory) = update::staging_dir(portable.as_deref()) else {
            self.update = UpdatePhase::Failed(tr(self.lang, "guiUpdateNoStaging").to_string());
            cx.notify();
            return;
        };
        let fallback = if portable.is_some() {
            format!("ngy-agent-{}-windows-x64.zip", manifest.version)
        } else {
            format!("ngy-agent-{}-setup.exe", manifest.version)
        };
        let file_name = update::artifact_file_name(&artifact, &fallback);
        let signer = match update::resolve_update_signer(&manifest, update_signer_pin().as_deref())
        {
            Ok(signer) => signer,
            Err(error) => {
                self.update = UpdatePhase::Failed(error);
                cx.notify();
                return;
            }
        };
        self.update_epoch = self.update_epoch.wrapping_add(1);
        let epoch = self.update_epoch;
        self.update = UpdatePhase::Downloading(manifest.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let path = update::download_and_verify(&artifact, &directory, &file_name)?;
                    update::verify_artifact_signature(&path, is_portable, signer.as_deref())?;
                    Ok(path)
                })
                .await;
            let Some(shell) = this.upgrade() else {
                return;
            };
            shell.update(cx, |this, cx| {
                if this.update_epoch != epoch {
                    return;
                }
                this.update = match result {
                    Ok(artifact) => UpdatePhase::Ready { manifest, artifact },
                    Err(error) => UpdatePhase::Failed(error),
                };
                if auto_update_enabled() && matches!(this.update, UpdatePhase::Ready { .. }) {
                    this.install_update(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 点「重启并安装」：换好文件、起好等待本进程退出的助手脚本，然后退出。
    pub(crate) fn install_update(&mut self, cx: &mut Context<Self>) {
        let UpdatePhase::Ready { manifest, artifact } = &self.update else {
            return;
        };
        let manifest = manifest.clone();
        let artifact = artifact.clone();
        let signer = match update::resolve_update_signer(&manifest, update_signer_pin().as_deref())
        {
            Ok(signer) => signer,
            Err(error) => {
                self.update = UpdatePhase::Failed(error);
                cx.notify();
                return;
            }
        };
        let portable = portable_dir();
        let current_exe = match std::env::current_exe() {
            Ok(path) => path,
            Err(error) => {
                self.update = UpdatePhase::Failed(error.to_string());
                cx.notify();
                return;
            }
        };
        match update::apply(
            portable.is_some(),
            &current_exe,
            &artifact,
            &manifest.version,
            signer.as_deref(),
        ) {
            Ok(script) => match update::spawn_helper(&script) {
                Ok(()) => {
                    self.update = UpdatePhase::Installing(manifest);
                    cx.notify();
                    cx.quit();
                }
                Err(error) => {
                    self.update = UpdatePhase::Failed(error);
                    cx.notify();
                }
            },
            Err(error) => {
                self.update = UpdatePhase::Failed(error);
                cx.notify();
            }
        }
    }

    /// 正文顶部的更新条。只有需要用户知道或操作的状态才画。
    pub(crate) fn update_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let model = banner_model(&self.update, self.lang)?;
        let theme = cx.theme().clone();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let mut label = v_flex()
            .flex_1()
            .min_w(px(0.))
            .child(div().child(model.text));
        if let Some(detail) = model.detail {
            label = label.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(detail),
            );
        }
        let mut banner = h_flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .rounded_lg()
            .border_1()
            .border_color(if model.danger {
                theme.danger
            } else {
                theme.primary
            })
            .text_sm();
        if model.danger {
            banner = banner.text_color(theme.red);
        }
        banner = banner.child(label);
        for action in model.actions {
            let target = weak.clone();
            let (id, label) = match action {
                UpdateAction::Download => ("update-download", tr(self.lang, "guiUpdateDownload")),
                UpdateAction::Later => ("update-later", tr(self.lang, "guiUpdateLater")),
                UpdateAction::Install => ("update-install", tr(self.lang, "guiUpdateInstallNow")),
                UpdateAction::Retry => ("update-retry", tr(self.lang, "guiUpdateRetry")),
            };
            let button =
                action_button(&theme, label, false)
                    .id(id)
                    .click(&theme, move |_, _, app| {
                        let target = target.clone();
                        let _ = target.update(app, |this, cx| match action {
                            UpdateAction::Download => this.download_update(cx),
                            UpdateAction::Later => {
                                this.update = UpdatePhase::Dismissed;
                                cx.notify();
                            }
                            UpdateAction::Install => this.install_update(cx),
                            UpdateAction::Retry => this.start_update_check(true, cx),
                        });
                    });
            banner = banner.child(button);
        }
        Some(banner.into_any_element())
    }
}

/// 更新条上的按钮。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateAction {
    Download,
    Later,
    Install,
    Retry,
}

/// 一个状态要画的那句话与按钮。与绘制分开：不开窗口也能测。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdateBannerModel {
    pub text: String,
    pub detail: Option<String>,
    pub danger: bool,
    pub actions: Vec<UpdateAction>,
}

pub(crate) fn banner_model(phase: &UpdatePhase, lang: Lang) -> Option<UpdateBannerModel> {
    let (text, detail, danger, actions) = match phase {
        UpdatePhase::Idle | UpdatePhase::Dismissed => return None,
        UpdatePhase::Checking { manual: false } => return None,
        UpdatePhase::Checking { manual: true } => (
            tr(lang, "guiUpdateChecking").to_string(),
            None,
            false,
            Vec::new(),
        ),
        UpdatePhase::NoSource => (
            tr(lang, "guiUpdateNoSource").to_string(),
            None,
            false,
            Vec::new(),
        ),
        UpdatePhase::UpToDate { version } => (
            trf(lang, "guiUpdateUpToDate", &[version]),
            None,
            false,
            Vec::new(),
        ),
        UpdatePhase::Available(manifest) => (
            trf(lang, "guiUpdateAvailable", &[&manifest.version]),
            manifest.notes.as_deref().map(first_line),
            false,
            vec![UpdateAction::Download, UpdateAction::Later],
        ),
        UpdatePhase::Downloading(manifest) => (
            trf(lang, "guiUpdateDownloading", &[&manifest.version]),
            None,
            false,
            Vec::new(),
        ),
        UpdatePhase::Ready { manifest, .. } => (
            trf(lang, "guiUpdateReady", &[&manifest.version]),
            None,
            false,
            vec![UpdateAction::Install],
        ),
        UpdatePhase::Installing(manifest) => (
            trf(lang, "guiUpdateInstalling", &[&manifest.version]),
            None,
            false,
            Vec::new(),
        ),
        UpdatePhase::Failed(message) => (
            trf(lang, "guiUpdateFailed", &[message]),
            None,
            true,
            vec![UpdateAction::Retry],
        ),
    };
    Some(UpdateBannerModel {
        text,
        detail,
        danger,
        actions,
    })
}
