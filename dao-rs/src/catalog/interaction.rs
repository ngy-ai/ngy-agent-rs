//! The `interaction` tools, in registry order: ``ask_user_question``.

use super::{ToolParam, ToolSpec};

pub(super) const ASK_USER_QUESTION: ToolSpec = ToolSpec {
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
        default_value: None,
        options: &[],
    }],
    empty_schema_json: None,
    agent_ids: &["build", "plan", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
};
