//! The `network` tools, in registry order: ``web_search`, `web_fetch`, `web_browser`, `vault_http``.

use super::{ToolParam, ToolSpec};

pub(super) const WEB_SEARCH: ToolSpec = ToolSpec {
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
};

pub(super) const WEB_FETCH: ToolSpec = ToolSpec {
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
};

pub(super) const WEB_BROWSER: ToolSpec = ToolSpec {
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
};

pub(super) const VAULT_HTTP: ToolSpec = ToolSpec {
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
};
