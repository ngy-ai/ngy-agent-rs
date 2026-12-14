//! The `task` tools, in registry order: ``todo_write`, `task_create`, `task_update`, `task_list`, `task_get`, `task_claim`, `task_complete`, `workflow`, `team_spawn`, `team_send`, `team_status`, `team_shutdown``.

use super::{ToolParam, ToolSpec};

pub(super) const TODO_WRITE: ToolSpec = ToolSpec {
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
};

pub(super) const TASK_CREATE: ToolSpec = ToolSpec {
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
};

pub(super) const TASK_UPDATE: ToolSpec = ToolSpec {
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
};

pub(super) const TASK_LIST: ToolSpec = ToolSpec {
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
};

pub(super) const TASK_GET: ToolSpec = ToolSpec {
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
};

pub(super) const TASK_CLAIM: ToolSpec = ToolSpec {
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
};

pub(super) const TASK_COMPLETE: ToolSpec = ToolSpec {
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
};

pub(super) const WORKFLOW: ToolSpec = ToolSpec {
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
};

pub(super) const TEAM_SPAWN: ToolSpec = ToolSpec {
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
};

pub(super) const TEAM_SEND: ToolSpec = ToolSpec {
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
};

pub(super) const TEAM_STATUS: ToolSpec = ToolSpec {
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
};

pub(super) const TEAM_SHUTDOWN: ToolSpec = ToolSpec {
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
};
