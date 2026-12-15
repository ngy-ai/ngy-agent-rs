//! The `compute` tools, in registry order: ``code_interpreter``.

use super::{ToolParam, ToolSpec};

pub(super) const CODE_INTERPRETER: ToolSpec = ToolSpec {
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
        default_value: None,
        options: &[],
    }],
    empty_schema_json: None,
    agent_ids: &["build", "d21796d8-0c25-4c77-b296-81e3ce847b25"],
};
