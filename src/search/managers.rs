//! The five manager tables' search: which columns each one reads, and the
//! predicate that reads them.
//!
//! The field lists are the source's hand-written argument lists, kept as data
//! so a test can compare them: `(tool_names || []).join(" ")` is not a column,
//! and `agent_ids` are ids, not names (ADR-043/045/046).

use crate::*;

/// The three manager tables read one fixed field list each, written out in the .jsx:
///
/// ```text
/// ProviderManager.jsx   matchesKeyword(search, provider.name, provider.protocol, provider.base_url)
/// ModelManager.jsx      matchesKeyword(search, model.name, model.provider_name, model.protocol, model.base_url)
/// McpServerManager.jsx  matchesKeyword(search, server.name, server.description, server.transport, server.target)
/// ```
///
/// The lists are the filter, not a comment about it: each page reads its values through
/// its own list, the way `MemoryScope::field_names` works, so a fixture that compares
/// the list to the .jsx is comparing the thing that actually runs. Dropping a column
/// from a hand-written array would not crash — it would only stop finding rows by that
/// column, which is the kind of silence a test has to break on purpose.
/// 源面板递给 `matchesKeyword` 的三列，只给 fixture 对照用：页面现在走
/// `ProviderScope::field_names`，而 `All` 多了一列 `rpm`。
#[cfg(test)]
pub(crate) const PROVIDER_SEARCH_FIELDS: [&str; 3] = ["name", "protocol", "base_url"];

/// 提供商页的搜索范围。源面板没有这一层——它把 `name`、`protocol`、`base_url`
/// 直接递给 `matchesKeyword`——这五个范围是 GUI 端 2026-12-14 按要求补的。
///
/// `All` 是源的三列**加上 `rpm`**：一个页面上看得见的列，在「全部」里搜不到
/// 就会让人以为这列不存在；而 `Rpm` 单独一档是为了在 RPM 撞车时收窄。
/// `PROVIDER_SEARCH_FIELDS` 仍是源的三项，fixture 对照的是它，不受这里影响。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ProviderScope {
    All,
    Name,
    Protocol,
    Url,
    Rpm,
}

impl ProviderScope {
    pub(crate) const OPTIONS: [ProviderScope; 5] = [
        ProviderScope::All,
        ProviderScope::Name,
        ProviderScope::Protocol,
        ProviderScope::Url,
        ProviderScope::Rpm,
    ];

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(
            lang,
            match self {
                ProviderScope::All => "providerSearchScopeAll",
                ProviderScope::Name => "providerSearchScopeName",
                ProviderScope::Protocol => "providerSearchScopeProtocol",
                ProviderScope::Url => "providerSearchScopeUrl",
                ProviderScope::Rpm => "providerSearchScopeRpm",
            },
        )
    }

    pub(crate) fn field_names(self) -> &'static [&'static str] {
        match self {
            ProviderScope::All => &["name", "protocol", "base_url", "rpm"],
            ProviderScope::Name => &["name"],
            ProviderScope::Protocol => &["protocol"],
            ProviderScope::Url => &["base_url"],
            ProviderScope::Rpm => &["rpm"],
        }
    }
}
pub(crate) const MODEL_SEARCH_FIELDS: [&str; 4] = ["name", "provider_name", "protocol", "base_url"];
pub(crate) const MCP_SEARCH_FIELDS: [&str; 4] = ["name", "description", "transport", "target"];

/// MCP 页的搜索范围。源面板没有这一层——它把四列一起递给 `matchesKeyword`——
/// 用户指定了三个范围（名称、命令或 URL、描述），`All` 保留源的四列行为。
/// 标签全部复用已有的键：`mcpListTarget` 就是表头的「命令或 URL」，搜索照显示走。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum McpSearchScope {
    All,
    Name,
    Target,
    Description,
}

impl McpSearchScope {
    /// 下拉里的顺序就是枚举顺序：`全部 → 名称 → 命令或 URL → 描述`。
    pub(crate) const OPTIONS: [McpSearchScope; 4] = [
        McpSearchScope::All,
        McpSearchScope::Name,
        McpSearchScope::Target,
        McpSearchScope::Description,
    ];

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(
            lang,
            match self {
                McpSearchScope::All => "modelFilterAll",
                McpSearchScope::Name => "mcpListName",
                McpSearchScope::Target => "mcpListTarget",
                McpSearchScope::Description => "mcpListDescription",
            },
        )
    }

    pub(crate) fn fields(self, server: &McpServer) -> Vec<&str> {
        match self {
            McpSearchScope::All => mcp_fields(server),
            McpSearchScope::Name => vec![server.name.as_str()],
            McpSearchScope::Target => vec![server.target.as_str()],
            McpSearchScope::Description => vec![server.description.as_str()],
        }
    }
}

/// MCP 页在某个范围内匹配。`All` 与源的四列一字不差。
pub(crate) fn mcp_scope_matches(keyword: &str, scope: McpSearchScope, server: &McpServer) -> bool {
    keyword_matches(keyword, &scope.fields(server))
}

/// MCP 页的传输方式过滤。`None` 是「全部」；值就是行里存的拼写（stdio / sse /
/// http），大小写差异不存在——写入路由统一小写，这里比对原值即可。
pub(crate) fn mcp_transport_matches(filter: Option<&str>, server: &McpServer) -> bool {
    filter.map_or(true, |transport| server.transport == transport)
}

pub(crate) fn model_fields<'a>(model: &'a Model) -> Vec<&'a str> {
    MODEL_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => model.name.as_str(),
            "provider_name" => model.provider_name.as_str(),
            "protocol" => model.protocol.as_str(),
            _ => model.base_url.as_str(),
        })
        .collect()
}

/// 模型页的属性过滤。源面板没有这一层——它只有一个关键词框——这四档
/// （Provider、工具调用、图片输入、思考）是 GUI 端 2026-12-14 按要求补的。
///
/// 三个布尔列各是三态：不筛（`Any`）、只要「是」、只要「否」。两态开关表达不了
/// 「撤销」——点了「只要工具调用」之后没有地方回到全部；第三档就是那个回去的地方。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ModelFlagFilter {
    Any,
    Yes,
    No,
}

impl ModelFlagFilter {
    /// 三态的顺序就是下拉里的顺序：`全部 → 是 → 否`，第三档是回到「不筛」的地方
    /// （与 `ProviderScope::OPTIONS` 同一习惯）。页面按它装菜单，测试引用它钉住档数。
    pub(crate) const OPTIONS: [ModelFlagFilter; 3] = [
        ModelFlagFilter::Any,
        ModelFlagFilter::Yes,
        ModelFlagFilter::No,
    ];

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        tr(
            lang,
            match self {
                ModelFlagFilter::Any => "modelFilterAll",
                ModelFlagFilter::Yes => "yes",
                ModelFlagFilter::No => "no",
            },
        )
    }

    pub(crate) fn matches(self, flag: bool) -> bool {
        match self {
            ModelFlagFilter::Any => true,
            ModelFlagFilter::Yes => flag,
            ModelFlagFilter::No => !flag,
        }
    }
}

/// 模型页在属性过滤下的匹配。Provider 按 `provider_id` 比对——页面上显示的是
/// join 出来的展示名，但选择器列的是当前端点，端点删除后遗留的模型跟着消失，
/// 与「按这个端点找模型」的语义一致；`None` 是不过滤。
pub(crate) fn model_filter_matches(
    provider: Option<&str>,
    tools: ModelFlagFilter,
    image: ModelFlagFilter,
    thinking: ModelFlagFilter,
    model: &Model,
) -> bool {
    provider.map_or(true, |id| model.provider_id == id)
        && tools.matches(model.supports_tool_calls)
        && image.matches(model.supports_image_input)
        && thinking.matches(model.thinking_mode)
}

pub(crate) fn mcp_fields<'a>(server: &'a McpServer) -> Vec<&'a str> {
    MCP_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => server.name.as_str(),
            "description" => server.description.as_str(),
            "transport" => server.transport.as_str(),
            _ => server.target.as_str(),
        })
        .collect()
}

/// 提供商页在某个范围内匹配。`lang` 只影响 RPM 一列：0 在页面上写的是
/// 「不限」的当前语言说法，搜索照显示走——搜得到的必是看得见的。
pub(crate) fn provider_matches(
    keyword: &str,
    scope: ProviderScope,
    lang: Lang,
    provider: &Provider,
) -> bool {
    let fields: Vec<String> = scope
        .field_names()
        .iter()
        .map(|field| match *field {
            "name" => provider.name.clone(),
            "protocol" => provider.protocol.clone(),
            "rpm" if provider.rpm_limit > 0 => provider.rpm_limit.to_string(),
            "rpm" => tr(lang, "providerRpmUnlimited").to_string(),
            _ => provider.base_url.clone(),
        })
        .collect();
    let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
    keyword_matches(keyword, &refs)
}

/// 提供商表一页几行。白名单那张表是源里唯一会翻页的，这里是第二张——所以它
/// **没有源常量可抄**，取与白名单相同的十行（窗口里两张表一屏都放得下十行）。
pub(crate) const PROVIDER_PAGE_SIZE: usize = 10;

/// 一次绘制的提供商列表：命中的行，以及落在那上面的那一页。
///
/// `page` 是 1 起的；越界时按 `total_pages` 夹回来再切行，与
/// `permission_view` 同一套规矩——删掉最后一行不会让页面停在空页上。
pub(crate) struct ProviderView<'a> {
    pub(crate) matched: usize,
    pub(crate) total: usize,
    pub(crate) total_pages: usize,
    pub(crate) page: usize,
    pub(crate) rows: Vec<&'a Provider>,
}

pub(crate) fn provider_view<'a>(
    providers: &'a [Provider],
    keyword: &str,
    scope: ProviderScope,
    lang: Lang,
    page: usize,
) -> ProviderView<'a> {
    let filtered: Vec<&Provider> = providers
        .iter()
        .filter(|provider| provider_matches(keyword, scope, lang, provider))
        .collect();
    let total_pages = filtered.len().div_ceil(PROVIDER_PAGE_SIZE).max(1);
    let page = page.clamp(1, total_pages);
    let start = (page - 1) * PROVIDER_PAGE_SIZE;
    let rows = filtered
        .iter()
        .skip(start)
        .take(PROVIDER_PAGE_SIZE)
        .copied()
        .collect();
    ProviderView {
        matched: filtered.len(),
        total: providers.len(),
        total_pages,
        page,
        rows,
    }
}

pub(crate) fn model_matches(keyword: &str, model: &Model) -> bool {
    keyword_matches(keyword, &model_fields(model))
}

/// The source's four-column MCP match. The page reads a scope now, so this
/// survives only for the fixture test that pins the source behavior.
#[cfg(test)]
pub(crate) fn mcp_matches(keyword: &str, server: &McpServer) -> bool {
    keyword_matches(keyword, &mcp_fields(server))
}

/// 智能体页与工作区页的字段表，与上面三张同一个形状：参数列表就是过滤器。
///
/// 唯一的例外是智能体页的第一条。源写的不是 `agent.name`，而是
/// `agentDisplayName(agent, translate)`：内置的三行（`build` / `ask` / `plan`）在源里
/// 显示并搜索的是译名（构建 / 问答 / 规划），英文 `name` 反而搜不到——搜 `build`
/// 在源里一行都不中。本端 ADR-017 已定名称列显示 `agent.name`，搜索跟着显示走：
/// 搜得到的必是看得见的。夹具里 `display_name` 这个标签就是这一处，ADR-045 记下
/// 这笔交易，两边的偏差各有用例钉住。
///
/// 后两条也照抄源的写法：`(agent.tool_names || []).join(" ")` 与
/// `(agent.skill_names || []).join(" ")` 是拼成一个字符串再匹配，不是逐个匹配；
/// `NULL`（全部工具）join 出空串，与源的 `?? []` 一致。
pub(crate) const AGENT_SEARCH_FIELDS: [&str; 4] =
    ["name", "description", "tool_names", "skill_names"];
pub(crate) const WORKSPACE_SEARCH_FIELDS: [&str; 2] = ["name", "root_path"];

pub(crate) fn agent_fields(agent: &Agent) -> Vec<(&'static str, String)> {
    AGENT_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => (*field, agent.name.clone()),
            "description" => (*field, agent.description.clone()),
            "tool_names" => (
                *field,
                agent
                    .tool_names
                    .as_ref()
                    .map(|names| names.join(" "))
                    .unwrap_or_default(),
            ),
            _ => (*field, agent.skill_names.join(" ")),
        })
        .collect()
}

pub(crate) fn workspace_fields(workspace: &Workspace) -> Vec<(&'static str, String)> {
    WORKSPACE_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => (*field, workspace.name.clone()),
            _ => (*field, workspace.root_path.clone()),
        })
        .collect()
}

/// 一张表的字段值，按表的顺序。测试也用它：去掉一列重算，就能证明那一列真的在
/// 起作用，而不是被别的列顺带命中。
pub(crate) fn field_values<'a>(fields: &'a [(&'static str, String)]) -> Vec<&'a str> {
    fields.iter().map(|(_, value)| value.as_str()).collect()
}

pub(crate) fn agent_matches(keyword: &str, agent: &Agent) -> bool {
    keyword_matches(keyword, &field_values(&agent_fields(agent)))
}

pub(crate) fn workspace_matches(keyword: &str, workspace: &Workspace) -> bool {
    keyword_matches(keyword, &field_values(&workspace_fields(workspace)))
}

/// 工具页的字段表。源写的是四条参数，其中第二、三条是同一种东西的两种语言：
///
/// ```text
/// matchesKeyword(search,
///                tool.name,
///                tool.description,                          // 英文源
///                localizedText(tool, locale)?.description,  // zh-CN 译名
///                (tool.agent_ids || []).join(" "))          // 智能体的 **id**
/// ```
///
/// 后两条容易看漏：一是两本描述**都**参与匹配，源在 useMemo 上方写死了「切换只改
/// 显示，不改关键词能搜到什么」；二是最后一条是 id 不是名字，`_agent_ids_by_tool`
/// 取的是 `agent.agent_id`。本端 `ToolSpec::agent_ids` 就是这个 join 的结果。
pub(crate) const TOOL_SEARCH_FIELDS: [&str; 4] =
    ["name", "description", "description_zh", "agent_ids"];

/// 四个值按表的顺序排好。参数是值而不是 `&ToolSpec`，因为 `ToolSpec` 借用的是
/// `'static` 字符串，夹具没法造一个；测试要能传一棵假的 id 列表进来，才能说清楚
/// 「匹配的是 id，不是名字」。
pub(crate) fn tool_fields(
    name: &str,
    description: &str,
    description_zh: &str,
    agent_ids: &[&str],
) -> Vec<(&'static str, String)> {
    TOOL_SEARCH_FIELDS
        .iter()
        .map(|field| match *field {
            "name" => (*field, name.to_string()),
            "description" => (*field, description.to_string()),
            "description_zh" => (*field, description_zh.to_string()),
            _ => (*field, agent_ids.join(" ")),
        })
        .collect()
}

pub(crate) fn tool_matches(keyword: &str, tool: &ToolSpec) -> bool {
    keyword_matches(
        keyword,
        &field_values(&tool_fields(
            tool.name,
            tool.description,
            tool.description_zh,
            tool.agent_ids,
        )),
    )
}
