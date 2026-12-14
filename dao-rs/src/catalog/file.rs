//! The `file` tools, in registry order: ``glob`, `grep`, `read_file`, `edit_file`, `write_file`, `delete_file`, `skill_create``.

use super::{ToolParam, ToolSpec};

pub(super) const GLOB: ToolSpec = ToolSpec {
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
};

pub(super) const GREP: ToolSpec = ToolSpec {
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
};

pub(super) const READ_FILE: ToolSpec = ToolSpec {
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
};

pub(super) const EDIT_FILE: ToolSpec = ToolSpec {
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
};

pub(super) const WRITE_FILE: ToolSpec = ToolSpec {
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
};

pub(super) const DELETE_FILE: ToolSpec = ToolSpec {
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
};

pub(super) const SKILL_CREATE: ToolSpec = ToolSpec {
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
};
