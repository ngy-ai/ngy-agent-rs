/// 走查入口覆盖所有需要逐页实拍的管理页，避免为了截图临时改源码。
#[test]
fn ngy_page_hook_reaches_every_management_page() {
    let construct = include_str!("../shell/construct.rs");
    for needle in [
        "\"overview\" => Some(Page::Overview)",
        "\"tasks\" => Some(Page::Tasks)",
        "\"workspaces\" => Some(Page::Workspaces)",
        "\"agents\" => Some(Page::Agents)",
        "\"schedules\" => Some(Page::Schedules)",
        "\"tools\" => Some(Page::Tools)",
        "\"skills\" => Some(Page::Skills)",
        "\"memories\" => Some(Page::Memories)",
        "\"mcp\" => Some(Page::Mcp)",
        "\"models\" => Some(Page::Models)",
        "\"providers\" => Some(Page::Providers)",
        "\"config\" => Some(Page::Config)",
        "\"policies\" => Some(Page::Permissions)",
        "\"deny\" | \"denylist\" => Some(Page::Denylist)",
        "\"appearance\" => Some(Page::Appearance)",
    ] {
        assert!(construct.contains(needle), "missing NGY_PAGE arm: {needle}");
    }
}
