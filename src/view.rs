use std::fmt::Write as _;

use axum::{
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};

use crate::{
    config::{AiOverview, BrowserSearch, Config},
    providers::Category,
    search::{self, ResultItem, Results},
};

pub struct Page<'a> {
    config: &'a Config,
    pub query: &'a str,
    pub i2p: bool,
    pub category: Category,
    pub number: usize,
    pub widget: Option<&'a str>,
    pub results: Option<&'a Results>,
    pub notice: Option<&'static str>,
}

impl<'a> Page<'a> {
    pub const fn new(config: &'a Config) -> Self {
        Self {
            config,
            query: "",
            i2p: config.require_i2p,
            category: Category::Web,
            number: 1,
            widget: None,
            results: None,
            notice: None,
        }
    }

    pub fn render(&self, status: StatusCode) -> Response {
        (status, Html(self.html())).into_response()
    }

    fn html(&self) -> String {
        let route = if self.i2p { "I2P" } else { "Direct" };
        let is_home = self.results.is_none();
        let mut html = String::from(
            r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>PrismSearch</title><link rel="icon" href="/prism.svg" type="image/svg+xml"><link rel="stylesheet" href="/style.css"><script src="/rich.js" defer></script><script src="/scroll.js" defer></script></head>
<body><header class="site-header"><a class="wordmark" href="/"><img src="/prism.svg" width="24" height="24" alt=""><span>PrismSearch</span></a>"#,
        );
        let layout = if is_home { "home" } else { "results-page" };
        let _ = write!(
            html,
            r#"<div class="header-actions"><a class="settings-link" href="/settings">Settings</a><span class="route-label" aria-label="Search route: {route}">{route}</span></div></header><main class="container {layout}">"#
        );
        if is_home {
            html.push_str(r#"<div class="hero"><img class="hero-mark" src="/prism.svg" width="52" height="52" alt=""><h1>PrismSearch</h1><p class="lede">Multiple sources, one search.</p></div>"#);
        }
        self.form(&mut html);
        if let Some(notice) = self.notice {
            let _ = write!(
                html,
                r#"<p class="notice" role="alert">{}</p>"#,
                escape(notice)
            );
        }
        if let Some(widget) = self.widget {
            html.push_str(widget);
        } else if self.category == Category::Maps && self.results.is_some() {
            let notice = if self.i2p {
                "Interactive map previews are available on the Direct route only."
            } else if self.config.map_previews {
                "No place matched for an interactive preview."
            } else {
                "Interactive map previews are off in Settings."
            };
            let _ = write!(html, r#"<p class="notice">{notice}</p>"#);
        }
        if let Some(results) = self.results {
            self.show_results(&mut html, results);
        }
        html.push_str(r#"</main><footer class="site-footer">No cookies or server-side search history. Selected sources receive your query.</footer></body></html>"#);
        html
    }

    fn form(&self, html: &mut String) {
        let method =
            if self.config.browser_search == BrowserSearch::Url && self.category == Category::Web {
                "get"
            } else {
                "post"
            };
        let _ = write!(
            html,
            r#"<form class="search-form" role="search" action="/search" method="{method}" autocomplete="off">
<div class="search-bar"><label class="sr-only" for="query">Search the web</label><input type="search" id="query" name="q" maxlength="300" required placeholder="Search the web" value="{}"><button type="submit">Search</button></div>"#,
            escape(self.query)
        );
        if self.config.i2p_proxy.is_some() && !self.config.require_i2p {
            let direct = if self.i2p { "" } else { " selected" };
            let i2p = if self.i2p { " selected" } else { "" };
            let _ = write!(
                html,
                r#"<div class="search-options"><label class="route-option">Route <select name="i2p"><option value="false"{direct}>Direct</option><option value="true"{i2p}>I2P</option></select></label></div>"#
            );
        }
        if self.config.ai_overview == AiOverview::Groq && !self.config.require_i2p {
            html.push_str(r#"<p class="search-options">AI Overview can send Direct Web queries and result excerpts to Groq.</p>"#);
        }
        if self.results.is_some() {
            if method == "post" {
                let _ = write!(
                    html,
                    r#"<input type="hidden" name="current_category" value="{}">"#,
                    self.category.id()
                );
            }
            html.push_str(
                r#"<div class="category-tabs" role="group" aria-label="Search category">"#,
            );
            for category in Category::ALL {
                let current = if self.category == category {
                    " aria-current=\"page\""
                } else {
                    ""
                };
                let _ = write!(
                    html,
                    r#"<button type="submit" formmethod="post" name="category" value="{}"{current}>{}</button>"#,
                    category.id(),
                    category.label()
                );
            }
            html.push_str("</div>");
        }
        html.push_str("</form>");
    }

    fn show_results(&self, html: &mut String, results: &Results) {
        let source_count = self
            .config
            .sources
            .iter()
            .filter(|source| source.supports(self.category))
            .count();
        if source_count == 0 {
            let _ = write!(
                html,
                r#"<section data-search-results aria-labelledby="results-title"><div class="result-summary"><h1 id="results-title">{} for “{}”</h1></div><p class="empty-state">No selected source returns this category inside PrismSearch. The links below use your browser’s connection.</p>"#,
                self.category.label(),
                escape(self.query)
            );
            self.vertical_links(html);
            html.push_str("</section>");
            return;
        }
        let vertical = self.category != Category::Web;
        let section_class = if vertical {
            "result-section--vertical"
        } else {
            "result-section"
        };
        let count = results.items.len();
        let label = if count == 1 { "result" } else { "results" };
        let _ = write!(
            html,
            r#"<section class="{section_class}" data-search-results aria-labelledby="results-title"><div class="result-summary"><h1 id="results-title">Results for “{}”</h1><p data-result-count>{count} {label}</p></div>"#,
            escape(self.query)
        );
        if !results.failed.is_empty() {
            let count = results.failed.len();
            let label = if count == 1 { "source" } else { "sources" };
            let open = if results.items.is_empty() {
                " open"
            } else {
                ""
            };
            let _ = write!(
                html,
                r#"<details class="provider-notes"{open}><summary>{count} {label} unavailable</summary><ul>"#
            );
            for (provider, error) in &results.failed {
                let _ = write!(html, "<li>{}: {}</li>", provider.label(), escape(error));
            }
            html.push_str("</ul></details>");
        }
        if results.items.is_empty() {
            let message = if results.failed.len() == source_count {
                if self.i2p {
                    "No source responded through I2P. No direct search was sent."
                } else {
                    "No selected source returned a usable response."
                }
            } else {
                "No matching results from the sources that responded."
            };
            let _ = write!(html, r#"<p class="empty-state">{message}</p>"#);
        } else {
            let layout = match self.category {
                Category::Web => "result-list",
                Category::Images => "result-list result-grid result-grid--images",
                Category::Videos => "result-list result-grid result-grid--videos",
                Category::Shopping => "result-list result-grid result-grid--shopping",
                Category::News | Category::Maps => "result-list result-cards",
            };
            let _ = write!(
                html,
                r#"<ol class="{layout}" role="list" data-result-list>"#
            );
            for result in &results.items {
                Self::result(html, result, vertical);
            }
            html.push_str("</ol>");
        }
        if results.items.is_empty() && self.category != Category::Web {
            html.push_str("<p>These links use your browser’s connection.</p>");
            self.vertical_links(html);
        }
        self.pagination(html, results.has_more);
        html.push_str("</section>");
    }

    fn result(html: &mut String, result: &ResultItem, vertical: bool) {
        let hit = &result.hit;
        let raw_host = hit.url.host_str().unwrap_or_default();
        let host = escape(raw_host);
        let icon_label = raw_host.trim_start_matches("www.");
        let href = escape(hit.url.as_str());
        let _ = write!(
            html,
            r#"<li class="result" data-result-key="{}">"#,
            escape(result.key.as_str())
        );
        if !vertical {
            html.push_str(r#"<p class="result-source">"#);
            Self::icon(html, result.favicon.as_deref(), icon_label);
            let _ = write!(html, r#"<span class="result-host">{host}</span></p>"#);
        }
        if let Some(thumbnail) = &result.thumbnail {
            let _ = write!(
                html,
                r#"<a class="result-media" rel="noreferrer" href="{href}" tabindex="-1" aria-hidden="true"><img class="result-preview" src="{}" alt="" loading="lazy" decoding="async"></a>"#,
                escape(thumbnail)
            );
        }
        let _ = write!(html, r#"<h2><a rel="noreferrer" href="{href}">"#);
        if vertical {
            Self::icon(html, result.favicon.as_deref(), icon_label);
        }
        let _ = write!(
            html,
            r#"<span class="result-title-text">{}</span></a></h2>"#,
            escape(&hit.title)
        );
        if vertical {
            let _ = write!(html, r#"<p class="result-host">{host}</p>"#);
        }
        if !hit.snippet.is_empty() {
            let _ = write!(html, r#"<p class="snippet">{}</p>"#, escape(&hit.snippet));
        }
        html.push_str(r#"<ul class="attribution" aria-label="Sources" role="list">"#);
        for provider in &result.sources {
            let _ = write!(html, "<li>{}</li>", provider.label());
        }
        html.push_str("</ul></li>");
    }

    fn icon(html: &mut String, favicon: Option<&str>, label: &str) {
        if let Some(favicon) = favicon {
            let _ = write!(
                html,
                r#"<img class="site-icon" src="{}" alt="" width="18" height="18" loading="lazy" decoding="async">"#,
                escape(favicon)
            );
        } else {
            let initial = label
                .chars()
                .find(char::is_ascii_alphanumeric)
                .unwrap_or('?')
                .to_ascii_uppercase();
            let _ = write!(
                html,
                r#"<span class="site-icon" aria-hidden="true">{initial}</span>"#
            );
        }
    }

    fn pagination(&self, html: &mut String, has_more: bool) {
        let previous = self.number > 1;
        let next = has_more && self.number < search::MAX_PAGE;
        if !search::pageable(self.category) || (!previous && !next) {
            return;
        }
        let i2p = self.i2p;
        let _ = write!(
            html,
            r#"<nav class="pagination" aria-label="Search pages"><form action="/search" method="post" autocomplete="off" data-more-form><input type="hidden" name="q" value="{}"><input type="hidden" name="current_category" value="{}"><input type="hidden" name="i2p" value="{i2p}">"#,
            escape(self.query),
            self.category.id()
        );
        if previous {
            let _ = write!(
                html,
                r#"<button type="submit" name="page" value="{}">Previous</button>"#,
                self.number - 1
            );
        }
        let _ = write!(
            html,
            r#"<span class="page-indicator" aria-current="page">Page {}</span>"#,
            self.number
        );
        if next {
            let _ = write!(
                html,
                r#"<button type="submit" name="page" value="{}" data-next-page>Load more</button>"#,
                self.number + 1
            );
        }
        html.push_str(
            r#"</form><p class="pagination-status" role="status" data-scroll-status></p>"#,
        );
        if next {
            html.push_str(r#"<noscript><p class="pagination-status">Automatic loading requires JavaScript.</p></noscript>"#);
        }
        html.push_str("</nav>");
        if next {
            html.push_str(
                r#"<div class="scroll-sentinel" data-scroll-sentinel aria-hidden="true"></div>"#,
            );
        }
    }

    fn vertical_links(&self, html: &mut String) {
        html.push_str(r#"<ul class="vertical-links" aria-label="Search on provider sites">"#);
        for &provider in &self.config.sources {
            if let Some(url) = provider.category_url(self.category, self.query) {
                let _ = write!(
                    html,
                    r#"<li><a href="{}" rel="noreferrer">"#,
                    escape(url.as_str())
                );
                Self::icon(html, None, provider.label());
                let _ = write!(
                    html,
                    "{} on {} ↗</a></li>",
                    self.category.label(),
                    provider.label()
                );
            }
        }
        html.push_str("</ul>");
    }
}

pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            ch => escaped.push(ch),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagination_preserves_query_category_and_route_in_post_body() {
        let config = Config::default();
        let mut page = Page::new(&config);
        page.query = "research & development";
        page.number = 2;
        page.category = Category::Images;
        page.i2p = true;
        let mut html = String::new();
        page.pagination(&mut html, true);
        assert!(html.contains("method=\"post\"") && html.contains("research &amp; development"));
        assert!(
            html.contains("name=\"current_category\" value=\"images\"")
                && html.contains("name=\"i2p\" value=\"true\"")
        );
        assert!(
            html.contains("name=\"page\" value=\"1\"")
                && html.contains("name=\"page\" value=\"3\"")
        );
        assert!(html.contains("data-scroll-sentinel") && html.contains("<noscript>"));
        html.clear();
        page.number = search::MAX_PAGE;
        page.pagination(&mut html, true);
        assert!(!html.contains("data-scroll-sentinel") && !html.contains("data-next-page"));
    }

    #[test]
    fn site_icons_render_as_local_initials_or_inline_images() {
        let mut html = String::new();
        Page::icon(&mut html, None, "example.test");
        assert!(html.contains("aria-hidden=\"true\">E</span>"));
        Page::icon(
            &mut html,
            Some("data:image/png;base64,abcd"),
            "example.test",
        );
        assert!(html.contains("class=\"site-icon\" src=\"data:image/png;base64,abcd\" alt=\"\""));
    }

    #[test]
    fn form_escapes_input_without_provider_controls() -> std::io::Result<()> {
        let config = Config::parse("sources=['yahoo']")?;
        let mut page = Page::new(&config);
        page.query = r#"\"><svg onload="test">&'"#;
        let html = page.html();
        assert!(html.contains("&quot;&gt;&lt;svg onload=&quot;test&quot;&gt;&amp;&#39;"));
        assert!(!html.contains("<svg"));
        assert!(!html.contains("name=\"yahoo\""));
        assert!(!html.contains("name=\"bing\""));
        assert!(!html.contains("name=\"i2p\""));
        Ok(())
    }
}
