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

/// 下拉项被点中时调用的回调；`SelectOption` 各处共用这一种形状。
pub(crate) type SelectPick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 下拉里的一项：写什么、当前是不是它、点了做什么。
///
/// `pick` 用 `Rc<dyn Fn>` 而不是泛型，是因为两个调用点带的选择集不同（外观三档、
/// 语言六档），而菜单项自己要求 `Fn + 'static`。
pub(crate) struct SelectOption {
    pub(crate) label: String,
    pub(crate) active: bool,
    pub(crate) pick: SelectPick,
}

/// 页面上的一枚下拉按钮：收起时写着当前值，右边一个 ▾，点开是选项列表。
///
/// 顶栏右侧的外观 / 语言两枚、页面里的筛选与表单下拉都用这一枚：按内容宽度、
/// 菜单统一走 `fill_menu`，所以全窗不会长出两种下拉。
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
    // 320px 与 `composer` 技能下拉、`mcp_modal` 的滚动块同一个高度。宽度
    // 也封在 320：俄语长编辑方式在 240 下会被截成省略号（ADR-229）。
    let menu = menu
        .min_w(px(176.))
        .max_w(px(320.))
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
