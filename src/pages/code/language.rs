//! Monaco language ids and tree-sitter grammar ids for coding-mode paths
//! (ADR-134), split out of `model.rs` so both files stay below the size rule.

/// Monaco language ids from `web-admin/src/utils/language.js`, plus the file
/// kinds the agent writes that the source map missed (ADR-134: jsonl, diff /
/// patch, protobuf, scala, svelte, zig, astro, elixir, erb, ejs, graphql).
/// Monaco language ids from `web-admin/src/utils/language.js`, plus the file
/// kinds the agent writes that the source map missed (ADR-134: jsonl, diff /
/// patch, protobuf, scala, svelte, zig, astro, elixir, erb, ejs, graphql).
const LANGUAGE_BY_EXTENSION: [(&str, &str); 63] = [
    ("astro", "astro"),
    ("bash", "shell"),
    ("c", "c"),
    ("cc", "cpp"),
    ("cfg", "ini"),
    ("cjs", "javascript"),
    ("conf", "ini"),
    ("cpp", "cpp"),
    ("cs", "csharp"),
    ("css", "css"),
    ("cxx", "cpp"),
    ("dart", "dart"),
    ("diff", "diff"),
    ("ejs", "ejs"),
    ("elixir", "elixir"),
    ("erb", "erb"),
    ("ex", "elixir"),
    ("go", "go"),
    ("gql", "graphql"),
    ("graphql", "graphql"),
    ("h", "c"),
    ("hpp", "cpp"),
    ("htm", "html"),
    ("html", "html"),
    ("ini", "ini"),
    ("java", "java"),
    ("js", "javascript"),
    ("json", "json"),
    ("jsonc", "json"),
    ("jsonl", "json"),
    ("jsx", "javascript"),
    ("kt", "kotlin"),
    ("kts", "kotlin"),
    ("less", "less"),
    ("lua", "lua"),
    ("markdown", "markdown"),
    ("md", "markdown"),
    ("mjs", "javascript"),
    ("patch", "diff"),
    ("php", "php"),
    ("proto", "proto"),
    ("ps1", "powershell"),
    ("py", "python"),
    ("pyi", "python"),
    ("rb", "ruby"),
    ("rs", "rust"),
    ("sc", "scala"),
    ("scala", "scala"),
    ("scss", "scss"),
    ("sh", "shell"),
    ("sql", "sql"),
    ("svelte", "svelte"),
    ("svg", "xml"),
    ("swift", "swift"),
    ("toml", "ini"),
    ("ts", "typescript"),
    ("tsx", "typescript"),
    ("vue", "html"),
    ("xml", "xml"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("zig", "zig"),
    ("zsh", "shell"),
];

/// The tree-sitter grammar id gpui-component ships for a Monaco language id
/// (ADR-134). The two vocabularies differ: `shell` is `bash` there, `ini` /
/// `toml` both ride on the TOML grammar, `xml` on HTML's, and gpui-component
/// has no PowerShell or Dockerfile grammar. Those last three fall back to the
/// closest grammar (bash / html) rather than losing colour entirely.
const GRAMMAR_BY_LANGUAGE: [(&str, &str); 37] = [
    ("astro", "astro"),
    ("c", "c"),
    ("cpp", "cpp"),
    ("csharp", "csharp"),
    ("css", "css"),
    ("diff", "diff"),
    ("dockerfile", "bash"),
    ("ejs", "ejs"),
    ("elixir", "elixir"),
    ("erb", "erb"),
    ("go", "go"),
    ("graphql", "graphql"),
    ("html", "html"),
    ("ini", "toml"),
    ("java", "java"),
    ("javascript", "javascript"),
    ("json", "json"),
    ("kotlin", "kotlin"),
    ("lua", "lua"),
    ("makefile", "make"),
    ("markdown", "markdown"),
    ("php", "php"),
    ("powershell", "bash"),
    ("proto", "proto"),
    ("python", "python"),
    ("ruby", "ruby"),
    ("rust", "rust"),
    ("scala", "scala"),
    ("scss", "css"),
    ("shell", "bash"),
    ("sql", "sql"),
    ("svelte", "svelte"),
    ("swift", "swift"),
    ("typescript", "typescript"),
    ("xml", "html"),
    ("yaml", "yaml"),
    ("zig", "zig"),
];

/// The grammar id for a workspace-relative path. Only the last segment is read
/// so a directory named `json/` does not decide the grammar of its contents.
pub(crate) fn code_language_for_path(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or("").to_lowercase();
    match name.as_str() {
        "dockerfile" => return "dockerfile",
        "makefile" => return "makefile",
        _ => {}
    }
    if let Some((_, extension)) = name.rsplit_once('.')
        && let Some((_, language)) = LANGUAGE_BY_EXTENSION
            .iter()
            .find(|(known, _)| *known == extension)
    {
        return language;
    }
    "plaintext"
}

/// The grammar id to hand to `EditorState::language` for a workspace-relative
/// path; `plaintext` means no colouring. Kept apart from
/// `code_language_for_path` because the status bar keeps the source's Monaco
/// vocabulary while gpui-component's tree-sitter grammars use their own names.
pub(crate) fn code_grammar_for_path(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or("").to_lowercase();
    // `.tsx` is TypeScript's own language id in Monaco, but gpui-component ships
    // a separate TSX grammar that understands the JSX tags inside it.
    if name.ends_with(".tsx") {
        return "tsx";
    }
    let language = code_language_for_path(path);
    GRAMMAR_BY_LANGUAGE
        .iter()
        .find(|(monaco, _)| *monaco == language)
        .map(|(_, grammar)| *grammar)
        .unwrap_or("plaintext")
}
