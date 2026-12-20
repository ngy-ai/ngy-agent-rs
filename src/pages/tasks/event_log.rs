//! 任务日志的分页、类别过滤、内容搜索与展开 / 折叠（ADR-273），移植
//! `EventTimeline.jsx` 的状态与 `eventFilter.js` 的纯函数。
//!
//! 分页按源 `list_events_paginated`（每页 30 条，`ORDER BY id ASC`）；过滤与
//! 搜索只作用于已加载的页，与源前端一致。payload 仍按需读：默认展开的事件
//! （运行中的 `llm_response` 或 `collapsed = false`）与用户展开的事件才读 `data`。

use crate::events::{
    EventCategoryCount, build_event_search_text, collect_event_categories, filter_events,
    normalize_category, normalize_query,
};
use crate::*;

/// `EVENT_PAGE_SIZE` from `App.jsx`: thirty events per page.
pub(crate) const EVENT_PAGE_SIZE: usize = 30;

/// `defaultCollapsed` from `EventTimeline.jsx`: while a task is in flight its
/// `llm_response` opens on arrival; everything else follows the stored
/// `collapsed` flag.
pub(crate) fn default_event_collapsed(event: &EventMeta, running: bool) -> bool {
    if running && normalize_category(&event.category) == "llm_response" {
        return false;
    }
    event.collapsed
}

impl Shell {
    pub(crate) fn default_event_collapsed(&self, event: &EventMeta) -> bool {
        default_event_collapsed(event, self.selected_task_running())
    }

    pub(crate) fn event_is_expanded(&self, event: &EventMeta) -> bool {
        match self.event_collapsed.get(&event.event_id) {
            Some(collapsed) => !*collapsed,
            None => !self.default_event_collapsed(event),
        }
    }

    fn event_is_expanded_by_id(&self, event_id: &str) -> bool {
        match self.events.iter().find(|event| event.event_id == event_id) {
            Some(event) => self.event_is_expanded(event),
            None => self
                .event_collapsed
                .get(event_id)
                .is_some_and(|collapsed| !*collapsed),
        }
    }

    /// 切换一个事件的详情：展开时读 payload 并选默认页签，收起只记状态。
    pub(crate) fn toggle_event_detail(&mut self, event_id: String) {
        if self.event_is_expanded_by_id(&event_id) {
            self.event_collapsed.insert(event_id.clone(), true);
            if self.event_fullscreen.as_deref() == Some(event_id.as_str()) {
                self.event_fullscreen = None;
            }
            return;
        }
        self.event_collapsed.insert(event_id.clone(), false);
        self.ensure_event_data(&event_id);
        self.ensure_event_tab(&event_id);
        self.reasoning_translation.show_translation = true;
    }

    /// 清空日志页的全部状态（切换任务时调用）。
    pub(crate) fn reset_event_log_state(&mut self) {
        self.events.clear();
        self.events_total = 0;
        self.events_next_offset = 0;
        self.events_has_more = false;
        self.event_filter_categories.clear();
        self.event_filter_query.clear();
        self.event_filter_menu_open = false;
        self.event_filter_reset_pending = true;
        self.event_search_index.clear();
        self.event_collapsed.clear();
        self.event_data.clear();
        self.event_json.clear();
        self.event_tabs.clear();
        self.event_raw_editors.clear();
        self.event_fullscreen = None;
        self.event_text_overrides.clear();
        self.event_text_expanded.clear();
        self.event_clean = None;
    }

    /// 读第一页（源 `loadEvents(taskId, reset = true)`）。
    pub(crate) fn load_events_first_page(&mut self, task_id: &str) {
        let page = match &self.store {
            Some(store) => match store.list_events_paginated(task_id, 0, EVENT_PAGE_SIZE) {
                Ok(page) => page,
                Err(error) => {
                    self.error = Some(trf(
                        self.lang,
                        "guiLoadEventsFailed",
                        &[&error.to_string()],
                    ));
                    dao_rs::EventPage {
                        items: Vec::new(),
                        total: 0,
                        next_offset: 0,
                        has_more: false,
                    }
                }
            },
            None => dao_rs::EventPage {
                items: Vec::new(),
                total: 0,
                next_offset: 0,
                has_more: false,
            },
        };
        self.events = page.items;
        self.events_total = page.total;
        self.events_next_offset = page.next_offset;
        self.events_has_more = page.has_more;
        self.ensure_default_expanded_events();
    }

    /// 加载下一页并追加（源 `loadEvents(target, reset = false)`）。
    pub(crate) fn load_more_events(&mut self) {
        if !self.events_has_more {
            return;
        }
        let Some(task_id) = self.selected_task.clone() else {
            return;
        };
        self.append_events_page(&task_id);
    }

    /// 从 `events_next_offset` 读一页并追加去重：既是「加载更多」按钮，也是运行中
    /// live 更新到达后的增量读取（源 `loadEvents(taskId, false)` 用 `nextOffsetRef`）。
    pub(crate) fn append_events_page(&mut self, task_id: &str) {
        let offset = self.events_next_offset;
        let page = match &self.store {
            Some(store) => match store.list_events_paginated(task_id, offset, EVENT_PAGE_SIZE) {
                Ok(page) => page,
                Err(error) => {
                    self.error = Some(trf(
                        self.lang,
                        "guiLoadEventsFailed",
                        &[&error.to_string()],
                    ));
                    return;
                }
            },
            None => return,
        };
        let existing: HashSet<String> = self
            .events
            .iter()
            .map(|event| event.event_id.clone())
            .collect();
        let new_items: Vec<EventMeta> = page
            .items
            .into_iter()
            .filter(|event| !existing.contains(&event.event_id))
            .collect();
        if !self.event_search_index.is_empty() {
            for event in &new_items {
                self.ensure_event_data(&event.event_id);
                let text = build_event_search_text(
                    &event.title,
                    &event.category,
                    self.event_json.get(&event.event_id),
                );
                self.event_search_index
                    .insert(event.event_id.clone(), text);
            }
        }
        self.events.extend(new_items);
        self.events_total = page.total;
        self.events_next_offset = page.next_offset;
        self.events_has_more = page.has_more;
        self.ensure_default_expanded_events();
    }

    /// 默认展开的事件（运行中的 `llm_response`、`collapsed = false`）提前读好
    /// payload，渲染时才能直接画出详情。
    fn ensure_default_expanded_events(&mut self) {
        let ids: Vec<String> = self
            .events
            .iter()
            .filter(|event| {
                !self.event_collapsed.contains_key(&event.event_id)
                    && !self.default_event_collapsed(event)
            })
            .map(|event| event.event_id.clone())
            .collect();
        for id in ids {
            self.ensure_event_data(&id);
            self.ensure_event_tab(&id);
        }
    }

    /// 按需读一个事件的 payload，缓存到 `event_data` / `event_json`。
    pub(crate) fn ensure_event_data(&mut self, event_id: &str) {
        if self.event_data.contains_key(event_id) {
            return;
        }
        let data = match &self.store {
            Some(store) => match store.get_event_data(event_id) {
                Ok(Some(data)) => Some(data),
                Ok(None) => None,
                Err(error) => {
                    self.error = Some(trf(
                        self.lang,
                        "guiLoadEventsFailed",
                        &[&error.to_string()],
                    ));
                    None
                }
            },
            None => None,
        };
        if let Some(data) = data {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&data) {
                self.event_json.insert(event_id.to_string(), json);
            }
            self.event_data.insert(event_id.to_string(), data);
        }
    }

    /// 首次展开一个事件时决定默认页签：有深度思考则看深度思考，否则友好展示。
    pub(crate) fn ensure_event_tab(&mut self, event_id: &str) {
        if self.event_tabs.contains_key(event_id) {
            return;
        }
        let tab = if self.has_reasoning(event_id) {
            EventTab::Reasoning
        } else {
            EventTab::Friendly
        };
        self.event_tabs.insert(event_id.to_string(), tab);
    }

    /// 搜索框变化（`EventFilterBar` 的受控 input）：同步过滤词，第一次非空时
    /// 按当前已加载的事件建索引（源 `useMemo(buildEventSearchIndex(events))`）。
    pub(crate) fn on_event_filter_query_changed(&mut self, cx: &mut Context<Self>) {
        self.event_filter_query = self
            .event_filter_search
            .read(cx)
            .value()
            .trim()
            .to_string();
        if !normalize_query(&self.event_filter_query).is_empty() {
            self.ensure_event_search_index();
        }
        cx.notify();
    }

    /// 切换任务时清空搜索框文本：`select_task` 没有窗口参数，留到下一帧
    /// `render` 里用 `InputState::set_value` 处理。
    pub(crate) fn apply_event_filter_reset(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.event_filter_reset_pending {
            return;
        }
        self.event_filter_reset_pending = false;
        self.event_filter_search
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    pub(crate) fn ensure_event_search_index(&mut self) {
        let pending: Vec<(String, String, String)> = self
            .events
            .iter()
            .filter(|event| !self.event_search_index.contains_key(&event.event_id))
            .map(|event| {
                (
                    event.event_id.clone(),
                    event.title.clone(),
                    event.category.clone(),
                )
            })
            .collect();
        for (event_id, title, category) in pending {
            self.ensure_event_data(&event_id);
            let text =
                build_event_search_text(&title, &category, self.event_json.get(&event_id));
            self.event_search_index.insert(event_id, text);
        }
    }

    pub(crate) fn toggle_event_category(&mut self, category: &str) {
        if let Some(index) = self
            .event_filter_categories
            .iter()
            .position(|item| item == category)
        {
            self.event_filter_categories.remove(index);
        } else {
            self.event_filter_categories.push(category.to_string());
        }
    }

    pub(crate) fn select_all_event_categories(&mut self) {
        self.event_filter_categories = self
            .event_categories()
            .into_iter()
            .map(|item| item.category)
            .collect();
    }

    pub(crate) fn clear_event_categories(&mut self) {
        self.event_filter_categories.clear();
    }

    /// 展开 / 折叠全部：只作用于过滤后可见的事件（源 `setAllCollapsed`）。
    pub(crate) fn set_all_events_collapsed(&mut self, collapsed: bool) {
        let ids: Vec<String> = self
            .visible_events()
            .into_iter()
            .map(|event| event.event_id.clone())
            .collect();
        for id in ids {
            self.event_collapsed.insert(id.clone(), collapsed);
            if !collapsed {
                self.ensure_event_data(&id);
                self.ensure_event_tab(&id);
            }
        }
    }

    pub(crate) fn visible_events(&self) -> Vec<&EventMeta> {
        let selected: HashSet<String> = self.event_filter_categories.iter().cloned().collect();
        filter_events(
            &self.events,
            &selected,
            &self.event_filter_query,
            &self.event_search_index,
        )
    }

    pub(crate) fn event_categories(&self) -> Vec<EventCategoryCount> {
        collect_event_categories(&self.events)
    }
}
