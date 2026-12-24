//! The tools page's two network backend tabs (source `WebSearchManager.jsx` /
//! `WebFetchManager.jsx`): current source line, provider dropdown, masked API
//! key, endpoint override, Save, and the source's hint sentences.
//!
//! The save path mirrors `PUT /api/admin/web-search` / `web-fetch`: the store
//! canonicalises the provider, trims the key and endpoint, and stores one row.
//! `reload_network` then re-reads the loaders, so the page shows what the next
//! search / fetch will actually obey.

use std::rc::Rc;

use gpui_kit::component::Disableable as _;

use crate::*;

/// The four backend inputs plus the provider choices. Created in `construct` /
/// `empty`; `sync_web_backend_form` re-seeds them from `data.network`.
pub(crate) struct WebBackendInputs {
    pub(crate) search_provider: String,
    pub(crate) fetch_provider: String,
    pub(crate) search_key: Entity<InputState>,
    pub(crate) search_base: Entity<InputState>,
    pub(crate) fetch_key: Entity<InputState>,
    pub(crate) fetch_base: Entity<InputState>,
    pub(crate) subscriptions: [Subscription; 4],
}

fn masked_key_input(
    window: &mut Window,
    cx: &mut Context<Shell>,
    value: String,
    placeholder: &'static str,
) -> Entity<InputState> {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    });
    input.update(cx, |state, cx| state.set_masked(true, window, cx));
    input
}

pub(crate) fn web_backend_inputs(
    window: &mut Window,
    cx: &mut Context<Shell>,
    network: &NetworkBackends,
    lang: Lang,
) -> WebBackendInputs {
    let search_key = masked_key_input(
        window,
        cx,
        network.search.api_key.clone(),
        tr(lang, "webSearchApiKeyPlaceholder"),
    );
    let search_base = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(tr(lang, "webSearchBaseUrlPlaceholder"))
            .default_value(network.search.base_url.clone())
    });
    let fetch_key = masked_key_input(
        window,
        cx,
        network.fetch.api_key.clone(),
        tr(lang, "webFetchApiKeyPlaceholder"),
    );
    let fetch_base = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(tr(lang, "webFetchBaseUrlPlaceholder"))
            .default_value(network.fetch.base_url.clone())
    });
    let subscriptions = [
        cx.subscribe(&search_key, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&search_base, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&fetch_key, |_, _, _: &InputEvent, cx| cx.notify()),
        cx.subscribe(&fetch_base, |_, _, _: &InputEvent, cx| cx.notify()),
    ];
    WebBackendInputs {
        search_provider: network.search.provider.clone(),
        fetch_provider: network.fetch.provider.clone(),
        search_key,
        search_base,
        fetch_key,
        fetch_base,
        subscriptions,
    }
}

/// The locale keys one backend tab prints.
struct BackendKeys {
    current_source: &'static str,
    provider: &'static str,
    api_key: &'static str,
    base_url: &'static str,
    save: &'static str,
    hint: &'static str,
    key_missing: &'static str,
    keyless: &'static str,
}

fn backend_keys(tab: ToolsTab) -> BackendKeys {
    match tab {
        ToolsTab::WebSearch => BackendKeys {
            current_source: "webSearchCurrentSource",
            provider: "webSearchProvider",
            api_key: "webSearchApiKey",
            base_url: "webSearchBaseUrl",
            save: "webSearchSave",
            hint: "webSearchHint",
            key_missing: "webSearchKeyMissing",
            keyless: "webSearchKeyless",
        },
        _ => BackendKeys {
            current_source: "webFetchCurrentSource",
            provider: "webFetchProvider",
            api_key: "webFetchApiKey",
            base_url: "webFetchBaseUrl",
            save: "webFetchSave",
            hint: "webFetchHint",
            key_missing: "webFetchKeyMissing",
            keyless: "webFetchBuiltinHint",
        },
    }
}

fn backend_config(shell: &Shell, tab: ToolsTab) -> &WebBackendConfig {
    match tab {
        ToolsTab::WebSearch => &shell.data.network.search,
        _ => &shell.data.network.fetch,
    }
}

fn backend_providers(tab: ToolsTab) -> &'static [dao_rs::ProviderSpec] {
    match tab {
        ToolsTab::WebSearch => &dao_rs::SEARCH_PROVIDERS,
        _ => &dao_rs::FETCH_PROVIDERS,
    }
}

fn selected_provider(shell: &Shell, tab: ToolsTab) -> &str {
    match tab {
        ToolsTab::WebSearch => &shell.web_search_provider,
        _ => &shell.web_fetch_provider,
    }
}

/// The source's `changed`: a save is offered only when one of the three fields
/// differs from the config the loader just answered.
pub(crate) fn web_backend_changed(
    config: &WebBackendConfig,
    provider: &str,
    api_key: &str,
    base_url: &str,
) -> bool {
    provider != config.provider || api_key != config.api_key || base_url != config.base_url
}

/// The source's `keyMissing`: only a provider that needs a key, and only when
/// the field is blank after trimming.
pub(crate) fn web_backend_key_missing(
    providers: &[dao_rs::ProviderSpec],
    provider: &str,
    api_key: &str,
) -> bool {
    dao_rs::provider_spec(providers, provider).is_some_and(|spec| spec.needs_key)
        && api_key.trim().is_empty()
}

/// `当前来源: 数据库 / 环境变量`, the source's first line on both tabs.
pub(crate) fn web_backend_source_label(lang: Lang, tab: ToolsTab, source: &str) -> String {
    let key = match (tab, source) {
        (ToolsTab::WebSearch, "database") => "webSearchSourceDb",
        (ToolsTab::WebSearch, _) => "webSearchSourceEnv",
        (_, "database") => "webFetchSourceDb",
        _ => "webFetchSourceEnv",
    };
    tr(lang, key).to_string()
}

fn backend_field(theme: &Theme, label: &'static str, control: impl IntoElement) -> Div {
    v_flex()
        .w_full()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(control)
}

impl Shell {
    /// Re-seed one backend form from the loaded config. Called on construction,
    /// on tab switch (the source remounts the manager), after save and on refresh.
    pub(crate) fn sync_web_backend_form(
        &mut self,
        tab: ToolsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match tab {
            ToolsTab::WebSearch => {
                let config = self.data.network.search.clone();
                self.web_search_provider = config.provider;
                self.web_search_key_input
                    .update(cx, |state, cx| state.set_value(config.api_key, window, cx));
                self.web_search_base_input
                    .update(cx, |state, cx| state.set_value(config.base_url, window, cx));
            }
            ToolsTab::WebFetch => {
                let config = self.data.network.fetch.clone();
                self.web_fetch_provider = config.provider;
                self.web_fetch_key_input
                    .update(cx, |state, cx| state.set_value(config.api_key, window, cx));
                self.web_fetch_base_input
                    .update(cx, |state, cx| state.set_value(config.base_url, window, cx));
            }
            ToolsTab::Catalog => {}
        }
    }

    /// The Save button. The store owns the validation; its sentence lands under
    /// the form when the write is refused, and the inputs stay as typed.
    pub(crate) fn save_web_backend(
        &mut self,
        tab: ToolsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tools_write_error = None;
        let (provider, api_key, base_url) = match tab {
            ToolsTab::WebSearch => (
                self.web_search_provider.clone(),
                self.web_search_key_input.read(cx).value().to_string(),
                self.web_search_base_input.read(cx).value().to_string(),
            ),
            ToolsTab::WebFetch => (
                self.web_fetch_provider.clone(),
                self.web_fetch_key_input.read(cx).value().to_string(),
                self.web_fetch_base_input.read(cx).value().to_string(),
            ),
            ToolsTab::Catalog => return,
        };
        let result = {
            let Some(store) = &self.store else {
                return;
            };
            match tab {
                ToolsTab::WebSearch => store
                    .set_web_search_config(&provider, &api_key, &base_url)
                    .map(|_| ()),
                _ => store
                    .set_web_fetch_config(&provider, &api_key, &base_url)
                    .map(|_| ()),
            }
        };
        match result {
            Ok(()) => match self.reload_network() {
                Ok(()) => self.sync_web_backend_form(tab, window, cx),
                Err(error) => self.tools_write_error = Some(error),
            },
            Err(error) => self.tools_write_error = Some(error.detail().to_string()),
        }
        cx.notify();
    }

    /// The titlebar refresh button: the catalog re-reads the agents (the tool
    /// catalog itself is code), the two network tabs re-read their settings.
    pub(crate) fn refresh_tools_tab(
        &mut self,
        tab: ToolsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tools_write_error = None;
        match tab {
            ToolsTab::Catalog => {
                if let Err(error) = self.reload_agents() {
                    self.tools_write_error = Some(error);
                }
            }
            ToolsTab::WebSearch | ToolsTab::WebFetch => match self.reload_network() {
                Ok(()) => self.sync_web_backend_form(tab, window, cx),
                Err(error) => self.tools_write_error = Some(error),
            },
        }
        cx.notify();
    }

    /// One network backend tab, drawn as the source's form: source line, provider
    /// dropdown, masked key, endpoint override, Save, then the hint sentences.
    pub(crate) fn web_backend_form(
        &self,
        tab: ToolsTab,
        theme: &Theme,
        weak: WeakEntity<Self>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let lang = self.lang;
        let keys = backend_keys(tab);
        let config = backend_config(self, tab);
        let providers = backend_providers(tab);
        let provider = selected_provider(self, tab).to_string();
        let (key_input, base_input) = match tab {
            ToolsTab::WebSearch => (&self.web_search_key_input, &self.web_search_base_input),
            _ => (&self.web_fetch_key_input, &self.web_fetch_base_input),
        };
        let api_key = key_input.read(cx).value().to_string();
        let base_url = base_input.read(cx).value().to_string();
        let changed = web_backend_changed(config, &provider, &api_key, &base_url);
        let selected = dao_rs::provider_spec(providers, &provider);
        let needs_key = selected.is_some_and(|spec| spec.needs_key);
        let key_missing = web_backend_key_missing(providers, &provider, &api_key);
        let provider_label = selected
            .map(|spec| spec.label.to_string())
            .unwrap_or_else(|| provider.clone());

        let mut options = Vec::with_capacity(providers.len());
        for spec in providers {
            let target = weak.clone();
            let name = spec.name.to_string();
            options.push(SelectOption {
                label: spec.label.to_string(),
                active: spec.name == provider,
                pick: Rc::new(move |_, _, cx| {
                    let picked = name.clone();
                    let _ = target.update(cx, |this, cx| {
                        match tab {
                            ToolsTab::WebSearch => this.web_search_provider = picked,
                            _ => this.web_fetch_provider = picked,
                        }
                        cx.notify();
                    });
                }),
            });
        }
        let provider_dropdown = dropdown_button(
            SharedString::from(format!("web-backend-provider-{}", tab.id())),
            provider_label,
            options,
            Anchor::TopLeft,
        );

        let save_target = weak.clone();
        let mut save = Button::new(SharedString::from(format!("web-backend-save-{}", tab.id())))
            .primary()
            .compact()
            .text_xs()
            .label(tr(lang, keys.save))
            .disabled(!changed);
        if changed {
            save = save.on_click(move |_, window, app| {
                let _ = save_target.update(app, |this, cx| {
                    this.save_web_backend(tab, window, cx);
                });
            });
        }

        let source_line = format!(
            "{}: {}",
            tr(lang, keys.current_source),
            web_backend_source_label(lang, tab, &config.source)
        );
        let mut form = v_flex()
            .w_full()
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(source_line),
            )
            .child(backend_field(
                theme,
                tr(lang, keys.provider),
                provider_dropdown,
            ))
            .child(backend_field(
                theme,
                tr(lang, keys.api_key),
                Input::new(key_input).mask_toggle(),
            ))
            .child(backend_field(
                theme,
                tr(lang, keys.base_url),
                Input::new(base_input).cleanable(true),
            ))
            .child(h_flex().child(save))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, keys.hint)),
            );
        if needs_key {
            if key_missing {
                form = form.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(lang, keys.key_missing)),
                );
            }
        } else {
            form = form.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, keys.keyless)),
            );
        }
        if tab == ToolsTab::WebFetch && provider == "deepseek" {
            form = form.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(lang, "webFetchDeepseekHint")),
            );
        }
        let id = match tab {
            ToolsTab::WebSearch => "tools-websearch-scroll",
            _ => "tools-webfetch-scroll",
        };
        v_flex()
            .id(id)
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .child(form)
            .into_any_element()
    }
}
