//! 播放按钮到播放器之间的控制流：后台探测 / 转码、进度回传、WebView 生命周期。
//!
//! 源 `useMediaSource` 先问服务端文件能不能直接播，不能就起一个转码任务并
//! 每 700ms 轮询进度。桌面端没有服务端，这一步落在 `code_rs::media`，跑在
//! GPUI 后台执行器上；进度用一条 channel 回到窗口，WebView 在结果就绪后
//! 才建，避免把「正在转码」的文件交给解码器。

use std::sync::{Arc, Mutex};

use gpui_kit::{Context, Window};

use crate::*;

use super::{MediaPreparePhase, MediaPrepareState};
use super::media_player::{
    CodeMediaPlayer, ProtocolState, SourceFile, build_player, media_player_body, player_html,
    player_parent_window,
};

impl Shell {
    /// 播放器此时是否该显示在屏幕上：活动页签是音视频、准备完成、并且没有
    /// 模态层压住（原生子窗口会盖住模态层，ADR-156）。
    pub(crate) fn code_media_player_shown(&self) -> bool {
        let Some(tab) = self.active_tab_ref() else {
            return false;
        };
        if !matches!(
            tab.content,
            CodeTabContent::Media(CodeMediaKind::Audio | CodeMediaKind::Video)
        ) {
            return false;
        }
        if self.window_modal_open() {
            return false;
        }
        let ready = self.code.media_prepare.as_ref().is_some_and(|state| {
            state.path == tab.path && state.phase == MediaPreparePhase::Ready
        });
        if !ready {
            return false;
        }
        if self.code.open {
            return true;
        }
        !self.workbench.management_view
            && self.workbench.right_panel.is_some()
            && self.workbench.dock_note.is_none()
    }

    pub(crate) fn hide_code_media_player(&self) {
        if let Some(player) = &self.code.media_player {
            player.hide();
        }
    }

    /// 点「播放」：先在后台探测 / 转码，再把 WebView2 播放器挂到编辑区。
    /// 转码期间卡片上画进度，完成后页面自动开始播放（源 `useMediaSource`）。
    pub(crate) fn play_code_media(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.code.root.clone() else {
            return;
        };
        if code_media_kind_for_path(path).is_none() {
            return;
        }
        let lang = self.lang;
        let dark = cx.theme().mode == ThemeMode::Dark;
        let name = path.rsplit('/').next().unwrap_or(path).to_string();

        self.code.media_generation += 1;
        let generation = self.code.media_generation;
        self.code.media_player = None;
        self.code.media_prepare = Some(MediaPrepareState {
            path: path.to_string(),
            phase: MediaPreparePhase::Probing,
            progress: 0.,
            error: None,
        });

        let Some(parent) = player_parent_window(window) else {
            self.code.media_prepare = None;
            self.code.file_error = Some(tr(lang, "codeFileOpenFailed").to_string());
            cx.notify();
            return;
        };
        let state = Arc::new(Mutex::new(ProtocolState::default()));

        // 进度和结果分两条异步链：进度只是界面数字，转码才能放到后台执行器
        // 上跑（一次可能几分钟）。代号把迟到消息挡在旧一轮之外。
        let (progress_tx, progress_rx) = flume::unbounded::<(u64, f64)>();
        let progress_target = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            while let Ok((gen_id, value)) = progress_rx.recv_async().await {
                let Some(shell) = progress_target.upgrade() else {
                    break;
                };
                shell.update(cx, |this, cx| {
                    if this.code.media_generation != gen_id {
                        return;
                    }
                    if let Some(prep) = &mut this.code.media_prepare {
                        prep.phase = MediaPreparePhase::Preparing;
                        prep.progress = value;
                    }
                    cx.notify();
                });
            }
        })
        .detach();

        let relative = path.to_string();
        let display_path = relative.clone();
        let outside = code_path_is_outside(&relative);
        let build_state = state.clone();
        let report = progress_tx.clone();
        let prepare_target = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let on_progress = move |value| {
                        let _ = report.send((generation, value));
                    };
                    // 工作区外页签的路径是绝对路径（ADR-181）：确认层放行后照样探测 / 备源。
                    if outside {
                        code_rs::media::prepare_absolute(&relative, on_progress)
                    } else {
                        code_rs::media::prepare(&root, &relative, on_progress)
                    }
                })
                .await;
            drop(progress_tx);
            // 先写协议状态再建 WebView：`build_player` 的 `with_url` 是唯一会
            // 把 `ngymedia://` 改写成 WebView2 可注册地址的路径（wry 的
            // `WebView::load_url` 不改），建好之后再导航只会得到空白页。
            if let Ok(prepared) = &result {
                // 源按扩展名决定 `<video>` / `<audio>`；纯音频的 .3gp / .mov
                // 转码后是 mp3，按探测结果选才能画出音频占位而不是黑框。
                let html_kind = if prepared.info.has_video { "video" } else { "audio" };
                let html = player_html(
                    lang,
                    &name,
                    html_kind,
                    prepared.converted,
                    &prepared.note,
                    dark,
                );
                let source = SourceFile {
                    path: prepared.play_path.clone(),
                    mime: prepared.mime.clone(),
                };
                if let Ok(mut guard) = state.lock() {
                    guard.html = html;
                    guard.source = Some(source);
                }
            }
            let built = match &result {
                Ok(_) => Some(build_player(&parent, build_state).await),
                Err(_) => None,
            };
            let Some(shell) = prepare_target.upgrade() else {
                return;
            };
            shell.update(cx, |this, cx| {
                if this.code.media_generation != generation {
                    return;
                }
                match (result, built) {
                    (Ok(_), Some(Ok(webview))) => {
                        let player = CodeMediaPlayer::new(webview);
                        this.code.media_player = Some(player);
                        this.code.media_prepare = Some(MediaPrepareState {
                            path: display_path.clone(),
                            phase: MediaPreparePhase::Ready,
                            progress: 100.,
                            error: None,
                        });
                        this.code.file_error = None;
                        eprintln!("[code] media player ready {display_path}");
                    }
                    (Ok(prepared), Some(Err(error))) => {
                        let message = error.to_string();
                        eprintln!("[code] media player failed: {message}");
                        this.code.media_prepare = Some(MediaPrepareState {
                            path: display_path.clone(),
                            phase: MediaPreparePhase::Failed,
                            progress: 100.,
                            error: Some(message),
                        });
                        this.code.file_error = Some(format!(
                            "{}: {}",
                            tr(lang, "codeFileOpenFailed"),
                            prepared.note
                        ));
                    }
                    (Ok(_), None) => {
                        let message = tr(lang, "codeFileOpenFailed").to_string();
                        this.code.media_prepare = Some(MediaPrepareState {
                            path: display_path.clone(),
                            phase: MediaPreparePhase::Failed,
                            progress: 100.,
                            error: Some(message.clone()),
                        });
                        this.code.file_error = Some(message);
                    }
                    (Err(error), _) => {
                        eprintln!("[code] media prepare {display_path} failed: {}", error.detail);
                        this.code.media_prepare = Some(MediaPrepareState {
                            path: display_path.clone(),
                            phase: MediaPreparePhase::Failed,
                            progress: 0.,
                            error: Some(error.detail.clone()),
                        });
                        this.code.file_error = Some(error.detail);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 编辑区主体：准备完成就显示播放器子窗口，否则显示带进度 / 错误的卡片。
    pub(crate) fn code_media_player_body(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        tab: &CodeTab,
    ) -> AnyElement {
        let ready = self.code.media_prepare.as_ref().is_some_and(|state| {
            state.path == tab.path && state.phase == MediaPreparePhase::Ready
        });
        if ready && let Some(player) = &self.code.media_player {
            return media_player_body(player, !self.code.open);
        }
        self.code_player_card(cx, theme, tab)
    }
}
