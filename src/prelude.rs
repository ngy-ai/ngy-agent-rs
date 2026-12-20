//! Everything the window used to import at the top of `main.rs`.
//!
//! One place, because the modules below all need the same names: each of
//! them starts with `use crate::*`, and that glob reaches these re-exports.
//! Keeping the list here is also what stops a page from inventing a second
//! path to a type the rest of the window spells one way.

pub(crate) use crate::i18n::{Lang, tr, trf};
pub(crate) use chrono::Local;
pub(crate) use dao_rs::{
    Agent, AgentsMdConfig, EventMeta, MaxStepsConfig, McpServer, Memory, MemoryConfig, Model,
    PermissionModeConfig, Provider, RetentionConfig, Schedule, ScheduleRun, Session, Task,
    ToolParam, ToolSpec, TranslationConfig, WebBackendConfig, WebEnv, Workspace,
};
pub(crate) use gpui_kit::component::button::{Button, ButtonVariants};
pub(crate) use gpui_kit::component::checkbox::Checkbox;
pub(crate) use gpui_kit::component::Icon;
pub(crate) use gpui_kit::component::input::{
    Editor, EditorState, Input, InputEvent, InputState, Textarea, TextareaState,
};
pub(crate) use gpui_kit::component::menu::{
    ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem,
};
pub(crate) use gpui_kit::component::resizable::{HandleEdge, resize_handle};
pub(crate) use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
pub(crate) use gpui_kit::component::sidebar::{
    Sidebar, SidebarCollapsible, SidebarGroup, SidebarMenuItem, SidebarToggleButton,
};
pub(crate) use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, h_flex, v_flex};
pub(crate) use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Axis, Bounds, ClickEvent, ClipboardItem, Context, Div,
    Entity, ExternalPaths, FontWeight, ImageFormat, InteractiveElement, IntoElement, Keystroke,
    ParentElement as _, Render, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement,
    Styled, Subscription, TaskExt as _, TitlebarOptions, WeakEntity, Window, WindowAppearance,
    WindowBounds, WindowOptions, div, px, size,
};
pub(crate) use gpui_kit::prelude::FluentBuilder as _;
pub(crate) use policy_rs::deny::{DenyArgumentDraft, DenyRule, DenyRuleDraft};
pub(crate) use policy_rs::permission::PermissionRule;
pub(crate) use skill_rs::Skill;
pub(crate) use std::collections::{HashMap, HashSet};
pub(crate) use std::path::{Path, PathBuf};
