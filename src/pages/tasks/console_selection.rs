//! Pure selection helpers for the task console's workspace / session tree.
//! Split from `actions.rs` so the action methods stay under the file-size rule.

use crate::*;

/// 源 `latestTaskId(list)`：任务列表按创建顺序排，最后一条就是最新的一轮。
pub(crate) fn latest_task_id<'a>(tasks: &'a [Task], session_id: Option<&str>) -> Option<&'a str> {
    let session_id = session_id?;
    tasks
        .iter()
        .rev()
        .find(|task| task.session_id.as_deref() == Some(session_id))
        .map(|task| task.task_id.as_str())
}

/// 任务在已排序列表里的页码（1-based）；搜索把选中项过滤掉时返回 `None`。
pub(crate) fn page_of_task(tasks: &[&Task], task_id: &str, page_size: usize) -> Option<usize> {
    tasks
        .iter()
        .position(|task| task.task_id == task_id)
        .map(|index| index / page_size + 1)
}

/// 工作区要绑定的会话：源 `ensureWorkspaceSession` 取该工作区 `updated_at`
/// 最新的那条；一条都没有时返回 `None`，由调用方写一条空会话。时间戳照库里的
/// 原文比（ADR-014），不经过时间解析。
pub(crate) fn newest_workspace_session<'a>(
    sessions: &'a [Session],
    workspace_id: &str,
) -> Option<&'a Session> {
    sessions
        .iter()
        .filter(|session| session.workspace_id.as_deref() == Some(workspace_id))
        .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
}

/// 恢复会话时该折起哪些工作区组（ADR-170）：`keep` 是会话所属工作区，只有它留着展开；
/// `None` 表示会话在「任务」组（无归属），那就一个工作区也不留。纯函数，边界可单测。
pub(crate) fn folded_workspaces_for(workspaces: &[Workspace], keep: Option<&str>) -> Vec<String> {
    workspaces
        .iter()
        .filter(|workspace| Some(workspace.workspace_id.as_str()) != keep)
        .map(|workspace| workspace.workspace_id.clone())
        .collect()
}

/// 恢复时哪一组可以留着展开（ADR-170）：会话在「任务」组就没有可留的；关闭时
/// 还展开着某条任务也一样——「如果是任务，就折叠所有工作区」，注意力在任务详情，
/// 不在会话树上。纯函数，两种读法都能钉在单测里。
pub(crate) fn kept_workspace_for_restore(
    session_workspace: Option<&str>,
    task_was_open: bool,
) -> Option<&str> {
    if task_was_open {
        None
    } else {
        session_workspace
    }
}

/// 新建工作区的组头在会话列滚动容器里的子索引（ADR-171/248）。列标题、复制回执、
/// 列头与搜索框固定在滚动容器之外，滚动区里只有每个工作区的组头（其后才是该组
/// 展开的会话行）。新建发生在未 scoped 且列表非空时，且其它组都已折起，所以每个
/// 前序工作区只占一行。目标不在列表里返回 `None`。
pub(crate) fn workspace_header_child_index(
    workspaces: &[Workspace],
    target: &str,
) -> Option<usize> {
    workspaces
        .iter()
        .position(|workspace| workspace.workspace_id == target)
}
