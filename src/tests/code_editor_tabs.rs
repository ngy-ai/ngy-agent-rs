//! 编辑区页签条的 folder 样式：页签条本身与紧贴着的面包屑底色。

#[test]
fn editor_tab_strip_uses_the_folder_variant_and_continues_into_the_content() {
    let tabs = include_str!("../pages/code/editor_tabs.rs");
    let strip = tabs
        .find("TabBar::new(\"code-tabs-strip\")")
        .expect("编辑区页签条由 editor_tabs 画出");
    let after = &tabs[strip..];
    let folder = after
        .find(".folder()")
        .expect("编辑区页签条要使用 gpui-kit 的 folder 样式");
    let track = after.find(".track_scroll").expect("页签条要跟踪横向滚动");
    assert!(folder < track, "folder 样式要直接设在 TabBar 上");

    let bar = tabs.find("let mut bar = h_flex()").expect("页签条外框");
    let bar_end = tabs[bar..]
        .find(".child(tabs)")
        .map(|offset| bar + offset)
        .expect("外框要挂上 TabBar");
    let bar_source = &tabs[bar..bar_end];
    assert!(
        !bar_source.contains("border_b_1()") && !bar_source.contains(".pt_1()"),
        "folder 选中页签自带顶部留白和底部曲线，外框不能再加顶边距或横贯底部的边框"
    );

    let crumbs = include_str!("../pages/code/breadcrumbs.rs");
    let crumbs_bar = crumbs.find(".id(\"code-breadcrumbs\")").expect("面包屑条");
    let crumbs_end = crumbs[crumbs_bar..]
        .find(".child(trail)")
        .map(|offset| crumbs_bar + offset)
        .expect("面包屑条要挂上路径");
    assert!(
        crumbs[crumbs_bar..crumbs_end].contains(".bg(theme.tab_active)"),
        "面包屑紧贴在页签条下面，底色要跟选中页签的 tab_active 一致，曲线才能无缝接进内容区"
    );
}
