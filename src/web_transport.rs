use reqwest::{Client, Url, header};
use scraper::{Html, Selector};

use crate::{providers::Provider, search::read_response};

fn request_error(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "Timed out"
    } else {
        "Connection failed"
    }
}

fn startpage_sc(body: &[u8]) -> Result<String, &'static str> {
    let html = String::from_utf8_lossy(body);
    let lower = html.to_ascii_lowercase();
    if lower.contains("anubis_challenge")
        || lower.contains("/sp/captcha")
        || lower.contains("challenge-form")
        || lower.contains("verify you are human")
        || lower.contains("unusual traffic")
    {
        return Err("Search provider challenge");
    }
    let document = Html::parse_document(&html);
    let forms = Selector::parse("form").expect("valid form selector");
    let inputs = Selector::parse("input[name=sc]").expect("valid input selector");
    for form in document.select(&forms) {
        let action = form.value().attr("action").unwrap_or("");
        let base = Url::parse("https://www.startpage.com/").expect("valid endpoint");
        let valid_action = base.join(action).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("www.startpage.com")
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path() == "/sp/search"
                && url.query().is_none()
                && url.fragment().is_none()
        });
        if valid_action
            && let Some(sc) = form
                .select(&inputs)
                .filter_map(|input| input.value().attr("value"))
                .find(|value| !value.is_empty())
        {
            return Ok(sc.to_owned());
        }
    }
    Err("Unrecognized Startpage homepage")
}

fn yahoo_redirect(base: &Url, location: &str) -> Option<Url> {
    let url = base.join(location).ok()?;
    if url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some("search.yahoo.com" | "us.search.yahoo.com" | "uk.search.yahoo.com")
        )
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/search"
        && url.fragment().is_none()
    {
        Some(url)
    } else {
        None
    }
}

fn paging_url(provider: Provider, query: &str, page: usize) -> Url {
    let mut url = provider.search_url(query);
    match provider {
        Provider::Yahoo if page == 1 => {
            url.query_pairs_mut().append_pair("iscqry", "");
        }
        Provider::Yahoo => {
            url.query_pairs_mut()
                .append_pair("b", &(page * 7 + 1).to_string())
                .append_pair("pz", "7")
                .append_pair("bct", "0")
                .append_pair("xargs", "0");
        }
        _ => {}
    }
    url
}

fn bing_next_page(body: &[u8], query: &str, page: usize) -> Option<Url> {
    let document = Html::parse_document(&String::from_utf8_lossy(body));
    let links = Selector::parse("a.sb_pagN[href]").ok()?;
    let base = Provider::Bing.search_url("");
    for anchor in document.select(&links) {
        let Some(url) = anchor
            .value()
            .attr("href")
            .and_then(|href| base.join(href).ok())
        else {
            continue;
        };
        if url.scheme() != "https"
            || url.host_str() != Some("www.bing.com")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/search"
            || !url
                .query_pairs()
                .any(|(key, value)| key == "q" && value == query)
            || !url
                .query_pairs()
                .any(|(key, value)| key == "first" && value == "11")
        {
            continue;
        }
        if url.fragment().is_some()
            || url
                .query_pairs()
                .any(|(key, _)| !matches!(key.as_ref(), "q" | "first" | "FPIG" | "FORM"))
            || !url.query_pairs().any(|(key, value)| {
                key == "FPIG"
                    && (16..=64).contains(&value.len())
                    && value.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            continue;
        }
        if page == 2 {
            return Some(url);
        }
        let offset = url
            .query_pairs()
            .into_owned()
            .map(|(key, value)| {
                let value = if key == "first" {
                    (1 + (page - 1) * 10).to_string()
                } else {
                    value
                };
                (key, value)
            })
            .collect::<Vec<_>>();
        let mut next = url;
        next.set_query(None);
        next.query_pairs_mut().extend_pairs(offset);
        return Some(next);
    }
    None
}

fn duck_continuation(
    body: &[u8],
    query: &str,
    page: usize,
) -> Result<Option<String>, &'static str> {
    let html = String::from_utf8_lossy(body);
    let hits = Provider::DuckDuckGo.parse(&html, 1)?;
    let document = Html::parse_document(&html);
    let forms = Selector::parse("form").expect("valid selector");
    let inputs = Selector::parse("input").expect("valid selector");
    let base = Url::parse("https://html.duckduckgo.com/html/").expect("valid endpoint");
    for form in document.select(&forms) {
        let action = form.value().attr("action").unwrap_or("");
        if !form
            .value()
            .attr("method")
            .is_some_and(|method| method.eq_ignore_ascii_case("post"))
            || !base.join(action).is_ok_and(|url| url == base)
        {
            continue;
        }
        let mut fields = Vec::new();
        let mut duplicate = false;
        for input in form.select(&inputs) {
            let Some(name) = input.value().attr("name") else {
                continue;
            };
            if !matches!(
                name,
                "q" | "nextParams" | "api" | "o" | "v" | "dc" | "s" | "vqd"
            ) {
                continue;
            }
            if fields.iter().any(|(key, _)| *key == name) {
                duplicate = true;
                break;
            }
            fields.push((name, input.value().attr("value").unwrap_or("")));
        }
        let value = |name| {
            fields
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        };
        if duplicate
            || value("q") != Some(query)
            || value("vqd").is_none_or(str::is_empty)
            || value("nextParams").is_none()
            || value("s").and_then(|v| v.parse::<usize>().ok()) != Some(10)
        {
            continue;
        }
        let offset = 10 + (page - 2) * 15;
        let mut encoded = base;
        {
            let mut pairs = encoded.query_pairs_mut();
            for (name, value) in fields {
                if !matches!(name, "s" | "dc") {
                    pairs.append_pair(name, value);
                }
            }
            pairs
                .append_pair("s", &offset.to_string())
                .append_pair("dc", &(offset + 1).to_string());
        }
        return Ok(Some(encoded.query().unwrap_or_default().to_owned()));
    }
    let lower = html.to_ascii_lowercase();
    if hits.is_empty()
        && (lower.contains("no results found")
            || lower.contains("no results.")
            || lower.contains("did not match any documents"))
    {
        Ok(None)
    } else {
        Err("DuckDuckGo continuation unavailable")
    }
}

pub async fn fetch(
    client: &Client,
    provider: Provider,
    query: &str,
    page: usize,
) -> Result<Vec<u8>, &'static str> {
    if !(1..=20).contains(&page) {
        return Err("Invalid search page");
    }
    let request = match provider {
        Provider::Startpage => {
            let response = client
                .get("https://www.startpage.com/")
                .header(header::ACCEPT, "text/html")
                .send()
                .await
                .map_err(|error| request_error(&error))?;
            let sc = startpage_sc(&read_response(response).await?)?;
            let mut form = Url::parse("https://www.startpage.com/").expect("valid endpoint");
            form.query_pairs_mut()
                .append_pair("query", query)
                .append_pair("cat", "web")
                .append_pair("t", "device")
                .append_pair("sc", &sc);
            if page > 1 {
                form.query_pairs_mut()
                    .append_pair("page", &page.to_string())
                    .append_pair("segment", "startpage.udog");
            }
            client
                .post("https://www.startpage.com/sp/search")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::ORIGIN, "https://www.startpage.com")
                .header(header::REFERER, "https://www.startpage.com/")
                .body(form.query().unwrap_or_default().to_owned())
        }
        Provider::DuckDuckGo => {
            let mut form = provider.search_url(query);
            form.query_pairs_mut().append_pair("b", "");
            let body = form.query().unwrap_or_default().to_owned();
            let body = if page > 1 {
                let response = client
                    .post("https://html.duckduckgo.com/html/")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .header(header::REFERER, "https://html.duckduckgo.com/")
                    .header(header::ACCEPT, "text/html")
                    .body(body)
                    .send()
                    .await
                    .map_err(|error| request_error(&error))?;
                let first = read_response(response).await?;
                match duck_continuation(&first, query, page)? {
                    Some(body) => body,
                    None => return Ok(first),
                }
            } else {
                body
            };
            client
                .post("https://html.duckduckgo.com/html/")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::REFERER, "https://html.duckduckgo.com/")
                .body(body)
        }
        Provider::Bing if page > 1 => return bing_paged(client, query, page).await,
        _ => client.get(paging_url(provider, query, page)),
    };
    let response = request
        .header(header::ACCEPT, "text/html")
        .send()
        .await
        .map_err(|error| request_error(&error))?;
    let response = if provider == Provider::Yahoo {
        yahoo_canonical_response(client, response).await?
    } else {
        response
    };

    read_response(response).await
}

async fn bing_paged(client: &Client, query: &str, page: usize) -> Result<Vec<u8>, &'static str> {
    let get = |url| client.get(url).header(header::ACCEPT, "text/html");
    let first = get(Provider::Bing.search_url(query))
        .send()
        .await
        .map_err(|error| request_error(&error))?;
    let first = read_response(first).await?;
    let url = bing_next_page(&first, query, page).ok_or("Bing continuation unavailable")?;
    let response = get(url)
        .send()
        .await
        .map_err(|error| request_error(&error))?;
    let body = read_response(response).await?;
    let first_hits = Provider::Bing.parse(&String::from_utf8_lossy(&first), 10)?;
    let next_hits = Provider::Bing.parse(&String::from_utf8_lossy(&body), 10)?;
    if !next_hits.is_empty()
        && next_hits
            .iter()
            .all(|next| first_hits.iter().any(|previous| previous.url == next.url))
    {
        return Err("Bing did not advance to a new page");
    }
    Ok(body)
}

async fn yahoo_canonical_response(
    client: &Client,
    mut response: reqwest::Response,
) -> Result<reqwest::Response, &'static str> {
    for _ in 0..3 {
        if !response.status().is_redirection() {
            break;
        }
        let Some(location) = response
            .headers()
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
        else {
            break;
        };
        if let Ok(target) = response.url().join(location) {
            if target.path().starts_with("/_bv/") {
                return Err("Yahoo requires browser verification");
            }
            if matches!(
                target.host_str(),
                Some("consent.yahoo.com" | "guce.yahoo.com")
            ) {
                return Err("Yahoo requires browser consent");
            }
        }
        let Some(url) = yahoo_redirect(response.url(), location) else {
            break;
        };
        response = client
            .get(url)
            .header(header::ACCEPT, "text/html")
            .send()
            .await
            .map_err(|error| request_error(&error))?;
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bing_continuation_uses_only_the_same_query_and_public_search_path() {
        let body = br#"<a class="sb_pagN" href="https://example.test/search?q=red+roses&amp;first=11&amp;FPIG=BADBADBADBADBADBAD">Invalid</a><a class="sb_pagN" href="/search?q=red+roses&amp;first=11&amp;FPIG=abcdef0123456789">Next</a>"#;
        let next = bing_next_page(body, "red roses", 3).expect("valid next page");
        assert!(
            next.query_pairs()
                .any(|(key, value)| key == "FPIG" && value == "abcdef0123456789")
        );
        assert!(
            next.query_pairs()
                .any(|(key, value)| key == "first" && value == "21")
        );
        assert!(bing_next_page(body, "blue roses", 2).is_none());
    }

    #[test]
    fn paging_parameters_match_engine_contracts() {
        assert_eq!(
            paging_url(Provider::Yahoo, "x", 1).query(),
            Some("p=x&iscqry=")
        );
        assert_eq!(
            paging_url(Provider::Yahoo, "x", 2).query(),
            Some("p=x&b=15&pz=7&bct=0&xargs=0")
        );
    }

    #[test]
    fn validates_duck_continuation() {
        let html = r#"<div class="result"><a class="result__a" href="https://example.com">Result</a></div><form method="post" action="/html/"><input name="q" value="test"><input name="nextParams" value=""><input name="vqd" value="token"><input name="s" value="10"><input name="dc" value="11"></form>"#;
        let body = duck_continuation(html.as_bytes(), "test", 3)
            .unwrap()
            .unwrap();
        assert!(body.contains("vqd=token") && body.contains("s=25") && body.contains("dc=26"));
        assert_eq!(
            duck_continuation(
                html.replace("/html/", "https://evil.example/html/")
                    .as_bytes(),
                "test",
                2
            ),
            Err("DuckDuckGo continuation unavailable")
        );
        assert_eq!(duck_continuation(b"No results found", "test", 2), Ok(None));
        assert_eq!(
            duck_continuation(b"verify you are human", "test", 2),
            Err("Search provider challenge")
        );
        assert_eq!(
            duck_continuation(b"unknown", "test", 2),
            Err("Unrecognized search response")
        );
    }

    #[test]
    fn extracts_startpage_search_form() {
        assert_eq!(startpage_sc(br"<form action='/sp/search' method='post'><input value='abc&amp;123' name='sc'></form>"), Ok("abc&123".into()));
        assert_eq!(startpage_sc(br"<form id='search' action='https://evil.example/sp/search'><input name='sc' value='bad'></form>"), Err("Unrecognized Startpage homepage"));
        assert_eq!(
            startpage_sc(b"<html>verify you are human</html>"),
            Err("Search provider challenge")
        );
        assert_eq!(
            startpage_sc(br#"<script id="anubis_challenge" type="application/json">{}</script>"#),
            Err("Search provider challenge")
        );
        assert_eq!(
            startpage_sc(b"<html>home</html>"),
            Err("Unrecognized Startpage homepage")
        );
    }

    #[test]
    fn restricts_yahoo_redirects() {
        let base = Url::parse("https://search.yahoo.com/search?p=test").unwrap();
        for location in [
            "/search?p=test",
            "https://uk.search.yahoo.com/search?p=test",
        ] {
            assert!(yahoo_redirect(&base, location).is_some());
        }
        for location in [
            "http://search.yahoo.com/search?p=test",
            "https://consent.yahoo.com/search?p=test",
            "https://search.yahoo.com/consent?p=test",
            "https://search.yahoo.com/captcha?p=test",
            "https://search.yahoo.com.evil.example/search?p=test",
            "https://user@search.yahoo.com/search?p=test",
            "https://search.yahoo.com:444/search?p=test",
        ] {
            assert!(yahoo_redirect(&base, location).is_none(), "{location}");
        }
    }
}
