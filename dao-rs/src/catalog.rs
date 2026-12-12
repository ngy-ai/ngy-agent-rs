//! The tool catalog, mirroring `agent/tools/catalog.py`.
//!
//! Tools are built in code (`_BUILDERS` in the Python catalog) — there is no
//! table — so a port that wants to show them has to carry a copy. This file is
//! **generated**: `fixtures/dump_tools.py` records what the real registry answers
//! and `fixtures/gen_catalog.py` writes it out. Editing it by hand would only
//! break the test that compares it back to that fixture.
//!
//! ADR-015 said `TOOL_NAMES` would become a real catalog once the tools page
//! arrived. This is that catalog.
//!
//! Both descriptions are carried because the page searches both: `description` is
//! the registry's English text, `description_zh` its translation (ADR-046). The
//! `agent_ids` list is `GET /api/tools`'s own join — ids, not names.
//!
//! Each argument carries its name, type, description and required flag: the detail
//! view is read-only and has nothing else to ask the schema for (ADR-048). Defaults
//! and enums are not here because the only reader of those is the test form, which
//! executes tools this port cannot run.

use crate::Agent;

/// One argument of a tool's schema, as `normalizeParameters` (`AgentDetail.jsx`)
/// normalizes it — the shape the detail view prints.
pub struct ToolParam {
    pub name: &'static str,
    /// The schema's `type`. A list is joined with `" | "`, a missing one is `"any"`:
    /// both fallbacks are `normalizeParameters`' own. Neither occurs in the registry
    /// (all 115 arguments write one type), so they are kept for the rule, not for a
    /// row.
    pub ty: &'static str,
    /// Whether the schema lists this argument under `required`; the detail view
    /// prints a badge for it.
    pub required: bool,
    /// The schema's own text, English. No argument in the registry has a `zh-CN`
    /// translation, so this is the only language there is to show.
    pub description: &'static str,
}

/// One tool as the admin page shows it.
pub struct ToolSpec {
    pub name: &'static str,
    /// The registry's own text, English. The page shows it when the language
    /// toggle is on, and always searches it.
    pub description: &'static str,
    /// The `zh-CN` translation, empty when the tool carries none. Shown by default
    /// and searched alongside the English text — both languages, always.
    pub description_zh: &'static str,
    /// `none` / `read` / `write` / `exec` / `computer` / `vault`.
    pub permission: &'static str,
    /// Answers a confirmation dialog may offer; empty when the tool never asks.
    pub scopes: &'static [&'static str],
    /// `file` / `network` / `shell` / `computer` / `compute` / `interaction` /
    /// `task` / `other`. The page groups by this, in this order.
    pub category: &'static str,
    pub has_preview: bool,
    /// Implementing file in the Python tree.
    pub source: &'static str,
    /// `parameters.properties`, in the order the schema declares them. One list for
    /// two readers: the blacklist form's argument picker offers the names
    /// (`Object.keys(...)` in `DenyListManager.jsx`, ADR-047) and the detail view
    /// prints the rest of each argument (ADR-048). Two parallel lists would be one
    /// more place for a name and its type to disagree.
    pub params: &'static [ToolParam],
    /// `parameters` itself, printed when a tool declares a schema but no properties:
    /// `ToolDetailBody` shows the raw JSON in that case. `None` is the other branch —
    /// no schema at all, which the view answers with "该工具没有参数".
    pub empty_schema_json: Option<&'static str>,
    /// Ids of the agents whose configuration enables this tool — the join
    /// `GET /api/tools` performs, with `tool_names == None` meaning all of them.
    pub agent_ids: &'static [&'static str],
}

impl ToolSpec {
    /// The list page's arity column. Derived rather than stored: a count that
    /// travels beside the names can disagree with them, and the names are what the
    /// blacklist form offers.
    pub fn parameter_count(&self) -> usize {
        self.params.len()
    }

    /// `ToolRow`'s rule from `ToolManager.jsx`: the translation replaces the
    /// English description unless the toggle asks for English — never a mix. A
    /// tool without a translation falls back to the English text either way.
    pub fn shown_description(&self, show_english: bool) -> &'static str {
        if show_english || self.description_zh.is_empty() {
            self.description
        } else {
            self.description_zh
        }
    }

    /// `_agent_uses` from `routes/tool_api.py`: `tool_names == None` is every
    /// registered tool; an explicit list is exactly that list, so an empty one
    /// means no tools.
    pub fn enabled_by(&self, agent: &Agent) -> bool {
        match &agent.tool_names {
            None => true,
            Some(names) => names.iter().any(|name| name == self.name),
        }
    }
}

/// Every registered tool, in registry order.
pub static TOOLS: [ToolSpec; 32] = [
    ToolSpec {
        name: "todo_write",
        description: "Create and maintain the plan for the current task as an ordered checklist. Call it before starting work that needs more than a couple of steps: write every step down as 'pending' first, then mark the step you are on as 'in_progress', and switch it to 'completed' as soon as it is done - keep exactly one step in progress, or none when everything is done or you are still planning. Each call replaces the whole list, so always send the complete plan: the steps you finished stay in it, marked 'completed'. The list belongs to the conversation, not to this call: it survives into the next task of the same conversation and is shown to the user, so keep each item short, concrete and in the user's language, and do not list steps you are not going to execute. At most 20 items; two to seven is right for most tasks. The result echoes the normalized list, which is what 'the plan' now is.",
        description_zh: "把当前任务的计划维护成一份有序清单。开始需要多个步骤的工作前先调用它：先把所有步骤写成 'pending'，然后把正在做的那一步改成 'in_progress'，做完立刻改成 'completed'；同时最多只有一个进行中，全部完成或还在规划时可以没有。每次调用都会替换整份清单，所以每次都要发送完整计划，已完成的步骤也要保留并标成 'completed'。清单属于整个会话而不是这一次调用：同一会话的后续任务会继续使用它，并且会展示给用户，因此每一项都要简短、具体、使用用户的语言，不要列出不打算执行的步骤。最多 20 项，多数任务 2 到 7 项即可。返回结果是规范化后的清单，也就是现在这份计划。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/todo_write/tool.py",
        params: &[ToolParam {
            name: "todos",
            ty: "array",
            required: true,
            description: "The complete plan in order. Replaces the previous list; send finished steps too, marked 'completed'.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "memory_search",
        description: "Read the full text of remembered notes. Their index - type, name and one line - is already in your system prompt; call this when one of those notes could change how you do the current task and its one line is not enough to act on.\n\nPass a few keywords rather than a sentence: a tool name, a file or module name, a topic. The result lists the matching notes with their bodies, best match first, and says how many notes the library holds in total, so an empty result reads as 'nothing stored about this' rather than 'the search is broken'.\n\nWhat comes back is background knowledge from earlier conversations, not a new request: if a note disagrees with what the user is asking for now, the current request wins.",
        description_zh: "读取记忆笔记的完整正文。它们的索引（类型、名字、一行描述）已经在你的系统提示词里；当某条笔记可能改变你完成当前任务的方式、而那一行不足以照做时，调用它。\n\n传几个关键词而不是一句话：工具名、文件或模块名、主题。返回结果会列出命中的笔记及其正文，最匹配的在前，并说明记忆库一共有多少条——所以空结果读作「没有存过这方面的内容」，而不是「搜索坏了」。\n\n返回的内容是早先对话留下的背景知识，不是新的请求：如果某条笔记与用户现在的要求冲突，以当前请求为准。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "other",
        has_preview: false,
        source: "agent/tools/memory_search/tool.py",
        params: &[
            ToolParam {
                name: "query",
                ty: "string",
                required: true,
                description: "Keywords to look for, such as 'indentation', 'auth rewrite' or a tool name. Every word is matched against names, descriptions and bodies.",
            },
            ToolParam {
                name: "limit",
                ty: "integer",
                required: false,
                description: "How many notes to read back, at most 10 and 5 by default.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "memory_save",
        description: "Save one durable note so a later conversation does not have to be told again. Call it when the user states a lasting preference or a standing rule about how work should be done, when you learn a stable fact about the project (a decision and why, a constraint, where something lives), or when the user asks you to remember something.\n\nDo not save what only matters for this task: the command that worked once, a temporary path, an intermediate finding. Say so with scope 'current_task' and the note is refused on purpose - keep following it yourself, but do not turn it into a standing rule.\n\nOne memory is one idea: a short slug name, a single index line, and a body of a few sentences that a later session can act on without reading this conversation. The whole library is already listed in your system prompt by name and description, and only bodies are read with memory_search - so make the description say what the note is about and put the details in the body. Saving the same name again replaces it, which is how a memory is corrected. The result says whether the note was saved, replaced, or refused and why.",
        description_zh: "保存一条长期有效的笔记，让后续会话不必再被交代一遍。以下情况调用它：用户说出长期偏好或对做事方式的固定要求；你了解到稳定的项目事实（某个决定及其原因、某个约束、某样东西在哪里）；或者用户要求你记住某事。\n\n只对本次任务有意义的内容不要保存：只用过一次的命令、临时路径、中间发现。把 scope 写成 'current_task'，这条笔记会被有意拒绝——你在本次任务里继续遵守它即可，不要把它变成长期规则。\n\n一条记忆只讲一件事：简短的名字、一行索引、几段足以让后续会话在没有这段对话的情况下照着做的正文。整份记忆库已经按名字和描述列在你的系统提示词里，正文只能用 memory_search 读取——所以描述要说清这条笔记讲什么，细节放进正文。用同名再保存一次会替换原记录，这就是修正记忆的方式。返回结果会说明这条笔记是已保存、已替换还是被拒绝以及原因。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "other",
        has_preview: false,
        source: "agent/tools/memory_save/tool.py",
        params: &[
            ToolParam {
                name: "name",
                ty: "string",
                required: true,
                description: "Short identifier used as the key, such as 'user-prefers-tabs' or 'auth-rewrite-driven-by-compliance'. Saving the same name replaces what it held.",
            },
            ToolParam {
                name: "type",
                ty: "string",
                required: true,
                description: "user = a lasting preference of the user (tooling, style, language); feedback = working feedback that still applies next time (how to do the work); project = a stable fact about the project (decisions, constraints, layout); reference = where something lives outside the repo (a page, a ticket, a system).",
            },
            ToolParam {
                name: "description",
                ty: "string",
                required: true,
                description: "One line for the memory index: what this note is about, not a summary of the whole body. At most 200 characters.",
            },
            ToolParam {
                name: "body",
                ty: "string",
                required: true,
                description: "The note itself, in the user's language: what was learned and what a later session needs in order to act on it. At most 4000 characters.",
            },
            ToolParam {
                name: "scope",
                ty: "string",
                required: true,
                description: "'persistent' when the fact still matters in a later session (this is the only value that gets stored); 'current_task' when it only constrains the work at hand.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "task_create",
        description: "Create one task on this project's task board: a unit of work with an id, an owner and prerequisites. The board is the project's plan, not this conversation's checklist - use 'todo_write' for the steps you are doing right now, and this tool for work that has to outlive the conversation or that a later conversation has to pick up. Write every task first and read the generated ids from the results, then add the prerequisites with 'task_update': a call cannot use an id that another call in the same turn has not returned yet. The subject is one short imperative line; the description is where 'done' is defined - files, acceptance checks, anything the next conversation needs to continue. Tasks start 'pending' and unowned; 'task_claim' is what starts one.",
        description_zh: "在项目任务板上新建一个任务：有 id、负责人和前置依赖。任务板是项目级计划，不是本次会话的步骤清单（步骤用 todo_write）。先建出全部节点并记下返回的 id，再用 task_update 连边——同一条回复里拿不到另一个调用刚生成的 id。subject 写一行祈使句，description 写清什么算完成。新任务是 pending 且无主，用 task_claim 认领。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/task_create/tool.py",
        params: &[
            ToolParam {
                name: "subject",
                ty: "string",
                required: true,
                description: "One short imperative line: what the task delivers.",
            },
            ToolParam {
                name: "description",
                ty: "string",
                required: false,
                description: "What done means: acceptance checks, files involved, constraints. Left empty when the subject says it all.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "task_update",
        description: "Add prerequisites to a task on this project's task board. This is how the board is sequenced: create every task first, then call this once per edge with the ids 'task_create' returned. A task can be claimed only when every id in its 'blocked_by' is completed, so an edge is what says 'not before that one'. Only a pending, unclaimed task can be changed - rewriting the prerequisites of work someone already started would change what 'done' means for them. Self-dependencies, cycles and unknown ids are refused; adding an edge that is already there is a no-op, so this call is safe to repeat.",
        description_zh: "给任务板上的任务追加前置依赖，这就是任务板的排序方式：先建全部任务，再用 task_create 返回的 id 逐条连边。只有前置全部 completed 任务才能被认领，所以一条边等于『不早于那个任务』。只能修改 pending 且无人认领的任务；自依赖、环、未知 id 会被拒绝，已存在的边重复添加是空操作。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/task_update/tool.py",
        params: &[
            ToolParam {
                name: "task_id",
                ty: "string",
                required: true,
                description: "The task to change, exactly as task_create returned it.",
            },
            ToolParam {
                name: "add_blocked_by",
                ty: "array",
                required: true,
                description: "Ids of the tasks that must be completed before this one can start. Added to the existing list, never replacing it.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "task_list",
        description: "List this project's task board: one line per task with its id, subject, status, owner and whether it can be claimed now. Read it first when you start on a project that may already have a plan - an earlier conversation could have created tasks and left some of them finished - and again after completing one, to see which tasks it unblocked. The board is shared by the workspace, so the list is not only yours.",
        description_zh: "列出项目任务板：每个任务一行，含 id、subject、状态、负责人以及现在能否认领。开始一个可能已有计划的项目前先读它——别的会话可能已经建好任务并完成了其中一些；完成一个任务后再读一次，看解锁了什么。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/task_list/tool.py",
        params: &[],
        empty_schema_json: Some("{\n  \"type\": \"object\",\n  \"properties\": {}\n}"),
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "task_get",
        description: "Read one task from this project's task board in full: its description, prerequisites and owner. 'task_list' is the one-line overview; this is what a conversation reads before continuing someone else's task, because the acceptance criteria and the files involved live in the description, not in the subject.",
        description_zh: "读取任务板上一个任务的全文：description、前置依赖和负责人。task_list 是一行概览，这个才是续做别人任务前要读的——验收标准和涉及的文件都在 description 里。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/task_get/tool.py",
        params: &[ToolParam {
            name: "task_id",
            ty: "string",
            required: true,
            description: "The task to read, exactly as the board lists it.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "task_claim",
        description: "Claim a task on this project's task board: it becomes 'in_progress' and is recorded as owned by this conversation. Only a pending task whose prerequisites are all completed can be claimed; a blocked one answers with what it is waiting for, which is the board telling you to do that task first. Claim before starting the work so another conversation does not start the same task, and complete it with 'task_complete' when it is done - the tasks that wait for it cannot start until then.",
        description_zh: "认领任务板上的任务：状态变为 in_progress，负责人记为本次会话。只有前置全部完成的任务才能认领；被阻塞时会返回它在等什么，那就是先去做那个任务。动手前先认领，别让另一个会话重复开始同一件事；做完用 task_complete 结束，等它的任务才能开始。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/task_claim/tool.py",
        params: &[ToolParam {
            name: "task_id",
            ty: "string",
            required: true,
            description: "The task to claim, exactly as the board lists it.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "task_complete",
        description: "Mark the task this conversation claimed as completed, and report which tasks that unblocked. Only an 'in_progress' task owned by this conversation can be completed: a task claimed somewhere else has to be finished there, so the error names its owner instead of overriding it. Complete as soon as the work is verified rather than at the end of the session - the next task in the graph is waiting on this one, and finishing it is what lets that one start.",
        description_zh: "把本次会话认领的任务标记为完成，并报告这次完成解锁了哪些任务。只有本会话认领的 in_progress 任务能完成，别的会话认领的任务要在那边结束（错误里会说明是谁）。验证通过就立刻完成，不要拖到会话结束：图里下一个任务在等它。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/task_complete/tool.py",
        params: &[ToolParam {
            name: "task_id",
            ty: "string",
            required: true,
            description: "The task to complete, exactly as the board lists it.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "subagent",
        description: "Delegate one self-contained sub-task to a subagent that starts from a fresh conversation: it sees only the 'prompt' you give it, never this conversation. Use it when the work would otherwise flood this context with intermediate detail - tracing a call chain across many files, surveying a directory, or building and verifying one small piece in isolation. The subagent has the same tools (except this one), the same workspace and the same permission checks, but its tool calls and results never enter this conversation: you receive only its final report. Write 'prompt' as a complete brief - the goal, the paths or facts it needs, what to report back, and any constraints - and ask it to end with a short report. The subagent cannot delegate further, so do not ask it to spawn another agent. If the report shows the task was not done, correct the brief and delegate again instead of redoing every step here.",
        description_zh: "把一个独立的子任务委派给子代理：子代理从全新对话开始，只能看到你给的 'prompt'，看不到当前对话。适用于会往上下文里塞满中间细节的工作——跨很多文件追踪调用链、通读一个目录、或在隔离环境里构建并验证一小块内容。子代理拥有相同的工具（本工具除外）、同一个工作空间和同样的权限检查，但它的工具调用与结果不会进入当前对话，你只会收到它的最终报告。请把 'prompt' 写成完整简报：目标、它需要的路径或事实、要回报什么、以及约束，并要求它以简短报告结束。子代理不能再委派，不要让它再去开子代理。如果报告显示任务没做完，修正简报后再次委派，而不是在这里把每一步重做一遍。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "other",
        has_preview: false,
        source: "agent/tools/subagent/tool.py",
        params: &[ToolParam {
            name: "prompt",
            ty: "string",
            required: true,
            description: "Complete instructions for the subagent. It knows nothing about this conversation, so include the goal, the context it needs, and the exact result to report back.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "workflow",
        description: "Run a saved workflow: host-written orchestration that coordinates several focused model calls and returns one structured result. Use it when the task is a fixed process that repeats - for example reviewing a change across several dimensions and verifying every finding - because the script decides the steps, the parallelism and the checkpoints, while this conversation only pays for the final result.\n\nThe workflow's sub-agents run without tools: they cannot read files, run commands or see this conversation. Everything they may use must be in 'args' (for review-changes, put the diff or the file text in args.changes), so gather the material with your own tools first.\n\nThe call blocks until the workflow finishes. It returns a JSON object with run_id, status, result, the agent and token counts, and the output file. If a run failed or was stopped, call again with resume_from_run_id: steps whose inputs did not change are replayed from the journal instead of calling the model again.\n\nAvailable workflows:\n- review-changes: Review supplied change context across correctness, security, performance and style, verify every finding adversarially, and return only the confirmed ones ordered by severity. Pass the diff or file text in args.changes.",
        description_zh: "运行一个已保存的工作流：由宿主编写的编排脚本协调多次聚焦的模型调用，返回一个结构化结果。适用于需要反复执行的固定流程——例如从多个维度审查一段变更并逐条验证发现——因为步骤、并行和检查点由脚本决定，当前对话只需为最终结果付出上下文。工作流的子代理没有工具：它们不能读文件、运行命令，也看不到当前对话。它们需要的一切必须放在 'args' 里（review-changes 读取 args.changes），请先用你自己的工具收集材料。调用会阻塞到工作流结束，返回一个 JSON 对象，包含 run_id、status、result、代理与 token 数量以及输出文件。如果一次运行失败或被停止，带上 resume_from_run_id 再次调用：输入未变的步骤会从 journal 重放，不再调用模型。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/workflow/tool.py",
        params: &[
            ToolParam {
                name: "name",
                ty: "string",
                required: true,
                description: "Which saved workflow to run.",
            },
            ToolParam {
                name: "args",
                ty: "object",
                required: false,
                description: "Input for the workflow. The sub-agents cannot read anything on their own, so the text they need belongs here (review-changes reads args.changes).",
            },
            ToolParam {
                name: "resume_from_run_id",
                ty: "string",
                required: false,
                description: "Run id from an earlier call. The script re-runs, but every agent() whose inputs are unchanged returns its journaled result instead of calling the model again. Omit 'args' to reuse the original ones.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "team_spawn",
        description: "Start one persistent teammate: an agent with its own conversation and its own tools that keeps working in parallel with this one. A teammate is not a 'subagent' call - that one runs one brief and returns within your step. A teammate keeps its context across several assignments, can message you and other teammates, and reports back through the team inbox, which is delivered to you between steps and by 'team_status'. Use it when independent parts of the work would otherwise queue up: separate files, separate modules, or a long verification run that nobody needs to watch. Do not use it for work that touches the same files as you or as another teammate - teammates cannot see each other's edits while they work, only what gets written to disk. Parallel work costs more and changes which agents may write to the workspace, so propose the split first: if the user has not already asked for a team, confirm the plan with 'ask_user_question' before the first spawn. Give each teammate a clear role and a self-contained brief: what it owns, what 'done' means, what it must not touch, and how to verify. When one board task is that teammate's whole job, pass its 'task_id': the task is claimed in the teammate's name before it starts, and a teammate must complete its task before claiming another. After spawning, keep coordinating: 'team_status' with 'wait_seconds' is how you collect results, and 'team_shutdown' ends a teammate when its work is done.",
        description_zh: "启动一个常驻队友：它有自己的会话和工具，与你并行工作。它不是 subagent 的一次性调用——队友跨任务保留上下文，可以通过团队收件箱向你汇报。适合彼此独立、分别修改不同文件的工作；不要让队友和你改同一批文件，因为队友之间看不到对方正在做的编辑。并行会提高成本、扩大可写工作区的角色范围：如果用户没有明确要求组队，先用 ask_user_question 确认分工。每个队友都需要清晰的角色和自足的简报（负责范围、什么算完成、不要碰什么、如何验证）。当某个任务板任务就是它的全部工作时传入 task_id，运行时会先以它的名字认领该任务。启动后继续协调：用 team_status 的 wait_seconds 收集结果，用 team_shutdown 收尾。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/team_spawn/tool.py",
        params: &[
            ToolParam {
                name: "name",
                ty: "string",
                required: true,
                description: "Short handle other agents address it by: letters, digits, underscores or dashes (for example 'tests' or 'auth-refactor').",
            },
            ToolParam {
                name: "role",
                ty: "string",
                required: true,
                description: "One short line: what this teammate is responsible for.",
            },
            ToolParam {
                name: "prompt",
                ty: "string",
                required: true,
                description: "The brief that starts it: scope, files it owns, what done means, what to avoid, how to verify. It does not see this conversation.",
            },
            ToolParam {
                name: "task_id",
                ty: "string",
                required: false,
                description: "Optional board task id to claim for it before it starts. The task must be pending, unowned and unblocked.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "team_send",
        description: "Send one message to a teammate, or to the coordinator ('lead') when a teammate is the sender. This is for coordination the other agent needs before it finishes: a changed constraint, a file it must not touch, the answer to a question it asked. It is not how results travel - a teammate's final text is reported automatically as a 'result' event, and an idle teammate wakes up when a message arrives. A message reaches the recipient at its next step, not inside the step it is running, so do not send a correction to work that has already been handed in.",
        description_zh: "给队友发一条消息；当发送者是队友时，收件人可以是协调者 'lead'。这用于对方结束前必须知道的协调信息：变更后的约束、不能碰的文件、对它提问的回答。结果不靠它传递——队友每轮结束的文字会自动作为 result 事件上报，空闲的队友收到消息会重新开工。消息在收件人的下一步才被读到，所以不要用它纠正已经交付的工作。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/team_send/tool.py",
        params: &[
            ToolParam {
                name: "to",
                ty: "string",
                required: true,
                description: "Teammate name, or 'lead' to message the coordinator.",
            },
            ToolParam {
                name: "content",
                ty: "string",
                required: true,
                description: "The message itself: one concrete instruction or finding, not a status report (those arrive by themselves).",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "team_status",
        description: "Report the team and deliver what its members have sent since the last call: results, idle notifications, errors and protocol replies, each typed. This is the one way to collect a teammate's work - the events also reach you between steps, but a run that has nothing else to do should call this instead of ending. Pass 'wait_seconds' to block until something happens: that is how you wait for three teammates to finish without polling in a loop. The call returns as soon as at least one event arrives, or when the wait runs out, so call it again to keep waiting. The roster says who is working, who is idle and which task each one holds.",
        description_zh: "报告团队，并投递上次调用以来队友发来的内容：结果、空闲通知、错误与协议回复，每条都带类型。这是收集队友成果的方式——事件也会在步骤之间送达，但无事可做的运行应当调用本工具，而不是直接结束。传 wait_seconds 可以阻塞到有事件为止：这就是等待多个队友完成的方式，不需要轮询循环。至少一条事件到达或等待用尽时返回，可以再次调用继续等。名册说明谁在工作、谁空闲、各自持有哪个任务。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/team_status/tool.py",
        params: &[ToolParam {
            name: "wait_seconds",
            ty: "number",
            required: false,
            description: "How long to wait for the next team event before answering (0 returns immediately, at most 300).",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "team_shutdown",
        description: "Ask one teammate to finish the step it is on and stop. The request is a typed protocol message with an id, and the acknowledgement comes back as a 'shutdown_response' event, so a teammate that is mid-task stops at a step boundary instead of losing what it is doing. Call it for every teammate once the work is decided, and then call 'team_status' with a short 'wait_seconds' to hear the acknowledgements: a run that ends with teammates still working leaves their reports undelivered.",
        description_zh: "请一个队友做完当前步骤后停止。这是一条带 id 的类型化协议消息，确认会以 shutdown_response 事件返回，所以正在做事的队友会在步骤边界停下，不会丢掉手头的工作。分工确定后对每个队友调用一次，然后用较短的 wait_seconds 调 team_status 收确认：运行结束时仍在工作的队友，它们的报告无法投递。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "task",
        has_preview: false,
        source: "agent/tools/team_shutdown/tool.py",
        params: &[ToolParam {
            name: "name",
            ty: "string",
            required: true,
            description: "The teammate to shut down.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "code_interpreter",
        description: "Execute Python code for calculations and data processing. You MUST use this tool to perform any complex calculations or data processing.",
        description_zh: "执行 Python 代码以完成计算与数据处理。任何复杂计算或数据处理都必须使用这个工具。",
        permission: "exec",
        scopes: &["once", "session", "always"],
        category: "compute",
        has_preview: false,
        source: "agent/tools/code_interpreter/tool.py",
        params: &[ToolParam {
            name: "code",
            ty: "string",
            required: true,
            description: "Python code to execute. Use Python operators: ** for exponentiation (2 ** 10), not ^. In Python, ^ is bitwise XOR.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "glob",
        description: "List files by name pattern, recursively. One call searches the whole subtree below 'path': a bare '*' already returns every file at every depth and '**/*' is the same query, so ask one question per call - never send both '*' and '**/*', and never repeat a call with a variant of the same pattern. 'path' is a starting point, not a depth limit; only a pattern that names a level ('src/*') stops at that level. Use it to answer \"which files are here\", to find a file whose name you know but whose folder you do not, and before read_file instead of guessing at a path. Only regular files come back, never directories, so an empty 'filenames' means no matching file - not that the folder is missing. At most 100 paths are returned: project source first, installed dependencies and build output last, each group newest first; 'truncated' means the list is incomplete, so narrow 'path' or make 'pattern' more specific instead of paging. Patterns follow ripgrep's --glob: '*' matches within one path segment, '**' spans segments ('a/**/b' also matches 'a/b'), '?' matches one character, '[abc]' is a character class and '{a,b}' a list of alternatives; a pattern with no '/' matches the file name at any depth. Hidden files and files excluded by .gitignore are listed on purpose. Paths resolve against the workspace root and can never escape it; the global allow/deny policy still hides what it blocks. Returned paths are relative to the workspace root (absolute when outside it), so pass them to read_file unchanged. An absolute 'pattern' carries its own root and overrides 'path'.",
        description_zh: "按文件名模式递归查找文件。一次调用就会遍历 'path' 之下的整棵目录树：单独的 '*' 已经返回任意深度的全部文件，'**/*' 与它等价，所以一次调用只问一个问题——不要同时发出 '*' 和 '**/*'，也不要用同一模式的变体重复调用。'path' 是起点而不是深度限制；只有写了层级的模式（例如 'src/*'）才会只查那一层。它的用途是回答目录里有哪些文件、在只知道文件名不知道所在目录时定位文件，以及在 read_file 之前用它，胜过猜一个路径。只返回普通文件、不返回目录，因此 'filenames' 为空表示没有匹配的文件，而不是目录不存在。最多返回 100 个路径：项目源码在前，已安装依赖与构建产物排在最后，两组内部各自按修改时间从新到旧；'truncated' 为真表示列表不完整，此时应缩小 'path' 或把 'pattern' 写得更具体，而不是翻页。模式语义与 ripgrep 的 --glob 一致：'*' 只匹配单个路径段内的字符，'**' 可跨路径段（'a/**/b' 也匹配 'a/b'），'?' 匹配一个字符，'[abc]' 是字符集，'{a,b}' 是候选列表；不含 '/' 的模式只比对文件名，任意深度都算。隐藏文件与被 .gitignore 排除的文件同样会被列出。路径以工作空间根为基准解析且不能越出；全局允许/拒绝策略依然会隐藏它拦截的内容。返回的路径相对于工作空间根（在工作空间之外时为绝对路径），可直接原样传给 read_file。绝对路径的 'pattern' 自带搜索根，会覆盖 'path'。",
        permission: "read",
        scopes: &["once", "session", "always"],
        category: "file",
        has_preview: false,
        source: "agent/tools/glob/tool.py",
        params: &[
            ToolParam {
                name: "pattern",
                ty: "string",
                required: true,
                description: "Glob pattern for the file names to find: '*' for every file at every depth, '*.py' for every Python file, 'src/*.py' to stay one level below 'src/'. '**', '*', '?', '[...]' and '{a,b}' behave as described above, and a pattern with no '/' is matched against the file name at any depth.",
            },
            ToolParam {
                name: "path",
                ty: "string",
                required: false,
                description: "Directory to start from, relative to the workspace root (absolute paths are accepted only when they stay inside the workspace). Defaults to the workspace root. The search below it is recursive, so a pattern like 'src/*' is how you keep it to one level.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "plan", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "grep",
        description: "Search file contents with a regular expression (Python 're' syntax, applied line by line). Three shapes of answer, chosen with 'output_mode': 'files_with_matches' (default) lists the files that contain a match, most recently modified first; 'content' returns matching lines as 'path:line:text' plus any context lines ('path-line-text', groups separated by '--'); 'count' returns 'path:count' per file (matching lines) and the total. Matching is line based unless 'multiline' is set, in which case the pattern may span lines (and 'context'/'line_numbers' then have no effect). What gets searched is what the repository calls source: hidden files are included, but files excluded by a .gitignore (read per directory, from the search root down), VCS metadata (.git and friends), installed dependencies and build output (node_modules, .venv, dist, build, target...), binary files, files over 8 MB, and credential-like files are skipped - the last ones are listed in 'skipped_sensitive' because read_file can still reach them. There is no switch to search ignored files; point 'path' at the directory instead. 'glob' and 'type' narrow which files are searched. At most 250 output lines/paths are returned; page with 'offset'/'head_limit' ('head_limit': 0 means no limit) instead of widening the pattern, and note that long lines are cut at 500 characters. Paths are relative to the workspace root, so they can be passed to read_file unchanged. Use glob when you want a file by name, and grep when you are looking for where something is written.",
        description_zh: "用正则表达式搜索文件内容（Python 're' 语法，默认逐行匹配）。返回形状由 'output_mode' 决定：'files_with_matches'（默认）列出含匹配的文件，按修改时间从新到旧；'content' 返回命中行，形如 'path:line:text'，上下文行为 'path-line-text'，不相邻的组之间用 '--' 分隔；'count' 返回每个文件的命中行数与总数。默认逐行匹配，设置 'multiline' 后模式可以跨行（此时 'context'/'line_numbers' 不再起作用）。搜索范围就是仓库自己认定的源码：隐藏文件同样会搜，但 .gitignore 排除的文件（逐目录读取，从搜索根往下）、版本库元数据（.git 等）、已安装依赖与构建产物（node_modules、.venv、dist、build、target…）、二进制文件、超过 8MB 的文件，以及看起来像凭证的文件会被跳过——最后一类会列在 'skipped_sensitive' 里，因为它们仍可用 read_file 读取。没有开关能放开被忽略的文件，需要时把 'path' 指向那个目录即可。'glob' 与 'type' 用于缩小搜索的文件范围。单次最多返回 250 条输出行/路径，用 'offset'/'head_limit' 翻页（'head_limit' 为 0 表示不限），不要靠放宽模式硬凑；超长行会在 500 字符处截断。返回的路径相对于工作空间根，可直接传给 read_file。想按文件名找文件用 glob，想找某段代码写在哪里用 grep。",
        permission: "read",
        scopes: &["once", "session", "always"],
        category: "file",
        has_preview: false,
        source: "agent/tools/grep/tool.py",
        params: &[
            ToolParam {
                name: "pattern",
                ty: "string",
                required: true,
                description: "Regular expression to search for (Python 're' syntax). Special characters must be escaped: use 'interface\\{\\}' to find 'interface{}'.",
            },
            ToolParam {
                name: "path",
                ty: "string",
                required: false,
                description: "File or directory to search, relative to the workspace root (absolute paths are accepted only when they stay inside the workspace). Defaults to the workspace root.",
            },
            ToolParam {
                name: "glob",
                ty: "string",
                required: false,
                description: "Only search files matching this pattern, e.g. '*.py' or '*.{ts,tsx}'. Several patterns may be given separated by commas or spaces.",
            },
            ToolParam {
                name: "type",
                ty: "string",
                required: false,
                description: "Only search one language's files, e.g. 'py', 'js', 'ts', 'rust', 'go', 'java', 'json', 'yaml', 'markdown', 'sh'. An unknown name is rejected with the supported list.",
            },
            ToolParam {
                name: "output_mode",
                ty: "string",
                required: false,
                description: "'files_with_matches' (default) for paths, 'content' for the matching lines, 'count' for how many lines match in each file.",
            },
            ToolParam {
                name: "case_insensitive",
                ty: "boolean",
                required: false,
                description: "Ignore case while matching. Defaults to false.",
            },
            ToolParam {
                name: "multiline",
                ty: "boolean",
                required: false,
                description: "Let the pattern span lines ('.' also matches a newline, so 'struct \\{[\\s\\S]*?field' style searches work). Defaults to false.",
            },
            ToolParam {
                name: "line_numbers",
                ty: "boolean",
                required: false,
                description: "Prefix each 'content' line with its 1-based line number. Defaults to true; the other modes always report file level results, and 'multiline' matches always carry the line they start on.",
            },
            ToolParam {
                name: "context",
                ty: "integer",
                required: false,
                description: "Lines of context before and after each match in 'content' mode. Overrides 'before_context'/'after_context'; ignored when 'multiline' is set.",
            },
            ToolParam {
                name: "before_context",
                ty: "integer",
                required: false,
                description: "Lines of context before each match in 'content' mode.",
            },
            ToolParam {
                name: "after_context",
                ty: "integer",
                required: false,
                description: "Lines of context after each match in 'content' mode.",
            },
            ToolParam {
                name: "head_limit",
                ty: "integer",
                required: false,
                description: "Maximum number of output lines (content), paths (files_with_matches) or counts (count). Defaults to 250; 0 removes the limit.",
            },
            ToolParam {
                name: "offset",
                ty: "integer",
                required: false,
                description: "Skip this many results first, to page through a long answer.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "plan", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "web_search",
        description: "Search the web and return ranked results: a title, a URL and a snippet for each. It does not open the pages it finds - call web_fetch on a URL to read one. The backend is configured for this deployment (a keyless default, or an API provider such as DeepSeek Search, Tavily, Serper or Bing); it is not a tool argument. 'allowed_domains' keeps only those sites and 'blocked_domains' removes them; the two cannot be combined and passing both is an error. A domain also covers its subdomains, so 'example.com' allows 'docs.example.com'. 'num_results' defaults to 8 and is clamped to 20. 'search_type' is 'auto' (default), 'fast' or 'deep'; only some providers can honour it, and the result says via 'search_type_applied' whether they could. 'context_max_characters' (default 10000) caps how much of the list is returned; results beyond it are dropped and 'context_truncated' reports how many. The result carries 'query', 'provider', 'result_count', 'results' (each with 'title', 'url', 'snippet'), 'duration_ms' and 'content' - the same list as Markdown with links. A search that finds nothing returns 'result_count': 0 and a sentence saying so; that is an answer, not an error, and repeating the same query will not help. When you use anything from these results, cite the source of each claim as a Markdown link. The first search in a task asks the user for permission; later searches in the same task do not ask again. Searching is read-only and safe to run in parallel.",
        description_zh: "在互联网上搜索并返回排序后的结果：每条包含标题、网址与摘要。它只搜索、不打开页面——要读某一页请用 web_fetch。搜索后端由部署配置决定（默认后端无需密钥，也可配置 DeepSeek Search、Tavily、Serper 或 Bing 这类 API 后端），不是工具参数。'allowed_domains' 只保留这些站点，'blocked_domains' 排除这些站点；两者不能同时给，同时给会报错。域名包含其子域，所以 'example.com' 也允许 'docs.example.com'。'num_results' 默认 8，最多 20（超过按 20 处理）。'search_type' 取 'auto'（默认）、'fast' 或 'deep'；只有部分后端支持深度设置，结果里的 'search_type_applied' 会说明是否生效。'context_max_characters'（默认 10000）限制返回列表的字符数，超出的部分会被丢弃，'context_truncated' 给出丢弃的条数。结果包含 'query'、'provider'、'result_count'、'results'（每项含 'title'、'url'、'snippet'）、'duration_ms' 与 'content'（同一份列表的 Markdown 版本，带链接）。搜不到时 'result_count' 为 0 并附一句说明——这是答案而不是错误，重复同样的搜索没有意义。凡是用到这些结果，都要用 Markdown 链接标出来源。一个任务里第一次搜索会询问用户，同一任务的后续搜索不再询问。搜索是只读的，可以并行发起。",
        permission: "read",
        scopes: &["once", "session", "always"],
        category: "network",
        has_preview: false,
        source: "agent/tools/web_search/tool.py",
        params: &[
            ToolParam {
                name: "query",
                ty: "string",
                required: true,
                description: "What to search for. At least 2 characters; write it the way you would type it into a search box.",
            },
            ToolParam {
                name: "allowed_domains",
                ty: "array",
                required: false,
                description: "Return results only from these sites, as bare domains such as 'example.com' (subdomains included). Cannot be combined with 'blocked_domains'.",
            },
            ToolParam {
                name: "blocked_domains",
                ty: "array",
                required: false,
                description: "Never return results from these sites, as bare domains. Cannot be combined with 'allowed_domains'.",
            },
            ToolParam {
                name: "num_results",
                ty: "integer",
                required: false,
                description: "How many results to return. Default 8; values above 20 are clamped to 20.",
            },
            ToolParam {
                name: "search_type",
                ty: "string",
                required: false,
                description: "'auto' (default) balances speed and coverage, 'fast' asks for fewer results quickly, 'deep' asks for a more thorough search. Only the providers that support a depth setting honour it.",
            },
            ToolParam {
                name: "context_max_characters",
                ty: "integer",
                required: false,
                description: "Upper bound on the characters of the returned result list. Default 10000; results beyond it are dropped and reported.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "web_fetch",
        description: "Fetch a web page and return its text. Only http and https URLs work, and only pages that need no login: a page behind authentication answers with a login page or an HTTP error, so report that to the user instead of retrying. HTML is converted to Markdown-style plain text (headings, lists, links, code blocks and table rows survive; scripts, styles and hidden elements are dropped). Plain text, JSON and XML come back unchanged. Any other content type (PDF, image, archive) is saved to a file in the run's scratch directory and the result names the path. Redirects to the same host are followed, at most five. A redirect to a different host is not followed: the result carries 'redirect_to' and you should fetch that URL in a separate call, so the new site gets its own permission decision. The deployment may use a server-side fetcher instead: it returns Markdown, handles redirects upstream, and does not save binary originals, so 'redirect_to' and a 'persisted_path' for PDFs or images are absent then. The result reports 'code' and 'code_text' (the HTTP status), 'bytes', 'duration_ms', 'content_type', 'encoding' and 'content'. When the text does not fit the output token budget it is written to a file and 'content' holds a preview plus 'persisted_path', which read_file reads back in slices. The first fetch from a host in a task asks the user for permission; later pages from the same host do not ask again.",
        description_zh: "抓取网页并返回其文本。仅支持 http 与 https，且只能抓无需登录的页面：需要登录的页面会返回登录页或 HTTP 错误，请如实告知用户，不要重试。HTML 会转换成 Markdown 风格的纯文本（保留标题、列表、链接、代码块与表格行，丢弃脚本、样式与隐藏元素）。纯文本、JSON 与 XML 原样返回。其他类型（PDF、图片、压缩包）会保存到本次运行的临时目录，并在结果里给出路径。同域名重定向会自动跟随，最多五次；跨域名重定向不跟随，结果里带 'redirect_to'，请另外发起一次抓取，让新站点单独获得授权。抓取后端由部署配置决定：若使用服务端后端，重定向由对方处理，且不保存二进制原件，因此结果里不会出现 'redirect_to' 或指向 PDF/图片的 'persisted_path'。结果包含 'code' 与 'code_text'（HTTP 状态）、'bytes'、'duration_ms'、'content_type'、'encoding' 与 'content'。文本超出输出 token 预算时会写入文件，'content' 只给预览与 'persisted_path'，可用 read_file 分段读回。一个任务里首次访问某个域名会询问用户，同一域名的后续页面不再询问。",
        permission: "read",
        scopes: &["once", "session", "always"],
        category: "network",
        has_preview: false,
        source: "agent/tools/web_fetch/tool.py",
        params: &[ToolParam {
            name: "url",
            ty: "string",
            required: true,
            description: "Absolute http:// or https:// URL of the page to read. URLs with an embedded user name or password are refused.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "web_browser",
        description: "Open a web page in a built-in Chromium and return the title, the final URL and the text a person would see - JavaScript has run, so pages that build themselves in the browser come back complete. Only http and https URLs work, and only pages that need no login: a page behind authentication answers with a login page or an HTTP error, so report that to the user instead of retrying. 'action' is 'navigate' (default) to read the page, or 'screenshot' to also capture a PNG of the viewport: the result then carries 'screenshot_path', and the image is attached to your next turn when the configured model accepts images. It still cannot click, type, scroll or wait for a user: it opens one URL, reads it and closes the browser. The text is the page's rendered inner text, so scripts and styles are already applied and site chrome that the page itself paints is included; link targets and code fences do not survive. Use web_fetch instead when the structure matters, when the HTTP status / content type / encoding are needed, or when a non-text body should be saved to disk. A redirect to a different host is not followed: the result carries 'redirect_to' and you should open that URL in a separate call, so the new site gets its own permission decision. Same-host redirects, and the assets a page loads from other hosts (fonts, images, scripts), are followed. Text longer than 50,000 characters is cut and the content ends with '[truncated]'. When the text still does not fit the output token budget it is written to a file and 'content' holds a preview plus 'persisted_path', which read_file reads back in slices. The result is 'title', 'url' (the final URL), 'action', 'content' and 'truncated', plus 'screenshot_path' for the screenshot action. A failure is 'error' plus 'reason', with 'title' set to 'HTTP 404' or 'Error'. The first page from a host in a task asks the user for permission; later pages from the same host do not ask again.",
        description_zh: "用内置的 Chromium 打开网页，返回标题、最终地址与真人会看到的正文——JavaScript 已经执行，前端渲染的页面也能拿到完整内容。仅支持 http 与 https，且只能打开无需登录的页面：需要登录的页面会返回登录页或 HTTP 错误，请如实告知用户，不要重试。'action' 取 'navigate'（默认）读取页面，取 'screenshot' 则额外截取视窗 PNG：结果带 'screenshot_path'，配置的模型支持图片输入时该图会附到下一轮。它仍然不能点击、输入、滚动或等待用户操作：只打开一个地址、读取、关闭浏览器。正文是页面渲染后的 inner text，脚本与样式已生效；链接地址与代码围栏不保留。需要结构、HTTP 状态、内容类型、编码，或要把非文本内容存盘时，请改用 web_fetch。跨域名跳转不跟随：结果里带 'redirect_to'，请另外发起一次调用，让新站点单独获得授权；同域跳转与页面自身加载的其他域名资源（字体、图片、脚本）会照常加载。正文超过 50,000 个字符会截断并以 '[truncated]' 结尾；若仍超出输出 token 预算，全文写入文件，'content' 只给预览与 'persisted_path'，可用 read_file 分段读回。结果包含 'title'、'url'（最终地址）、'action'、'content'、'truncated'，截图动作另有 'screenshot_path'；失败时是 'error' 与 'reason'，'title' 为 'HTTP 404' 或 'Error'。一个任务里首次打开某个域名会询问用户，同一域名的后续页面不再询问。",
        permission: "read",
        scopes: &["once", "session", "always"],
        category: "network",
        has_preview: false,
        source: "agent/tools/web_browser/tool.py",
        params: &[
            ToolParam {
                name: "url",
                ty: "string",
                required: true,
                description: "Absolute http:// or https:// URL of the page to open. URLs with an embedded user name or password are refused.",
            },
            ToolParam {
                name: "action",
                ty: "string",
                required: false,
                description: "'navigate' (default) opens the page and returns its text. 'screenshot' returns the same text plus a PNG of the viewport, reported as 'screenshot_path' and attached as an image when the model accepts images.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "vault_http",
        description: "Send one HTTPS request with a secret taken from the local vault. The secret is referenced by NAME ('vault_auth_key'), never passed in: the vault holds the value, the tool attaches it to the request and scrubs every form of it out of the result, so neither the model nor the transcript ever sees it. Use this for endpoints that need a token, an API key or basic auth; use web_fetch for public pages. Rules: only https:// URLs are accepted (plain http is refused); redirects are NOT followed - a 30x is returned with 'redirect_to' and must be requested as a separate call, so the new host gets its own approval; a body can be sent with POST, PUT, PATCH or DELETE but not with GET. auth_scheme decides where the secret goes: 'bearer' (default) sends 'Authorization: Bearer <secret>', 'basic' sends 'Authorization: Basic base64(<secret>)' where the stored secret is 'user:password', 'header_x_api_key' sends 'X-Api-Key: <secret>', and 'custom' sends the secret in the header named by 'auth_header_name'. Arguments are matched exactly: an unknown or misspelled argument is refused instead of ignored. The result reports 'status' and 'status_text' (the HTTP status), 'response_headers' (scrubbed), 'body' (scrubbed; JSON and text as sent), 'bytes', 'duration_ms', 'encoding' and 'redirect_to' when the server redirected. A body above the output token budget is written to a file and 'body' holds a preview plus 'persisted_path', which read_file reads back in slices. Every call asks the user for permission first, keyed on the key name plus the host; a standing approval covers that pair only and this question is asked even when confirmations are otherwise auto-approved. A failure is '{\"error\", \"reason\", ...}' with no status or body.",
        description_zh: "用本地保险柜（vault）里的密钥发起一次 HTTPS 请求。密钥只按名称引用（vault_auth_key），不会作为参数传入：保险柜保存密钥本体，工具把它挂到请求上，再把回信里密钥的各种变形全部擦掉，所以模型与记录都看不到它。需要 token、API key 或 basic 认证的接口用这个方法；公开网页请用 web_fetch。规则：只接受 https:// 地址，明文 http 直接拒绝；不跟随重定向——30x 会带 redirect_to 返回，请另发一次调用，让新域名单独获得授权；body 可配 POST/PUT/PATCH/DELETE，GET 不能带 body。auth_scheme 决定密钥挂在哪里：默认 bearer → 'Authorization: Bearer <密钥>'；basic → 'Authorization: Basic base64(<密钥>)'，保险柜里存的是 'user:password'；header_x_api_key → 'X-Api-Key: <密钥>'；custom → 挂到 auth_header_name 指定的请求头。参数严格匹配：多传或拼错的参数会被拒绝，不会被忽略。结果包含 status 与 status_text（HTTP 状态）、response_headers（已擦除）、body（已擦除，JSON 与文本原样）、bytes、duration_ms、encoding，被重定向时还有 redirect_to。正文超出输出 token 预算时会写入文件，body 只给预览与 persisted_path，可用 read_file 分段读回。每次调用都会先询问用户（按“钥匙名 + 域名”授权），该批准只覆盖这一个组合；即使确认被设为自动批准，这个询问也照样会出现。失败是 '{\"error\", \"reason\", ...}'，不带 status 与 body。",
        permission: "vault",
        scopes: &["once", "session", "always"],
        category: "network",
        has_preview: false,
        source: "agent/tools/vault_http/tool.py",
        params: &[
            ToolParam {
                name: "url",
                ty: "string",
                required: true,
                description: "Absolute https:// URL of the endpoint. http:// and other schemes are refused, as are URLs with an embedded user name or password.",
            },
            ToolParam {
                name: "vault_auth_key",
                ty: "string",
                required: true,
                description: "Name of the vault entry that holds the secret (1-128 letters, digits, '.', '_', ':' or '-'), for example 'gh-token'. The secret itself is never passed as an argument.",
            },
            ToolParam {
                name: "reason",
                ty: "string",
                required: true,
                description: "Why this request is needed (1-500 characters). Shown in the permission dialog and in the audit log, so write it for the person approving it.",
            },
            ToolParam {
                name: "method",
                ty: "string",
                required: false,
                description: "HTTP method. Defaults to GET.",
            },
            ToolParam {
                name: "auth_scheme",
                ty: "string",
                required: false,
                description: "How the secret is attached. 'bearer' (default) -> 'Authorization: Bearer <secret>'; 'basic' -> 'Authorization: Basic base64(<secret>)' with the stored secret written as 'user:password'; 'header_x_api_key' -> 'X-Api-Key: <secret>'; 'custom' -> the header named by 'auth_header_name'.",
            },
            ToolParam {
                name: "auth_header_name",
                ty: "string",
                required: false,
                description: "Header that carries the secret. Required when auth_scheme is 'custom' and refused otherwise. 1-64 letters, digits, '_' or '-'; framing headers such as host or content-length are not allowed.",
            },
            ToolParam {
                name: "body",
                ty: "string",
                required: false,
                description: "Request body, sent as UTF-8. Allowed with POST, PUT, PATCH and DELETE; refused with GET.",
            },
            ToolParam {
                name: "body_content_type",
                ty: "string",
                required: false,
                description: "Content-Type of 'body'. Defaults to 'application/json' (max 128 characters).",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "read_file",
        description: "Read a text file. Paths are resolved against the workspace root when the session has one and can never escape it; a global allow/deny policy always applies on top. Returns the requested line range, each line prefixed with its 1-based line number followed by a single tab. Omit 'limit' to read from 'offset' to the end of the file (rejected when the file is larger than 256KB). Provide 'limit' to read a specific number of lines; the returned text is rejected when it exceeds the output token budget, so prefer small ranges and continue with a new 'offset' when needed. Decoding uses 'encoding' (default UTF-8) or the file's byte order mark when it has one; when the bytes cannot be decoded you get an error listing candidate encodings, so retry with the right 'encoding'. The result reports the 'encoding' that worked - pass the same value to edit_file. Original line endings are preserved, so the text with the 'N<TAB>' prefixes stripped can be passed verbatim to edit_file as 'old_string'.",
        description_zh: "读取文本文件。会话绑定了工作空间时，路径以工作空间根目录为基准解析且不能越出；全局允许/拒绝策略始终叠加生效。返回请求的行区间，每行前是该行的 1 起始行号和单个制表符。省略 'limit' 表示从 'offset' 读到文件末尾（文件大于 256KB 时会被拒绝）。给出 'limit' 则读取指定行数；返回文本超过输出 token 预算时会被拒绝，因此请优先读小范围，需要时用新的 'offset' 继续。解码使用 'encoding'（默认 UTF-8），文件带字节序标记时以标记为准；无法解码时会返回列出候选编码的错误，请用正确的 'encoding' 重试。结果会报告实际生效的 'encoding'，把这个值原样传给 edit_file。原始换行符会被保留，因此去掉 'N<TAB>' 前缀后的文本可以原样作为 edit_file 的 'old_string'。",
        permission: "read",
        scopes: &["once", "session", "always"],
        category: "file",
        has_preview: false,
        source: "agent/tools/read_file/tool.py",
        params: &[
            ToolParam {
                name: "file_path",
                ty: "string",
                required: true,
                description: "Path to the file, relative to the workspace root (absolute paths are accepted only when they stay inside the workspace).",
            },
            ToolParam {
                name: "offset",
                ty: "integer",
                required: false,
                description: "1-based line number to start from. Defaults to 1; 0 is treated as 1.",
            },
            ToolParam {
                name: "limit",
                ty: "integer",
                required: false,
                description: "Number of lines to read. Omit it (or pass 0) to read from 'offset' to the end of the file.",
            },
            ToolParam {
                name: "encoding",
                ty: "string",
                required: true,
                description: "Text encoding used to decode the file (required). Use UTF-8 unless you have a reason not to. A byte order mark always wins over this value. When decoding fails the error lists candidate encodings; retry with the one that fits.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &[
            "build",
            "ask",
            "plan",
            "d21796d8-0c25-4c77-b296-81e3ce847b25",
        ],
    },
    ToolSpec {
        name: "edit_file",
        description: "Replace an exact string inside a text file. Paths resolve against the workspace root and can never escape it; the global allow/deny policy applies on top. 'old_string' is matched BYTE FOR BYTE, so it must appear exactly as in the file, line endings included: strip the 'N<TAB>' prefix from read_file output and reuse the text verbatim. The match must be unique - when 'old_string' occurs more than once the call is rejected and you must add surrounding context, or pass replace_all=true to replace every occurrence. Decoding uses 'encoding' (default UTF-8) or the file's byte order mark when it has one; when the bytes cannot be decoded you get an error listing candidate encodings, so retry with the right 'encoding'. Inserted text is rewritten to the line ending the file already uses, and the byte order mark is preserved; only the matched range is rewritten, so untouched bytes are never touched. Edits are written atomically, and the file's permissions are carried over.",
        description_zh: "在文本文件里替换一段完全匹配的字符串。路径以工作空间根目录为基准解析且不能越出；全局允许/拒绝策略叠加生效。'old_string' 按字节完全匹配，必须与文件中的内容一模一样（包括换行符）：把 read_file 输出中的 'N<TAB>' 前缀去掉后原样使用。匹配必须唯一 —— 'old_string' 出现多次时调用会被拒绝，需要补充上下文，或传 replace_all=true 替换所有出现。解码使用 'encoding'（默认 UTF-8），文件带字节序标记时以标记为准；无法解码时会返回列出候选编码的错误，请用正确的 'encoding' 重试。插入的文本会被改写成文件现有的换行符，字节序标记会保留；只重写匹配到的范围，其余字节不会被改动。写入是原子的，文件权限会保留。",
        permission: "write",
        scopes: &["once", "session", "always"],
        category: "file",
        has_preview: true,
        source: "agent/tools/edit_file/tool.py",
        params: &[
            ToolParam {
                name: "file_path",
                ty: "string",
                required: true,
                description: "Path to the file, relative to the workspace root.",
            },
            ToolParam {
                name: "old_string",
                ty: "string",
                required: true,
                description: "Exact text to replace. Must be unique unless 'replace_all' is true.",
            },
            ToolParam {
                name: "new_string",
                ty: "string",
                required: true,
                description: "Replacement text. An empty string deletes the matched text.",
            },
            ToolParam {
                name: "replace_all",
                ty: "boolean",
                required: false,
                description: "Replace every occurrence instead of requiring a unique match. Defaults to false.",
            },
            ToolParam {
                name: "encoding",
                ty: "string",
                required: true,
                description: "Text encoding used to decode and re-encode the file. Defaults to UTF-8. Use the 'encoding' value reported by read_file. A byte order mark always wins over this value.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "write_file",
        description: "Create a text file or replace its entire content. Paths resolve against the workspace root and can never escape it; the global allow/deny policy applies on top. The whole file is written - nothing is appended, and the previous content is gone. Overwriting an existing file is only allowed after read_file has read that file in full in this task (line 1, no 'limit') and the file has not changed since; otherwise the call is rejected, so a file you have never seen can never be destroyed. The parent directory must already exist. Content is encoded with 'encoding' (required); a byte order mark and the existing line endings are preserved, and a new file is written with LF line endings and mode 0644. The write is atomic. To change part of a file use edit_file; to append, anchor edit_file on the file's last line.",
        description_zh: "创建文本文件，或替换它的全部内容。路径以工作空间根目录为基准解析且不能越出；全局允许/拒绝策略叠加生效。写入的是整个文件 —— 不做追加，原内容会消失。覆盖已有文件的前提是本次任务里 read_file 已完整读过该文件（第 1 行、不带 'limit'）且文件之后没有变化，否则调用会被拒绝，因此没见过的文件永远不会被毁掉。父目录必须已存在。内容按 'encoding'（必填）编码；字节序标记与现有换行符会保留，新文件使用 LF 换行和 0644 权限。写入是原子的。要改文件的一部分请用 edit_file；要追加，把 edit_file 的锚点放在文件最后一行。",
        permission: "write",
        scopes: &["once", "session", "always"],
        category: "file",
        has_preview: false,
        source: "agent/tools/write_file/tool.py",
        params: &[
            ToolParam {
                name: "file_path",
                ty: "string",
                required: true,
                description: "Path to the file, relative to the workspace root.",
            },
            ToolParam {
                name: "content",
                ty: "string",
                required: true,
                description: "The complete new content of the file. It replaces whatever was there; an empty string empties the file.",
            },
            ToolParam {
                name: "encoding",
                ty: "string",
                required: true,
                description: "Text encoding used to encode the content (required). Use UTF-8 unless the file needs something else. A byte order mark always wins over this value.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "delete_file",
        description: "Delete one file from the workspace. Paths resolve against the workspace root and can never escape it; the global allow/deny policy applies on top. Only a single regular file can be removed - a directory is refused, so use code_interpreter (for example shutil.rmtree) for a tree, and empty a file with write_file if it should stay. Deleting a file whose whole content this task has not read is refused (read it first with read_file, without 'limit'); a file that changed after it was read is refused as well, so a file you have never seen is not destroyed by a guess. Files too large to read in full are the one exception: the call runs and reports 'content_verified: false'. The user confirms every deletion, and in the app the deleted file shows up in the task's changes and can be restored from there.",
        description_zh: "从工作空间里删除一个文件。路径以工作空间根目录为基准解析且不能越出；全局允许/拒绝策略叠加生效。只删单个普通文件 —— 目录会被拒绝，删整棵树请用 code_interpreter（例如 shutil.rmtree）；若文件应当保留只是清空，请用 write_file。删除本次任务没有完整读过的文件会被拒绝（先用 read_file 读，不带 'limit'）；读完之后又变过的文件同样会被拒绝，因此没见过的文件不会被误删。体积大到无法整读的文件是唯一例外：调用会执行，并在结果里标 'content_verified: false'。每次删除都由用户确认，在应用里该文件会出现在任务的改动列表中，可从那里恢复。",
        permission: "write",
        scopes: &["once", "session"],
        category: "file",
        has_preview: false,
        source: "agent/tools/delete_file/tool.py",
        params: &[ToolParam {
            name: "file_path",
            ty: "string",
            required: true,
            description: "Path to the file to delete, relative to the workspace root.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "exec_command",
        description: "Run a shell command and return its output. The command runs in PowerShell 7+, so write PowerShell syntax: '$env:NAME' for environment variables, ';' to chain statements, and 'cmd /c' for cmd-only builtins. The command starts in the workspace root. This tool does not confine paths: the command can read and write anywhere the process user can, so keep paths inside the workspace and use read_file/edit_file/write_file for project files. 'timeout' is in MILLISECONDS (default 120000, maximum 1800000); when it fires the whole process tree is stopped and 'interrupted' is true. Output above the response budget is written to a file and the result carries a short preview plus that path, which read_file can read back. 'run_in_background' starts the command without waiting and returns its pid, a session_id and the log path. When the command ends, a <task_notification> with its exit code and the tail of its output arrives at the start of a later turn, so do not poll for it; use write_stdin only while it is still running, to type into it. The command keeps running until it exits or the task ends, when it is stopped. Give a short 'description' of what the command does: the user is shown it when confirming the command, and it is recorded for the audit trail. 'tty' attaches the command to a pseudo terminal instead of plain pipes, so a program that checks for a terminal (colours, progress bars, prompts) behaves as it would for a person. It costs the separate stderr section - a terminal merges stderr into stdout - and every line comes back ending in a carriage return. A 'tty' command in the foreground cannot be answered, so pair it with 'run_in_background' when you need to reply to a prompt. On Windows the terminal prints a short handshake of escape sequences before the command's own output, and a newline you type is delivered as Enter. 'dangerouslyDisableSandbox' only skips the extra containment layer (integrity level); resource limits and process-tree termination always stay on.",
        description_zh: "运行 shell 命令并返回输出。命令在 PowerShell 7+ 中运行，请写 PowerShell 语法：环境变量用 '$env:NAME'，语句用 ';' 连接，仅在 cmd 内建命令前加 'cmd /c'。 命令从工作空间根目录开始执行。本工具不限制路径：命令能读写进程用户可访问的任何位置，因此请把路径限制在工作空间内，项目文件使用 read_file/edit_file/write_file 处理。'timeout' 单位是毫秒（默认 120000，最大 1800000）；超时后整个进程树会被停止，'interrupted' 为 true。超出响应预算的输出会写入文件，结果里给出简短预览和该文件路径，可以用 read_file 读回。'run_in_background' 不等待命令结束就返回，给出 pid、session_id 和日志路径。命令结束时，后续轮次会收到一条 <task_notification>（退出码与输出末尾），不必轮询；只有它仍在运行时才用 write_stdin 向它输入。命令会一直运行到退出或任务结束，任务结束时会被停止。给 'description' 写一句简短说明，讲清命令在做什么：确认命令时会给用户看，也会记入审计。'tty' 会把命令接到伪终端而不是普通管道，因此会检查终端的程序（颜色、进度条、提示符）会像面对真人一样工作。代价是没有独立的 stderr —— 终端会把 stderr 并进 stdout —— 并且每行返回都以回车符结尾。前台运行的 'tty' 命令无法应答，需要回复提示时请配合 'run_in_background'。在 Windows 上，终端会在命令自身输出之前打印一小段转义序列握手，你输入的一个换行会作为 Enter 送达。'dangerouslyDisableSandbox' 只跳过额外的隔离层（完整性级别）；资源限制与进程树终止始终生效。",
        permission: "exec",
        scopes: &["once", "session", "always"],
        category: "shell",
        has_preview: false,
        source: "agent/tools/exec_command/tool.py",
        params: &[
            ToolParam {
                name: "command",
                ty: "string",
                required: true,
                description: "The command line to run in this platform's shell.",
            },
            ToolParam {
                name: "timeout",
                ty: "integer",
                required: false,
                description: "Timeout in MILLISECONDS. Defaults to 120000 (2 minutes); the maximum is 1800000 (30 minutes). On timeout the process tree is stopped and 'interrupted' is true.",
            },
            ToolParam {
                name: "description",
                ty: "string",
                required: false,
                description: "A short, plain-language summary of what the command does, written for a human deciding whether to allow it (for example 'Install lodash utility library'). It is shown in the confirmation prompt before the command runs and recorded for the audit trail.",
            },
            ToolParam {
                name: "run_in_background",
                ty: "boolean",
                required: false,
                description: "Start the command and return immediately instead of waiting. The result carries the pid, a session_id (pass it to write_stdin to interact while it runs) and the log path. When the command ends, a <task_notification> with its exit code and the tail of its output arrives in a later turn. The command is stopped when the task ends. Defaults to false.",
            },
            ToolParam {
                name: "tty",
                ty: "boolean",
                required: false,
                description: "True allocates a PTY for the command; false or omitted uses plain pipes.",
            },
            ToolParam {
                name: "dangerouslyDisableSandbox",
                ty: "boolean",
                required: false,
                description: "Skip the additional containment layer (integrity level) for this command. Resource limits and process-tree termination cannot be disabled. Defaults to false.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "write_stdin",
        description: "Type into a command that exec_command left running, and read what it prints back. Pass the 'session_id' that exec_command returned for a command still running. Set 'chars' to write text to the command's stdin (include '\\n' to send a line); leave 'chars' empty to read new output from a command you already know is running - the end of a background command arrives as a <task_notification>, so polling is not how you learn it is over. A 'chars' equal to Ctrl-C ('\\u0003') interrupts the command instead of writing it. 'yield_time_ms' bounds how long to wait for output and 'max_output_tokens' bounds how much is returned. The result says whether the command is still running (it prints a session_id) or has finished (it prints an exit_code); a finished session cannot be reused.",
        description_zh: "向 exec_command 留下的运行中命令输入内容，并读回它打印的输出。传入 exec_command 为仍在运行的命令返回的 'session_id'。把 'chars' 设为要写入命令 stdin 的文本（含 '\\n' 才会发送一行）；'chars' 留空只用于读取仍在运行的命令的新输出（命令结束会由后续轮次的 <task_notification> 告知，不必轮询确认）。'chars' 等于 Ctrl-C（'\\u0003'）时会中断命令而不是写入。'yield_time_ms' 限制等待输出的时长，'max_output_tokens' 限制返回多少内容。结果会说明命令仍在运行（给出 session_id）还是已结束（给出 exit_code）；已结束的会话不能复用。",
        permission: "exec",
        scopes: &["once", "session"],
        category: "shell",
        has_preview: false,
        source: "agent/tools/write_stdin/tool.py",
        params: &[
            ToolParam {
                name: "session_id",
                ty: "string",
                required: true,
                description: "The session id exec_command returned for a command still running. A finished session is rejected.",
            },
            ToolParam {
                name: "chars",
                ty: "string",
                required: false,
                description: "Text to write to the command's stdin. Empty (the default) only polls for new output. A single Ctrl-C character ('\\u0003') interrupts the command.",
            },
            ToolParam {
                name: "yield_time_ms",
                ty: "integer",
                required: false,
                description: "How long to wait for output, in MILLISECONDS. A poll (empty 'chars') is raised to at least 5000 and capped at 300000; a write waits at most 30000. Defaults to 250.",
            },
            ToolParam {
                name: "max_output_tokens",
                ty: "integer",
                required: false,
                description: "Token budget for the returned output. Defaults to 10000; a larger request may be capped by policy. Output above the budget is persisted and its path is returned.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "computer_observe",
        description: "Inspect the host desktop through the local cua-driver. This reads the real machine the agent runs on, not a sandbox. Actions: 'list_apps' (running apps with pids), 'list_windows' (windows of one pid; requires pid), 'get_window_state' (accessibility tree and a screenshot of one window; requires pid and window_id), 'get_desktop_state' (whole desktop), 'get_browser_state' (page-level state of a browser window). Call 'get_window_state' before and after every computer_control action: element tokens are only valid for the snapshot that produced them, and an action can report success without the UI having changed. Address a window by pid + window_id, never by title. The text result is the accessibility tree rendered one control per line; the screenshot is written to a PNG file whose path is reported in the result, and is also attached to your next turn when the configured model accepts image input.",
        description_zh: "通过本机 cua-driver 观察宿主桌面。读取的是 agent 运行的真实机器，不是沙箱。动作：'list_apps'（运行中的应用及 pid）、'list_windows'（某个 pid 的窗口，需要 pid）、'get_window_state'（一个窗口的无障碍树与截图，需要 pid 和 window_id）、'get_desktop_state'（整个桌面）、'get_browser_state'（浏览器窗口的页面级状态）。每次 computer_control 动作前后都要调用 'get_window_state'：元素 token 只对产生它的快照有效，而且动作可能在界面没变的情况下报告成功。窗口用 pid + window_id 定位，绝不要用标题。文本结果是按每行一个控件渲染的无障碍树；截图会写入 PNG 文件并在结果里报告路径，配置的模型接受图片输入时也会附到下一轮。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "computer",
        has_preview: false,
        source: "agent/tools/computer_observe/tool.py",
        params: &[
            ToolParam {
                name: "action",
                ty: "string",
                required: true,
                description: "Which observation to perform.",
            },
            ToolParam {
                name: "pid",
                ty: "integer",
                required: false,
                description: "Process id of the target app (from list_apps or launch_app).",
            },
            ToolParam {
                name: "window_id",
                ty: "integer",
                required: false,
                description: "Window handle from list_windows, not the window title. Decimal or 0x-prefixed hex are both accepted.",
            },
            ToolParam {
                name: "screenshot",
                ty: "boolean",
                required: false,
                description: "Write a PNG screenshot next to the run's scratch output and report its path. Defaults to true; the accessibility tree is returned either way.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "computer_control",
        description: "Operate the host desktop through the local cua-driver. This acts on the real machine the agent runs on, not a sandbox. Actions: 'launch_app' (start a Win32 app by path/name, a packaged app by aumid, or URLs with urls), 'click'/'double_click'/'right_click' (pid, window_id, plus either element_token or x/y), 'drag', 'scroll', 'press_key', 'hotkey', 'type_text', 'set_window_frame', 'invoke_menu', 'bring_to_front'. Rules: (1) call computer_observe get_window_state before acting and again after it; element tokens are only valid for the snapshot that produced them. (2) Prefer element_token over x/y: it uses the accessibility invoke path, which does not move the cursor or change focus. (3) delivery_mode defaults to 'background', which never steals the foreground window; if a call returns background_unavailable, retry only that single action with delivery_mode='foreground'. (4) An action may report success without the UI having changed (UWP apps silently ignore synthetic events, effect='unverifiable'): take a new snapshot before retrying, or you may type or click twice. (5) If a call returns stale_element_token, take a new snapshot. Some actions accept driver-native fields not listed here through 'params'. Do NOT launch or drive GUI apps with exec_command (Start-Process, cmd /c start, explorer.exe shell:...) - those paths steal focus and bypass the driver's background-input handling; use this tool instead.",
        description_zh: "通过本机 cua-driver 操作宿主桌面。作用于 agent 运行的真实机器，不是沙箱。动作：'launch_app'（按路径/名称启动 Win32 应用、按 aumid 启动打包应用，或用 urls 打开网址）、'click'/'double_click'/'right_click'（pid、window_id，再加 element_token 或 x/y）、'drag'、'scroll'、'press_key'、'hotkey'、'type_text'、'set_window_frame'、'invoke_menu'、'bring_to_front'。规则：(1) 动作前后都要调用 computer_observe get_window_state；元素 token 只对产生它的快照有效。(2) 优先用 element_token 而不是 x/y：它走无障碍调用路径，不移动光标、不改变焦点。(3) delivery_mode 默认 'background'，绝不抢占前台窗口；某次调用返回 background_unavailable 时，只把那一单个动作用 delivery_mode='foreground' 重试。(4) 动作可能在没有改变界面时报告成功（UWP 应用会静默忽略合成事件，effect='unverifiable'）：重试前先重新快照，否则可能输入或点击两次。(5) 调用返回 stale_element_token 时，重新快照。部分动作可以通过 'params' 传入这里没列出的 driver 原生字段。不要用 exec_command（Start-Process、cmd /c start、explorer.exe shell:...）启动或操作 GUI 应用 —— 那些方式会抢焦点并绕过 driver 的后台输入处理；请改用本工具。",
        permission: "computer",
        scopes: &["once", "session"],
        category: "computer",
        has_preview: true,
        source: "agent/tools/computer_control/tool.py",
        params: &[
            ToolParam {
                name: "action",
                ty: "string",
                required: true,
                description: "Which desktop action to perform.",
            },
            ToolParam {
                name: "pid",
                ty: "integer",
                required: false,
                description: "Target process id (from list_apps or launch_app).",
            },
            ToolParam {
                name: "window_id",
                ty: "integer",
                required: false,
                description: "Target window handle from list_windows (decimal or 0x-prefixed hex).",
            },
            ToolParam {
                name: "element_token",
                ty: "string",
                required: false,
                description: "Token for a control in the last get_window_state snapshot. Preferred over coordinates; it becomes stale after any new snapshot or UI change.",
            },
            ToolParam {
                name: "x",
                ty: "number",
                required: false,
                description: "Client-area x coordinate (pixel path).",
            },
            ToolParam {
                name: "y",
                ty: "number",
                required: false,
                description: "Client-area y coordinate (pixel path).",
            },
            ToolParam {
                name: "from_x",
                ty: "number",
                required: false,
                description: "Drag start x.",
            },
            ToolParam {
                name: "from_y",
                ty: "number",
                required: false,
                description: "Drag start y.",
            },
            ToolParam {
                name: "to_x",
                ty: "number",
                required: false,
                description: "Drag end x.",
            },
            ToolParam {
                name: "to_y",
                ty: "number",
                required: false,
                description: "Drag end y.",
            },
            ToolParam {
                name: "delta_x",
                ty: "number",
                required: false,
                description: "Horizontal scroll delta.",
            },
            ToolParam {
                name: "delta_y",
                ty: "number",
                required: false,
                description: "Vertical scroll delta.",
            },
            ToolParam {
                name: "direction",
                ty: "string",
                required: false,
                description: "Scroll direction when the driver expects a direction rather than a delta.",
            },
            ToolParam {
                name: "amount",
                ty: "number",
                required: false,
                description: "Scroll amount.",
            },
            ToolParam {
                name: "text",
                ty: "string",
                required: false,
                description: "Text to type (type_text).",
            },
            ToolParam {
                name: "key",
                ty: "string",
                required: false,
                description: "Single key to press (press_key).",
            },
            ToolParam {
                name: "keys",
                ty: "array",
                required: false,
                description: "Key combination for hotkey, e.g. ['alt', 'f4'].",
            },
            ToolParam {
                name: "path",
                ty: "string",
                required: false,
                description: "Executable path (launch_app).",
            },
            ToolParam {
                name: "name",
                ty: "string",
                required: false,
                description: "App name (launch_app).",
            },
            ToolParam {
                name: "aumid",
                ty: "string",
                required: false,
                description: "Application user model id for packaged Windows apps (launch_app).",
            },
            ToolParam {
                name: "urls",
                ty: "array",
                required: false,
                description: "URLs to open, one window each (launch_app).",
            },
            ToolParam {
                name: "width",
                ty: "number",
                required: false,
                description: "Window width (set_window_frame).",
            },
            ToolParam {
                name: "height",
                ty: "number",
                required: false,
                description: "Window height (set_window_frame).",
            },
            ToolParam {
                name: "delivery_mode",
                ty: "string",
                required: false,
                description: "Input delivery. Keep 'background' (never steals focus); use 'foreground' only for a single action that returned background_unavailable.",
            },
            ToolParam {
                name: "params",
                ty: "object",
                required: false,
                description: "Driver-native fields for an action not covered by the named parameters.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "ask_user_question",
        description: "Ask the user one to three short questions and wait for the answers. Use it when the decision is genuinely the user's - which of two designs to take, which environment to target, whether to replace something - and the answer changes what you do next. Do not use it to ask permission: tool calls are confirmed by the client, not by you. Ask every question you need in one call (at most three), keep each to a single sentence, give two or three mutually exclusive options, and put the option you recommend first with '(Recommended)' at the end of its label. Do not add an 'Other' option: the client adds a free-form one to every question. The result is JSON keyed by each question's id ('{\"answers\": {\"<id>\": {\"answers\": [...]}}}'); an option the user picked appears as its label, anything they typed appears as another entry, and a question they skipped has an empty list. The wait has no time limit: the call returns when the user answers, or with an empty answer set when no client is connected or the task is stopped - the result says why, and then you decide yourself with the information you have, state the assumption you made, and do not ask again.",
        description_zh: "向用户提出一到三个简短问题并等待回答。当决定确实该由用户来做（两种设计选哪个、以哪个环境为目标、要不要替换某个东西），而且答案会改变你接下来的做法时使用。不要用它申请许可：工具调用由客户端确认，不由你确认。一次调用里把需要问的问题都问完（最多三个），每个问题只用一句话，给出两到三个互斥选项，把推荐项放在第一个并在标签末尾加 '(Recommended)'。不要添加 'Other' 选项：客户端会给每个问题自动加一个自由填写的选项。结果是以每个问题 id 为键的 JSON（'{\"answers\": {\"<id>\": {\"answers\": [...]}}}'）；用户选中的选项以标签形式出现，用户输入的内容作为另一项出现，被跳过的问题得到空数组。等待没有时限：用户回答后调用才返回；只有在没有客户端连接或任务被停止时才返回空答案集，结果会说明原因：用你已有的信息自行决定，说明所做的假设，不要再问一次。",
        permission: "none",
        scopes: &["once", "session", "always"],
        category: "interaction",
        has_preview: false,
        source: "agent/tools/ask_user_question/tool.py",
        params: &[ToolParam {
            name: "questions",
            ty: "array",
            required: true,
            description: "Questions to show the user. Prefer 1 and do not exceed 3.",
        }],
        empty_schema_json: None,
        agent_ids: &["build", "plan", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
    ToolSpec {
        name: "skill_create",
        description: "Save a reusable skill into the skill library. A skill is a folder with a SKILL.md whose frontmatter carries the display name and the description, plus optional Markdown/TXT/JSON/YAML/CSV resource files; a later session picks the skill up from the library by that description. Call it when the user asks to create, capture or formalize a skill - for example 'remember this workflow as a skill' - and after you have clarified with the user what the skill should do.\n\nRules: the 'name' argument is the directory name and must match ^[a-z0-9][a-z0-9._-]{0,63}$ (lowercase ASCII slug, at most 64 characters, e.g. 'weekly-report'); the display name in any language goes into SKILL.md frontmatter 'name' and 'description' says when the skill applies. Content is instruction-only text - no scripts, no binaries. At most 128 files. An existing skill is never overwritten; pick another name or tell the user how to update it. The result says whether the skill was saved and where.",
        description_zh: "把一个可复用的技能保存进技能库。技能是一个含 SKILL.md 的文件夹：frontmatter 写显示名和描述，另可附带 Markdown/TXT/JSON/YAML/CSV 等文本资源；后续会话按描述从库里挑选。当用户要求创建、沉淀或固化一个技能（例如“把这套流程存成技能”）时，先与用户确认技能要做什么，然后调用本工具。\n\n规则：name 参数是目录名，只能用小写字母、数字、点、下划线、连字符（最多 64 字符，如 'weekly-report'）；中文等显示名写在 SKILL.md frontmatter 的 name 里，description 说明触发时机。内容只允许说明性文本——不含脚本、不含二进制。已存在的技能不会被覆盖；请换一个名字，或告知用户如何更新。返回结果说明技能是否已保存及位置。",
        permission: "write",
        scopes: &["once", "session", "always"],
        category: "file",
        has_preview: false,
        source: "agent/tools/skill_create/tool.py",
        params: &[
            ToolParam {
                name: "name",
                ty: "string",
                required: true,
                description: "Lowercase ASCII directory name for the skill, e.g. 'weekly-report'. The display name belongs in SKILL.md frontmatter.",
            },
            ToolParam {
                name: "files",
                ty: "array",
                required: true,
                description: "The skill's files; must include a top-level SKILL.md with frontmatter 'name' and 'description'.",
            },
        ],
        empty_schema_json: None,
        agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
    },
];

pub fn tool_count() -> usize {
    TOOLS.len()
}
