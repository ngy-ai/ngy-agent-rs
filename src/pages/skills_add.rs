//! The add-skill dialog (`AddSkillDialog.jsx`): three ways to add a skill.
//!
//! The source dialog has a choose step with three cards, and one step per way:
//! describe a skill for the Agent (hands the brief to the task composer), pick a
//! local folder or ZIP (the desktop picker replaces the browser file input), or
//! paste a GitHub URL (fetched in the background). Every install funnels through
//! `skill_rs::install_into_roots`, and success rescans the roots and closes the
//! dialog with the source's rules (ADR-105).

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;

use crate::*;

/// Fill the source's `skillAddAgentPrompt` template with the agent brief.
pub(crate) fn skill_agent_prompt(template: &str, brief: &str) -> String {
    template.replace("{brief}", brief)
}

/// TaskComposer's text-insert rule: an existing draft gets a blank line before
/// the block; an empty draft becomes the block.
pub(crate) fn composer_with_prompt(current: &str, prompt: &str) -> String {
    if current.is_empty() {
        prompt.to_string()
    } else {
        format!("{current}\n\n{prompt}")
    }
}

/// The source dialog's quiet `← Back` control. It sits on the leading edge of the
/// action row (`.skill-add-back { margin-right: auto }`) and is disabled while an
/// install is in flight.
fn skill_add_back_button(lang: Lang, weak: WeakEntity<Shell>, busy: bool) -> Button {
    let mut button = Button::new("skill-add-back")
        .ghost()
        .compact()
        .text_xs()
        .label(format!("← {}", tr(lang, "skillAddBack")))
        .disabled(busy);
    if !busy {
        button = button.on_click(move |_, window, app| {
            let _ = weak.update(app, |this, cx| {
                this.set_skill_add_step(SkillAddStep::Choose, window, cx);
                cx.notify();
            });
        });
    }
    button
}

impl Shell {
    /// Open the dialog on its choose step with fresh inputs and error line.
    pub(crate) fn open_skill_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.skill_add_open = true;
        self.skill_view = None;
        self.skill_add_step = SkillAddStep::Choose;
        self.skill_add_error = None;
        self.skill_add_busy = false;
        self.skill_add_epoch = self.skill_add_epoch.wrapping_add(1);
        self.skill_add_brief_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.skill_add_github_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Close the dialog and forget any in-flight GitHub import.
    pub(crate) fn close_skill_add(&mut self) {
        self.skill_add_open = false;
        self.skill_add_step = SkillAddStep::Choose;
        self.skill_add_error = None;
        self.skill_add_busy = false;
        self.skill_add_epoch = self.skill_add_epoch.wrapping_add(1);
    }

    /// Switch between the choose step, the three ways, and back. The source
    /// `AddSkillDialog.jsx` puts `autoFocus` on the Agent textarea and the GitHub
    /// input; focusing when the step opens keeps that keyboard path.
    pub(crate) fn set_skill_add_step(
        &mut self,
        step: SkillAddStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.skill_add_busy {
            return;
        }
        self.skill_add_step = step;
        self.skill_add_error = None;
        match step {
            SkillAddStep::Agent => self
                .skill_add_brief_input
                .update(cx, |state, cx| state.focus(window, cx)),
            SkillAddStep::Github => self
                .skill_add_github_input
                .update(cx, |state, cx| state.focus(window, cx)),
            SkillAddStep::Choose | SkillAddStep::Local => {}
        }
    }

    /// 使用 Agent 创建 · 发送到对话: insert the brief prompt into the task
    /// composer and switch to the tasks page, like the source's
    /// `setComposerInsert({kind: "text"})` + `setActiveMenu("tasks")`.
    pub(crate) fn submit_skill_add_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let brief = self
            .skill_add_brief_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if brief.is_empty() {
            return;
        }
        let prompt = skill_agent_prompt(tr(self.lang, "skillAddAgentPrompt"), &brief);
        self.close_skill_add();
        self.enter_task_workbench();
        self.workspace_scope = None;
        self.events_scroll = ScrollHandle::default();
        let current = self.composer_query.read(cx).value().to_string();
        let next = composer_with_prompt(&current, &prompt);
        let insertion = next[current.len()..].to_string();
        self.append_composer_text(&insertion, window, cx);
    }

    /// 本地上传 · 选择文件夹: read the picked folder with the source dialog's
    /// filter and install it under the default root.
    pub(crate) fn install_skill_folder(&mut self, picked: Option<String>) {
        let Some(folder) = picked else {
            return;
        };
        self.skill_add_error = None;
        self.skill_add_busy = true;
        match skill_rs::read_folder_source(&folder) {
            // An empty folder makes the source dialog return before doing anything.
            Ok(None) => self.skill_add_busy = false,
            Ok(Some(source)) => {
                let result = skill_rs::install_into_roots(
                    &self.data.skill_roots,
                    "",
                    &source.name,
                    &source.files,
                );
                self.finish_skill_install(result);
            }
            Err(skill_rs::FolderReadError::NoTextFiles) => {
                self.skill_add_busy = false;
                self.skill_add_error = Some(tr(self.lang, "skillAddNoTextFiles").to_string());
            }
            Err(skill_rs::FolderReadError::Io(message)) => {
                self.skill_add_busy = false;
                self.skill_add_error = Some(message);
            }
        }
    }

    /// 本地上传 · 选择 ZIP 压缩包: read the archive and install it under the
    /// default root; the archive's file name is the fallback skill name.
    pub(crate) fn install_skill_zip(&mut self, picked: Option<String>) {
        let Some(path) = picked else {
            return;
        };
        self.skill_add_error = None;
        self.skill_add_busy = true;
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.skill_add_busy = false;
                self.skill_add_error = Some(error.to_string());
                return;
            }
        };
        let fallback = Path::new(&path)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        match skill_rs::zip_bytes_to_files(&bytes, &fallback, "") {
            Ok((name, files)) => {
                let result =
                    skill_rs::install_into_roots(&self.data.skill_roots, "", &name, &files);
                self.finish_skill_install(result);
            }
            Err(error) => {
                self.skill_add_busy = false;
                self.skill_add_error = Some(error.detail().to_string());
            }
        }
    }

    /// GitHub URL 导入 · 导入: fetch and install on the background executor so a
    /// slow network never freezes the window; the epoch discards a result whose
    /// dialog was closed in the meantime.
    pub(crate) fn submit_skill_add_github(&mut self, cx: &mut Context<Self>) {
        if self.skill_add_busy {
            return;
        }
        let url = self
            .skill_add_github_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if url.is_empty() {
            return;
        }
        self.skill_add_error = None;
        self.skill_add_busy = true;
        let epoch = self.skill_add_epoch;
        let roots = self.data.skill_roots.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let fetched = skill_rs::github_url_to_skills(&url, "", "", "")?;
                    let entries: Vec<(&str, &[skill_rs::SkillFile])> = fetched
                        .iter()
                        .map(|skill| (skill.name.as_str(), skill.files.as_slice()))
                        .collect();
                    skill_rs::install_skills_into_roots(&roots, "", &entries)
                })
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    // 对话框关掉或换了一代之后才回来的成功结果：安装已经落盘，
                    // 列表仍要重扫，否则重开会看到旧列表、再导入又撞上「已存在」。
                    if !this.skill_add_open || this.skill_add_epoch != epoch {
                        match result {
                            Ok(_) => {
                                if let Err(error) = this.reload_skills() {
                                    this.skill_roots_error = Some(error);
                                }
                            }
                            Err(error) => {
                                // 源 App.jsx 的 import handler 不管对话框是否已关都
                                // 把失败写到全局错误条；桌面端用技能页自己的错误行。
                                this.skill_roots_error = Some(error.detail().to_string());
                            }
                        }
                        cx.notify();
                        return;
                    }
                    match result {
                        Ok(_) => match this.reload_skills() {
                            Ok(()) => this.close_skill_add(),
                            Err(error) => {
                                this.skill_add_busy = false;
                                this.skill_add_error = Some(error);
                            }
                        },
                        Err(error) => {
                            this.skill_add_busy = false;
                            this.skill_add_error = Some(error.detail().to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// A successful install rescans the roots and closes; a failed rescan leaves
    /// the dialog open with the error, like the source's `onInstallFiles`.
    fn finish_skill_install(
        &mut self,
        result: Result<skill_rs::InstalledSkill, skill_rs::SourceError>,
    ) {
        match result {
            Ok(_) => match self.reload_skills() {
                Ok(()) => self.close_skill_add(),
                Err(error) => {
                    self.skill_add_busy = false;
                    self.skill_add_error = Some(error);
                }
            },
            Err(error) => {
                self.skill_add_busy = false;
                self.skill_add_error = Some(error.detail().to_string());
            }
        }
    }

    /// The dialog layer: standalone centered card over a dismissable backdrop.
    pub(crate) fn skill_add_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let weak: WeakEntity<Self> = cx.weak_entity();
        let dismiss_target = weak.clone();
        let close_target = weak.clone();

        let mut card = v_flex()
            .id("skill-add-card")
            .occlude()
            .w(px(SKILL_ADD_MODAL_WIDTH))
            .max_h_full()
            .overflow_y_scroll()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background);

        card = card.child(
            h_flex()
                .items_start()
                .justify_between()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1()
                        .min_w_0()
                        .child(div().text_sm().child(tr(self.lang, "skillAdd")))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(tr(self.lang, "skillAddSubtitle")),
                        ),
                )
                .child(
                    action_button(&theme, tr(self.lang, "dialogClose"), false)
                        .id("close-skill-add")
                        .click(&theme, move |_, _, app| {
                            let _ = close_target.update(app, |this, cx| {
                                this.close_skill_add();
                                cx.notify();
                            });
                        }),
                ),
        );
        if self.skill_add_busy {
            card = card.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "skillAddBusy")),
            );
        }
        if let Some(error) = &self.skill_add_error {
            card = card.child(div().text_xs().text_color(theme.red).child(error.clone()));
        }

        card = match self.skill_add_step {
            SkillAddStep::Choose => self.skill_add_choose_step(card, &theme, cx),
            SkillAddStep::Agent => self.skill_add_agent_step(card, cx),
            SkillAddStep::Local => self.skill_add_local_step(card, &theme, cx),
            SkillAddStep::Github => self.skill_add_github_step(card, &theme, cx),
        };

        div()
            .id("skill-add-modal")
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .id("skill-add-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.overlay)
                    .on_any_mouse_down(move |_, _, app| {
                        let _ = dismiss_target.update(app, |this, cx| {
                            this.close_skill_add();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
            .into_any_element()
    }

    fn skill_add_choose_step(
        &self,
        mut card: Stateful<Div>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let busy = self.skill_add_busy;
        let choices = [
            (
                SkillAddStep::Agent,
                "skillAddAgentTitle",
                "skillAddAgentDesc",
                "skill-add-choose-agent",
                IconName::Sparkles,
            ),
            (
                SkillAddStep::Local,
                "skillAddLocalTitle",
                "skillAddLocalDesc",
                "skill-add-choose-local",
                IconName::ArrowUp,
            ),
            (
                SkillAddStep::Github,
                "skillAddGithubTitle",
                "skillAddGithubDesc",
                "skill-add-choose-github",
                IconName::Github,
            ),
        ];
        for (step, title_key, desc_key, id, icon) in choices {
            let target = weak.clone();
            card = card.child(
                h_flex()
                    .id(id)
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .child(Icon::new(icon).size(px(16.)).text_color(theme.foreground))
                    .child(
                        v_flex()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tr(self.lang, title_key)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(self.lang, desc_key)),
                            ),
                    )
                    .click(theme, move |_, window, app| {
                        if busy {
                            return;
                        }
                        let _ = target.update(app, |this, cx| {
                            this.set_skill_add_step(step, window, cx);
                            cx.notify();
                        });
                    }),
            );
        }
        card
    }

    fn skill_add_agent_step(
        &self,
        mut card: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let ready = !self
            .skill_add_brief_input
            .read(cx)
            .value()
            .trim()
            .is_empty()
            && !self.skill_add_busy;
        let submit_target = weak.clone();
        let back = skill_add_back_button(self.lang, weak, self.skill_add_busy);
        let mut send = Button::new("skill-add-agent-send")
            .primary()
            .compact()
            .text_xs()
            .label(tr(self.lang, "skillAddAgentSend"))
            .disabled(!ready);
        if ready {
            send = send.on_click(move |_, window, app| {
                let _ = submit_target.update(app, |this, cx| {
                    this.submit_skill_add_agent(window, cx);
                    cx.notify();
                });
            });
        }
        card = card
            .child(Textarea::new(&self.skill_add_brief_input).h(px(132.)))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(back)
                    .child(send),
            );
        card
    }

    fn skill_add_local_step(
        &self,
        mut card: Stateful<Div>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let busy = self.skill_add_busy;
        let zip_target = weak.clone();
        let folder_target = weak.clone();
        let back = skill_add_back_button(self.lang, weak, busy);
        let mut zip = Button::new("skill-add-pick-zip")
            .compact()
            .text_xs()
            .label(tr(self.lang, "skillAddPickZip"))
            .disabled(busy);
        if !busy {
            zip = zip.on_click(move |_, window, app| {
                let target = zip_target.clone();
                let handle = window.window_handle();
                let owner = crate::dialogs::owner_hwnd(window);
                // 原生选择器会自己泵 Windows 消息；留在点击回调里会让侧栏时钟
                // 在事件分发借用期间重入（ADR-167）。前台 executor 在借用归还
                // 后才运行，与工作区页的 picker 同形。
                app.spawn(async move |cx| {
                    let Some(picked) = crate::dialogs::pick_zip(owner) else {
                        return;
                    };
                    let _ = handle.update(cx, |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.install_skill_zip(Some(picked));
                            cx.notify();
                        });
                    });
                })
                .detach();
            });
        }
        let mut folder = Button::new("skill-add-pick-folder")
            .primary()
            .compact()
            .text_xs()
            .label(tr(self.lang, "skillAddPickFolder"))
            .disabled(busy);
        if !busy {
            folder = folder.on_click(move |_, window, app| {
                let target = folder_target.clone();
                let handle = window.window_handle();
                let owner = crate::dialogs::owner_hwnd(window);
                app.spawn(async move |cx| {
                    let Some(picked) = crate::dialogs::pick_folder(owner) else {
                        return;
                    };
                    let _ = handle.update(cx, |_, _, app| {
                        let _ = target.update(app, |this, cx| {
                            this.install_skill_folder(Some(picked));
                            cx.notify();
                        });
                    });
                })
                .detach();
            });
        }
        card = card
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "skillAddLocalHint")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(back)
                    .child(h_flex().gap_2().items_center().child(zip).child(folder)),
            );
        card
    }

    fn skill_add_github_step(
        &self,
        mut card: Stateful<Div>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let weak: WeakEntity<Self> = cx.weak_entity();
        let ready = !self
            .skill_add_github_input
            .read(cx)
            .value()
            .trim()
            .is_empty()
            && !self.skill_add_busy;
        let import_target = weak.clone();
        let back = skill_add_back_button(self.lang, weak, self.skill_add_busy);
        let mut import = Button::new("skill-add-github-import")
            .primary()
            .compact()
            .text_xs()
            .label(tr(self.lang, "skillAddGithubImport"))
            .disabled(!ready);
        if ready {
            import = import.on_click(move |_, _, app| {
                let _ = import_target.update(app, |this, cx| {
                    this.submit_skill_add_github(cx);
                    cx.notify();
                });
            });
        }
        card = card
            .child(Input::new(&self.skill_add_github_input).cleanable(true))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(self.lang, "skillAddGithubHint")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(back)
                    .child(import),
            );
        card
    }
}
