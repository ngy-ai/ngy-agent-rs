//! The `other` tools, in registry order: ``memory_search`, `memory_save`, `subagent``.

use super::{ToolParam, ToolSpec};

pub(super) const MEMORY_SEARCH: ToolSpec = ToolSpec {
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
            default_value: None,
            options: &[],
        },
        ToolParam {
            name: "limit",
            ty: "integer",
            required: false,
            description: "How many notes to read back, at most 10 and 5 by default.",
            default_value: None,
            options: &[],
        },
    ],
    empty_schema_json: None,
    agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
};

pub(super) const MEMORY_SAVE: ToolSpec = ToolSpec {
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
            default_value: None,
            options: &[],
        },
        ToolParam {
            name: "type",
            ty: "string",
            required: true,
            description: "user = a lasting preference of the user (tooling, style, language); feedback = working feedback that still applies next time (how to do the work); project = a stable fact about the project (decisions, constraints, layout); reference = where something lives outside the repo (a page, a ticket, a system).",
            default_value: None,
            options: &["user", "feedback", "project", "reference"],
        },
        ToolParam {
            name: "description",
            ty: "string",
            required: true,
            description: "One line for the memory index: what this note is about, not a summary of the whole body. At most 200 characters.",
            default_value: None,
            options: &[],
        },
        ToolParam {
            name: "body",
            ty: "string",
            required: true,
            description: "The note itself, in the user's language: what was learned and what a later session needs in order to act on it. At most 4000 characters.",
            default_value: None,
            options: &[],
        },
        ToolParam {
            name: "scope",
            ty: "string",
            required: true,
            description: "'persistent' when the fact still matters in a later session (this is the only value that gets stored); 'current_task' when it only constrains the work at hand.",
            default_value: None,
            options: &["persistent", "current_task"],
        },
    ],
    empty_schema_json: None,
    agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
};

pub(super) const SUBAGENT: ToolSpec = ToolSpec {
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
        default_value: None,
        options: &[],
    }],
    empty_schema_json: None,
    agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
};
