//! 侧栏脚下的两个下拉：外观与语言（ADR-063）。
//!
//! 收起时只有一行——「外观 · 深色」「语言 · 简体中文」——点开才是全部选项。
//! 上一版把六门语言摊成两行 chip（ADR-061 的理由是「下拉要弹出层、要焦点」），
//! 侧栏脚部因此被撑到五行、把德文和俄文挤到窗口边缘。六选一本来就该收起来：
//! 没换过语言的人一辈子不需要看见那六个名字。
//!
//! 打开方向固定在**上方**（`Anchor::BottomLeft`）：脚部贴着窗口底边，向下展开
//! 会掉到窗口外面。收起时显示的是当前值，所以「我现在是哪一档」不需要展开才知道。

use std::rc::Rc;

use crate::*;

/// 下拉里的一项：写什么、当前是不是它、点了做什么。
///
/// `pick` 用 `Rc<dyn Fn>` 而不是泛型，是因为两个调用点带的选择集不同（外观三档、
/// 语言六档），而菜单项自己要求 `Fn + 'static`。
pub(crate) struct SelectOption {
    pub(crate) label: String,
    pub(crate) active: bool,
    pub(crate) pick: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
}

/// 页面上的一枚下拉按钮：收起时写着当前值，右边一个 ▾，点开是选项列表。
///
/// 与 `dropdown_row` 的区别只有样式和展开方向：侧栏脚部占满一行、向上展开
/// （它贴着窗口底边），页面里的这一枚按内容宽度、向**下**展开。菜单本身是同一段
/// 代码（`fill_menu`），所以两处不会长成两种下拉。
/// `id` 接 `impl Into<SharedString>`：黑名单表单的每个参数行各有一枚下拉，编号随行下标
/// 拼在 id 里（`deny-field-0` …），与另外几处固定的一枚共用一个入口。
pub(crate) fn dropdown_button(
    id: impl Into<SharedString>,
    label: String,
    options: Vec<SelectOption>,
    anchor: Anchor,
) -> AnyElement {
    let options = Rc::new(options);
    let id: SharedString = id.into();
    Button::new(id)
        .outline()
        .compact()
        .text_xs()
        .label(label)
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(anchor, move |menu, _, _| fill_menu(menu, &options))
        .into_any_element()
}

/// 把选项装进菜单。菜单每次展开都会重跑 builder（关闭时清空、再打开时重建），
/// 所以选项集要能被借用多次；调用点用 `Rc` 让每项的回调只克隆一个句柄。
fn fill_menu(menu: PopupMenu, options: &Rc<Vec<SelectOption>>) -> PopupMenu {
    // 工具名下二十多项，不设上限就一路铺到窗口外把弹窗遮住（2026-12-15）。
    // `PopupMenu` 的 `max_h` 只在 `scrollable` 为真时才生效（渲染处被
    // `when(self.scrollable, ..)` 包着，滚动条也一并由它挂），两个要一起给；
    // 320px 与 `composer` 技能下拉、`mcp_modal` 的滚动块同一个高度。
    let menu = menu
        .min_w(px(176.))
        .max_w(px(240.))
        .max_h(px(320.))
        .scrollable(true);
    let mut menu = menu;
    for option in options.iter() {
        let pick = option.pick.clone();
        menu = menu.item(
            PopupMenuItem::new(option.label.clone())
                .checked(option.active)
                .on_click(move |event, window, cx| pick(event, window, cx)),
        );
    }
    menu
}

/// 一行下拉：左边标签 + 当前值，右边一个 ▾，点开是选项列表。
pub(crate) fn dropdown_row(
    theme: &Theme,
    id: &'static str,
    label: &str,
    value: String,
    options: Vec<SelectOption>,
) -> AnyElement {
    // 菜单每次展开都会重跑 builder（关闭时清空、再打开时重建），所以选项集要能
    // 被借用多次；`Rc` 让每项的回调只克隆一个句柄。
    let options = Rc::new(options);
    Button::new(id)
        .ghost()
        .compact()
        .w_full()
        .text_xs()
        .text_color(theme.muted_foreground)
        .label(format!("{label} · {value}"))
        .dropdown_caret(true)
        // 向上展开：脚部就在窗口底边（见文件头）。
        .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
            fill_menu(menu, &options)
        })
        .into_any_element()
}
