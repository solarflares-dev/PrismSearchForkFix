use std::{
    fmt::Write as _,
    net::{IpAddr, SocketAddr},
    num::NonZeroU16,
    sync::Arc,
};

use axum::{
    Form,
    extract::{ConnectInfo, State, rejection::FormRejection},
    http::{HeaderMap, StatusCode, header, uri::Authority},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;

use crate::{
    Server, build_app,
    config::{AiOverview, BrowserSearch, Config, FaviconMode, Theme},
    providers::ALL,
    same_site,
    view::escape,
};

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum KeyAction {
    #[default]
    Keep,
    Remove,
}

impl KeyAction {
    fn apply(
        self,
        input: Option<String>,
        saved: Option<String>,
    ) -> Result<Option<String>, &'static str> {
        match self {
            Self::Keep => Ok(input.or(saved)),
            Self::Remove if input.is_none() => Ok(None),
            Self::Remove => {
                Err("Enter a new key or remove the saved key for a provider, not both.")
            }
        }
    }
}

#[derive(Deserialize)]
pub struct SettingsForm {
    bind: SocketAddr,
    source_1: String,
    source_2: String,
    source_3: String,
    source_4: String,
    #[serde(default)]
    source_5: String,
    #[serde(default)]
    source_6: String,
    #[serde(default)]
    source_7: String,
    #[serde(default)]
    source_8: String,
    #[serde(default)]
    brave_search_api_key: String,
    #[serde(default)]
    brave_key_action: KeyAction,
    #[serde(default)]
    marginalia_api_key: String,
    #[serde(default)]
    marginalia_key_action: KeyAction,
    #[serde(default)]
    merriam_webster_api_key: String,
    #[serde(default)]
    merriam_webster_key_action: KeyAction,
    #[serde(default)]
    groq_api_key: String,
    #[serde(default)]
    groq_key_action: KeyAction,
    ai_overview: Option<AiOverview>,
    local_ai_port: Option<NonZeroU16>,
    local_ai_model: Option<String>,
    #[serde(default)]
    local_ai_api_key: String,
    #[serde(default)]
    local_ai_key_action: KeyAction,
    #[serde(default)]
    yacy_port: Option<NonZeroU16>,
    theme: Theme,
    theme_css: String,
    i2p_proxy: String,
    #[serde(default)]
    require_i2p: bool,
    browser_search: Option<BrowserSearch>,
    result_limit: usize,
    timeout_seconds: u64,
    concurrent_searches: usize,
    #[serde(default)]
    weather: bool,
    #[serde(default)]
    map_previews: bool,
    #[serde(default)]
    favicon_mode: FaviconMode,
}

impl SettingsForm {
    fn into_config(self, current: &Config) -> Result<Config, &'static str> {
        let sources = [
            self.source_1,
            self.source_2,
            self.source_3,
            self.source_4,
            self.source_5,
            self.source_6,
            self.source_7,
            self.source_8,
        ]
        .into_iter()
        .filter(|source| !source.is_empty())
        .map(|source| {
            ALL.into_iter()
                .find(|provider| provider.id() == source.trim())
                .ok_or("Unknown search source.")
        })
        .collect::<Result<Vec<_>, _>>()?;
        let optional = |value: String| (!value.trim().is_empty()).then(|| value.trim().to_owned());
        Ok(Config {
            bind: self.bind,
            sources,
            brave_search_api_key: self.brave_key_action.apply(
                optional(self.brave_search_api_key),
                current.brave_search_api_key.clone(),
            )?,
            marginalia_api_key: self.marginalia_key_action.apply(
                optional(self.marginalia_api_key),
                current.marginalia_api_key.clone(),
            )?,
            merriam_webster_api_key: self.merriam_webster_key_action.apply(
                optional(self.merriam_webster_api_key),
                current.merriam_webster_api_key.clone(),
            )?,
            groq_api_key: self
                .groq_key_action
                .apply(optional(self.groq_api_key), current.groq_api_key.clone())?,
            ai_overview: self.ai_overview.unwrap_or(current.ai_overview),
            local_ai_port: self.local_ai_port.unwrap_or(current.local_ai_port),
            local_ai_model: self
                .local_ai_model
                .map_or_else(|| current.local_ai_model.clone(), optional),
            local_ai_api_key: self.local_ai_key_action.apply(
                optional(self.local_ai_api_key),
                current.local_ai_api_key.clone(),
            )?,
            yacy_port: self.yacy_port.unwrap_or(current.yacy_port),
            theme: self.theme,
            theme_css: optional(self.theme_css),
            i2p_proxy: optional(self.i2p_proxy),
            require_i2p: self.require_i2p,
            browser_search: self.browser_search.unwrap_or(current.browser_search),
            result_limit: self.result_limit,
            timeout_seconds: self.timeout_seconds,
            concurrent_searches: self.concurrent_searches,
            weather: self.weather,
            map_previews: self.map_previews,
            favicon_mode: self.favicon_mode,
            custom_css: String::new(),
        })
    }
}

pub async fn show(
    State(server): State<Arc<Server>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if !local_request(peer, &headers) {
        return local_only();
    }
    let app = server.app.read().await;
    render(StatusCode::OK, Some(&app.config), None)
}

pub async fn save(
    State(server): State<Arc<Server>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    form: Result<Form<SettingsForm>, FormRejection>,
) -> Response {
    if !local_request(peer, &headers) {
        return local_only();
    }
    if !same_site(&headers)
        || (!headers.contains_key(header::ORIGIN)
            && headers
                .get("sec-fetch-site")
                .is_none_or(|site| site != "same-origin"))
    {
        return render(
            StatusCode::FORBIDDEN,
            None,
            Some("Settings can only be saved from this site."),
        );
    }
    let mut current = server.app.write().await;
    let error = |message: &str| {
        render(
            StatusCode::BAD_REQUEST,
            Some(&current.config),
            Some(message),
        )
    };
    let Ok(Form(form)) = form else {
        return error("Invalid settings. Check the listen address and numeric fields.");
    };
    let mut config = match form.into_config(&current.config) {
        Ok(config) => config,
        Err(message) => return error(message),
    };
    if let Err(err) = config.validate() {
        return error(&err.to_string());
    }
    if config.load_css(&server.config_path).is_err() {
        return error("The stylesheet must be a readable CSS file of at most 64 KiB.");
    }
    let Ok(app) = build_app(config) else {
        return error("Could not configure the search clients.");
    };
    if app.config.ai_overview == AiOverview::Groq && app.overview.is_none() {
        return error("Add a Groq API key before enabling AI Overview.");
    }
    if app.config.save(&server.config_path).is_err() {
        return error("Could not save the configuration file. Running settings are unchanged.");
    }
    let message = if server.bind == app.config.bind {
        "Settings saved."
    } else {
        "Settings saved. Restart PrismSearch to change the listen address."
    };
    *current = Arc::new(app);
    render(StatusCode::OK, Some(&current.config), Some(message))
}

fn local_request(peer: SocketAddr, headers: &HeaderMap) -> bool {
    peer.ip().to_canonical().is_loopback()
        && !["forwarded", "x-forwarded-for", "x-forwarded-host"]
            .iter()
            .any(|name| headers.contains_key(*name))
        && headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok())
            .and_then(|host| host.parse::<Authority>().ok())
            .is_some_and(|authority| {
                let host = authority.host();
                host.eq_ignore_ascii_case("localhost")
                    || host
                        .trim_matches(['[', ']'])
                        .parse::<IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            })
}

fn local_only() -> Response {
    render(
        StatusCode::FORBIDDEN,
        None,
        Some("Settings are only available over localhost."),
    )
}

fn provider_controls(config: &Config) -> String {
    let mut html = String::from(
        r#"<section id="providers" class="settings-section"><h2>Search providers</h2><p>Provider order breaks ties between equally ranked results.</p><p>Wikipedia provides reference results.</p><fieldset class="settings-group"><legend>Provider priority</legend><div>"#,
    );
    for index in 0..ALL.len() {
        let slot = index + 1;
        let _ = write!(
            html,
            r#"<label>Priority {slot}<select name="source_{slot}"><option value="">Off</option>"#
        );
        for provider in ALL {
            let selected = if config.sources.get(index) == Some(&provider) {
                " selected"
            } else {
                ""
            };
            let _ = write!(
                html,
                r#"<option value="{}"{selected}>{}</option>"#,
                provider.id(),
                provider.label()
            );
        }
        html.push_str("</select></label>");
    }
    html.push_str("</div></fieldset>");
    key_controls(
        &mut html,
        "Brave Search",
        "brave_search_api_key",
        "brave_key_action",
        config.brave_search_api_key.is_some(),
        "No key is saved here. Brave can also use a key from the service environment.",
    );
    key_controls(
        &mut html,
        "Marginalia Search",
        "marginalia_api_key",
        "marginalia_key_action",
        config.marginalia_api_key.is_some(),
        "Without a private key, Marginalia uses its rate-limited public test key.",
    );
    let _ = write!(
        html,
        r#"<fieldset class="settings-group"><legend>YaCy</legend><div><label>Local port <input type="number" name="yacy_port" min="1" max="65535" value="{}" required></label></div><p>YaCy must be running on 127.0.0.1. PrismSearch queries its local index on the Direct route only.</p></fieldset></section>"#,
        config.yacy_port
    );
    html
}

fn dictionary_controls(config: &Config) -> String {
    let mut html = String::new();
    key_controls(
        &mut html,
        "Merriam-Webster definitions",
        "merriam_webster_api_key",
        "merriam_webster_key_action",
        config.merriam_webster_api_key.is_some(),
        "Adding a Collegiate Dictionary key sends single-word Web searches to Merriam-Webster on the Direct route.",
    );
    html
}

fn key_controls(
    html: &mut String,
    label: &str,
    field: &str,
    action: &str,
    is_saved: bool,
    fallback: &str,
) {
    let _ = write!(
        html,
        r#"<fieldset class="settings-group"><legend>{label}</legend><div><label>API key<input type="password" name="{field}" maxlength="512" autocomplete="new-password" spellcheck="false"></label>"#
    );
    if is_saved {
        let _ = write!(
            html,
            r#"<label><input type="checkbox" name="{action}" value="remove"> Remove saved key</label></div><p>A key is saved. Leave the field blank to keep it.</p>"#
        );
    } else {
        let _ = write!(html, "</div><p>{fallback}</p>");
    }
    html.push_str("</fieldset>");
}

fn overview_controls(config: &Config) -> String {
    let selected = |provider| {
        if config.ai_overview == provider {
            " selected"
        } else {
            ""
        }
    };
    let mut html = format!(
        r#"<fieldset class="settings-group"><legend>AI Overview</legend><div><label>Overview provider <select name="ai_overview"><option value="off"{}>Off</option><option value="groq"{}>Groq (use a free-plan key)</option><option value="local"{}>Local (OpenAI-compatible)</option></select></label></div><p>Groq receives the query and selected public excerpts. Local sends them to your model server on this machine. Neither mode runs on I2P searches.</p></fieldset>"#,
        selected(AiOverview::Off),
        selected(AiOverview::Groq),
        selected(AiOverview::Local)
    );
    key_controls(
        &mut html,
        "Groq",
        "groq_api_key",
        "groq_key_action",
        config.groq_api_key.is_some(),
        "Requires a Groq API key. You can also set GROQ_API_KEY in the service environment.",
    );
    let _ = write!(
        html,
        r#"<fieldset class="settings-group"><legend>Local model server</legend><div><label>Local API port<input type="number" name="local_ai_port" min="1" max="65535" value="{}" required></label><label>Model name<input name="local_ai_model" maxlength="128" spellcheck="false" value="{}"></label></div><p>The server must accept OpenAI-compatible chat requests at <code>127.0.0.1:{}/v1/chat/completions</code>.</p></fieldset>"#,
        config.local_ai_port,
        escape(config.local_ai_model.as_deref().unwrap_or_default()),
        config.local_ai_port
    );
    key_controls(
        &mut html,
        "Local model authentication",
        "local_ai_api_key",
        "local_ai_key_action",
        config.local_ai_api_key.is_some(),
        "Optional. Leave blank if your local server does not require a bearer key.",
    );
    html
}

fn render(status: StatusCode, config: Option<&Config>, notice: Option<&str>) -> Response {
    let mut html = String::from(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Settings · PrismSearch</title><link rel="icon" href="/prism.svg"><link rel="stylesheet" href="/style.css"></head><body><header class="site-header"><a class="wordmark" href="/"><img src="/prism.svg" width="24" height="24" alt=""><span>PrismSearch</span></a></header><main class="container settings-page"><h1>Settings</h1>"#,
    );
    if let Some(notice) = notice {
        let _ = write!(
            html,
            r#"<p class="notice" role="status">{}</p>"#,
            escape(notice)
        );
    }
    if let Some(config) = config {
        let selected = |theme| {
            if config.theme == theme {
                " selected"
            } else {
                ""
            }
        };
        let selected_icon = |mode| {
            if config.favicon_mode == mode {
                " selected"
            } else {
                ""
            }
        };
        let url_search = config.browser_search == BrowserSearch::Url;
        let dictionary = dictionary_controls(config);
        let checked = |enabled| if enabled { " checked" } else { "" };
        let _ = write!(
            html,
            r##"<form class="settings-form" action="/settings" method="post"><nav class="settings-nav" aria-label="Settings sections"><a href="#providers">Search providers</a><a href="#appearance">Appearance</a><a href="#behavior">Search behavior</a><a href="#network">Network / advanced</a></nav>{}
<section id="appearance" class="settings-section"><h2>Appearance</h2><p>Choose the look of your search experience.</p><fieldset class="settings-group"><legend>Display</legend><div>
<label>Theme <select name="theme"><option value="default"{}>System</option><option value="mango"{}>Mango</option></select></label>
<label>Site icons <select name="favicon_mode"><option value="local"{}>Private initials</option><option value="duckduckgo"{}>DuckDuckGo favicons (shares site domains)</option></select></label>
<label>Custom CSS file <input name="theme_css" value="{}" spellcheck="false"></label></div></fieldset></section>
<section id="behavior" class="settings-section"><h2>Search behavior</h2><p>Control results and optional features.</p><fieldset class="settings-group"><legend>Results</legend><div>
<label>URL search <select name="browser_search" aria-describedby="browser-search-note"><option value="post_only"{}>Off</option><option value="url"{}>On</option></select></label>
<label>Result limit <input type="number" name="result_limit" min="1" max="40" required value="{}"></label>
<label><input type="checkbox" name="weather" value="true"{}> Weather Rich Results (sends named places to Open-Meteo)</label>
<label><input type="checkbox" name="map_previews" value="true"{}> Interactive map previews (Open-Meteo and OpenStreetMap, Direct only)</label></div><p id="browser-search-note">Uses <code>/search?q=%s</code> for Web searches here and in your browser address bar. URL searches may appear in browser history and proxy logs.</p></fieldset>{dictionary}{}</section>
<section id="network" class="settings-section"><h2>Network / advanced</h2><p>Configure connectivity and provider limits.</p><fieldset class="settings-group"><legend>Network</legend><div>
<label>Listen address <input name="bind" required value="{}" spellcheck="false"></label>
<label>I2P HTTP proxy <input type="url" name="i2p_proxy" value="{}" spellcheck="false"></label>
<label><input type="checkbox" name="require_i2p" value="true"{}> Require I2P for all searches</label>
<label>Provider timeout (seconds) <input type="number" name="timeout_seconds" min="1" max="60" required value="{}"></label>
<label>Concurrent searches <input type="number" name="concurrent_searches" min="1" max="16" required value="{}"></label></div></fieldset></section>
<div class="settings-actions"><button type="submit">Save settings</button><a href="/">Back to search</a></div></form>"##,
            provider_controls(config),
            selected(Theme::Default),
            selected(Theme::Mango),
            selected_icon(FaviconMode::Local),
            selected_icon(FaviconMode::DuckDuckGo),
            escape(config.theme_css.as_deref().unwrap_or_default()),
            if url_search { "" } else { " selected" },
            if url_search { " selected" } else { "" },
            config.result_limit,
            checked(config.weather),
            checked(config.map_previews),
            overview_controls(config),
            config.bind,
            escape(config.i2p_proxy.as_deref().unwrap_or_default()),
            checked(config.require_i2p),
            config.timeout_seconds,
            config.concurrent_searches
        );
    }
    html.push_str("</main></body></html>");
    (status, Html(html)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_slots_preserve_order_and_allow_gaps() -> Result<(), &'static str> {
        let form = SettingsForm {
            bind: SocketAddr::from(([127, 0, 0, 1], 8080)),
            source_1: ALL[0].id().to_owned(),
            source_2: String::new(),
            source_3: ALL[1].id().to_owned(),
            source_4: String::new(),
            source_5: ALL[2].id().to_owned(),
            source_6: ALL[3].id().to_owned(),
            source_7: ALL[6].id().to_owned(),
            source_8: ALL[7].id().to_owned(),
            brave_search_api_key: String::new(),
            brave_key_action: KeyAction::Keep,
            marginalia_api_key: String::new(),
            marginalia_key_action: KeyAction::Keep,
            merriam_webster_api_key: String::new(),
            merriam_webster_key_action: KeyAction::Keep,
            groq_api_key: String::new(),
            groq_key_action: KeyAction::Keep,
            ai_overview: None,
            local_ai_port: None,
            local_ai_model: None,
            local_ai_api_key: String::new(),
            local_ai_key_action: KeyAction::Keep,
            yacy_port: None,
            theme: Theme::Default,
            theme_css: String::new(),
            i2p_proxy: String::new(),
            require_i2p: false,
            browser_search: Some(BrowserSearch::Url),
            result_limit: 24,
            timeout_seconds: 7,
            concurrent_searches: 2,
            weather: false,
            map_previews: false,
            favicon_mode: FaviconMode::Local,
        };
        let config = form.into_config(&Config::default())?;
        assert_eq!(
            config.sources,
            [ALL[0], ALL[1], ALL[2], ALL[3], ALL[6], ALL[7]]
        );
        Ok(())
    }

    #[test]
    fn requires_loopback_peer_and_host() -> Result<(), std::net::AddrParseError> {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::HOST,
            axum::http::HeaderValue::from_static("[::1]:8080"),
        );
        assert!(local_request("[::1]:1234".parse()?, &headers));
        assert!(!local_request("192.0.2.4:1234".parse()?, &headers));
        headers.insert(
            header::HOST,
            axum::http::HeaderValue::from_static("localhost.example"),
        );
        assert!(!local_request("127.0.0.1:1234".parse()?, &headers));
        Ok(())
    }
}
