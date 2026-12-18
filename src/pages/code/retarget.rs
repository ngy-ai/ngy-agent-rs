//! 工作台停靠编辑区换工作区（ADR-185）：根目录与文件树换掉，编辑区页签留下。
//!
//! 停靠编辑区与右侧资源管理面板共用 `CodeMode`；切换工作区原来的路径是先
//! `release_code_context` 再重建，页签（含未保存内容）会一起消失。这里只换
//! 工作区绑定与文件树，编辑区页签原样保留。整页编程模式有自己的入口
//! （`open_code_mode`），不走这条路径。
//!
//! 旧工作区的页签转成绝对路径，之后保存 / 重新打开按 ADR-181 的工作区外页签
//! 处理；不转的话，保存会按新根拼出同名路径，写进另一个工作区。

use super::{CodeExplorer, CodeView};
use crate::*;

impl CodeMode {
    /// 把旧根下的页签、当前页签和媒体会话的路径都转成绝对路径；
    /// 工作区外页签与没有旧根的上下文保持原样。
    pub(crate) fn retarget_tab_paths(&mut self, old_root: &Path) {
        for tab in &mut self.tabs {
            if code_tab_is_untitled(tab) || code_tab_is_web(tab) {
                continue;
            }
            tab.path = code_tab_path_after_workspace_change(old_root, &tab.path);
            if !tab.checkpoint_view {
                tab.key = tab.path.clone();
            }
        }
        if let Some(active) = self.active_tab.as_deref() {
            let preserved_key = self.tabs.iter().any(|tab| {
                (tab.checkpoint_view || code_tab_is_untitled(tab) || code_tab_is_web(tab))
                    && tab.key == active
            });
            if !preserved_key {
                self.active_tab = Some(code_tab_path_after_workspace_change(old_root, active));
            }
        }
        if let Some(session) = self.media.as_mut() {
            session.path = code_tab_path_after_workspace_change(old_root, &session.path);
        }
    }
}

impl Shell {
    /// 任务台切到另一个工作区：只换根、文件树、搜索与版本控制，编辑区页签
    /// （含未保存内容）原样留着。解析新根失败时不动任何状态，调用方把错误写进
    /// `dock_note`。
    pub(crate) fn retarget_docked_code_workspace(
        &mut self,
        workspace_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(workspace) = self
            .data
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == workspace_id)
            .cloned()
        else {
            return Err(tr(self.lang, "workspaceListEmpty").to_string());
        };
        let base = std::env::current_dir().unwrap_or_else(|_| self.policy_root.clone());
        let root =
            code_rs::workspace_root(&workspace.root_path, &base).map_err(|error| error.detail)?;

        // 旧根下的页签先改成绝对路径，再换根：保存与重读从此不再依赖当前根。
        if let Some(old_root) = self.code.root.clone() {
            self.code.retarget_tab_paths(&old_root);
        }
        // 实时预览只服务工作区内的相对路径（ADR-219）：换根后旧页签变成
        // 工作区外绝对路径，停掉旧监视器并退回缓冲区 HTML 预览。
        self.code.live_preview = None;
        self.code.live_preview_shared.clear_buffers();
        self.code.live_preview_reload_gen = self.code.live_preview_reload_gen.wrapping_add(1);
        for tab in &mut self.code.tabs {
            if tab.open_mode == CodeOpenMode::LivePreview {
                tab.open_mode = CodeOpenMode::HtmlPreview;
            }
        }

        // 旧根的搜索、git 与终端结果一律作废；编辑区与媒体会话留下。
        self.code.search_gen += 1;
        self.code.git_generation += 1;
        self.code.terminal_generation += 1;
        if let Some(session) = self.code.terminal.as_mut() {
            session.terminal.close();
        }
        self.code.terminal = None;
        self.code.terminal_error = None;
        self.code.terminal_open = false;
        self.code.search = None;
        self.code.search_error = None;
        self.code.search_busy = false;
        let lang = self.lang;
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr(lang, "codeSearchPlaceholder")));
        let search_subscription = cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.run_code_search(cx);
            }
            cx.notify();
        });
        self.code.search_input = Some(search_input);
        self.code.search_subscription = Some(search_subscription);
        self.code.git = None;
        self.code.git_busy = false;
        self.code.git_error = None;
        self.code.git_collapsed.clear();
        self.code.prompt = None;
        self.code.delete_pending = None;
        self.code.outside_prompt = None;
        self.code.file_error = None;
        self.code.notice = None;

        self.code.workspace_id = workspace.workspace_id.clone();
        self.code.workspace_name = workspace.name.clone();
        self.code.root_path = workspace.root_path.clone();
        self.code.root = Some(root.clone());
        self.code.view = CodeView::Explorer;
        self.code.explorer = CodeExplorer::default();
        match code_rs::read_tree(&root, "") {
            Ok(listing) => {
                self.code
                    .explorer
                    .children
                    .insert(String::new(), listing.entries);
            }
            Err(error) => self.code.explorer.error = Some(error.detail),
        }
        eprintln!(
            "[code] retarget docked workspace={} name={} root={} tabs={}",
            workspace.workspace_id,
            workspace.name,
            root.display(),
            self.code.tabs.len()
        );
        cx.notify();
        Ok(())
    }
}
