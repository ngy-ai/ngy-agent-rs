//! 搜索面板：查询框（回车 / 按钮触发）在后台扫描工作区，结果按文件分组，
//! 点一条命中打开那个文件。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;

use crate::*;

impl Shell {
    pub(crate) fn run_code_search(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.code.search_input.clone() else {
            return;
        };
        let query = input.read(cx).value().trim().to_string();
        if query.is_empty() {
            // 源 `CodeSearchPanel`：空查询直接返回，保留上一次结果。
            return;
        }
        let Some(root) = self.code.root.clone() else {
            return;
        };
        self.code.search_gen += 1;
        let generation = self.code.search_gen;
        self.code.search_busy = true;
        self.code.search_error = None;
        eprintln!("[code] search query={query:?} root={}", self.code.root_path);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    code_rs::search_files(&root, &query, code_rs::DEFAULT_SEARCH_RESULTS)
                })
                .await;
            if let Some(shell) = this.upgrade() {
                shell.update(cx, |this, cx| {
                    if this.code.search_gen != generation || this.code.root.is_none() {
                        return;
                    }
                    this.code.search_busy = false;
                    match result {
                        Ok(response) => {
                            eprintln!(
                                "[code] search matches={} truncated={}",
                                response.matches.len(),
                                response.truncated
                            );
                            this.code.search = Some(response);
                            this.code.search_error = None;
                        }
                        Err(error) => {
                            this.code.search = None;
                            this.code.search_error = Some(error.detail);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn code_search_panel(&self, cx: &mut Context<Self>, theme: &Theme) -> AnyElement {
        let lang = self.lang;
        let weak = cx.weak_entity();
        let search_target = weak;
        let query_empty = self
            .code
            .search_input
            .as_ref()
            .map(|input| input.read(cx).value().trim().is_empty())
            .unwrap_or(true);
        let mut header = h_flex()
            .items_center()
            .justify_between()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(lang, "codeViewSearch")),
            );
        // 源面板标题右侧是命中总数（不是分组数）；没有结果时不画。
        if let Some(response) = &self.code.search {
            header = header.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(response.matches.len().to_string()),
            );
        }
        let mut panel = v_flex().size_full().min_h(px(0.)).child(header);
        if let Some(input) = &self.code.search_input {
            let button = Button::new("code-search-action")
                .ghost()
                .compact()
                .icon(IconName::Search)
                .label(if self.code.search_busy {
                    tr(lang, "codeSearching")
                } else {
                    tr(lang, "codeSearchAction")
                })
                .disabled(self.code.search_busy || query_empty)
                .on_click(move |_, _, cx| {
                    let target = search_target.clone();
                    let _ = target.update(cx, |this, cx| {
                        this.run_code_search(cx);
                    });
                });
            panel = panel.child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .pb_2()
                    .flex_shrink_0()
                    .child(Input::new(input).flex_1().min_w(px(0.)))
                    .child(button),
            );
        }
        let body: AnyElement = if self.code.search_busy {
            v_flex()
                .p_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeSearching")),
                )
                .into_any_element()
        } else if let Some(error) = &self.code.search_error {
            v_flex()
                .p_2()
                .child(div().text_xs().text_color(theme.red).child(error.clone()))
                .into_any_element()
        } else if let Some(response) = &self.code.search {
            if response.matches.is_empty() {
                v_flex()
                    .p_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(lang, "codeSearchNoResults")),
                    )
                    .into_any_element()
            } else {
                self.code_search_results(cx, theme, response)
            }
        } else {
            v_flex()
                .p_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, "codeSearchHint")),
                )
                .into_any_element()
        };
        panel
            .child(
                div()
                    .id("code-search-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    fn code_search_results(
        &self,
        cx: &mut Context<Self>,
        theme: &Theme,
        response: &code_rs::CodeSearchResponse,
    ) -> AnyElement {
        let lang = self.lang;
        let groups = code_search_groups(response);
        let mut list = v_flex().p_1().gap_2().w_full();
        // 源把截断提示放在分组列表前面。
        if response.truncated {
            list = list.child(
                div()
                    .px_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "codeSearchTruncated")),
            );
        }
        for (path, hits) in groups {
            let weak = cx.weak_entity();
            let file_target = weak;
            let file_path = path.clone();
            let first_line = hits
                .iter()
                .find(|hit| hit.line > 0)
                .map(|hit| hit.line)
                .unwrap_or(0);
            let mut group = v_flex().gap(px(1.)).w_full().child(
                h_flex()
                    .id(SharedString::from(format!("code-search-file-{path}")))
                    .items_center()
                    .gap_1()
                    .px_1()
                    .py(px(2.))
                    .rounded_md()
                    .child(
                        Icon::new(IconName::FileText)
                            .size(px(12.))
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(path.clone()),
                    )
                    .click(theme, move |_, window, app| {
                        let target = file_target.clone();
                        let path = file_path.clone();
                        let _ = target.update(app, |this, cx| {
                            this.open_code_file_at_line(&path, first_line, window, cx);
                            cx.notify();
                        });
                    }),
            );
            for hit in hits {
                let weak = cx.weak_entity();
                let hit_target = weak;
                let hit_path = hit.path.clone();
                group = group.child(
                    h_flex()
                        .id(SharedString::from(format!(
                            "code-search-hit-{}-{}",
                            hit.path, hit.line
                        )))
                        .items_center()
                        .gap_2()
                        .px_1()
                        .py(px(2.))
                        .rounded_md()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(hit.line.to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_xs()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(hit.text.clone()),
                        )
                        .click(theme, move |_, window, app| {
                            let target = hit_target.clone();
                            let path = hit_path.clone();
                            let line = hit.line;
                            let _ = target.update(app, |this, cx| {
                                this.open_code_file_at_line(&path, line, window, cx);
                                cx.notify();
                            });
                        }),
                );
            }
            list = list.child(group);
        }
        list.into_any_element()
    }
}
