//! The `shell` tools, in registry order: ``exec_command`, `write_stdin``.

use super::{ToolParam, ToolSpec};

pub(super) const EXEC_COMMAND: ToolSpec = ToolSpec {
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
};

pub(super) const WRITE_STDIN: ToolSpec = ToolSpec {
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
};
