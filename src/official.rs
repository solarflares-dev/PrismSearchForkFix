use reqwest::{Client, StatusCode, Url, header::HeaderValue};
use scraper::Html;
use serde_json::Value;

use crate::providers::{Hit, Provider};

fn endpoint(
    provider: Provider,
    query: &str,
    page: usize,
    limit: usize,
) -> Result<Url, &'static str> {
    if page == 0 || limit == 0 {
        return Err("Invalid page or result limit");
    }
    let (base, count) = match provider {
        Provider::Wikipedia => ("https://en.wikipedia.org/w/api.php", limit.min(50)),
        Provider::Brave => {
            if page > 10 {
                return Err("Brave supports only 10 pages");
            }
            (
                "https://api.search.brave.com/res/v1/web/search",
                limit.min(20),
            )
        }
        _ => return Err("Unsupported search provider"),
    };
    let mut url = Url::parse(base).map_err(|_| "Invalid provider endpoint")?;
    let mut pairs = url.query_pairs_mut();
    match provider {
        Provider::Wikipedia => {
            let offset = (page - 1).checked_mul(count).ok_or("Invalid page")?;
            pairs
                .append_pair("action", "query")
                .append_pair("list", "search")
                .append_pair("srsearch", query)
                .append_pair("sroffset", &offset.to_string())
                .append_pair("srlimit", &count.to_string())
                .append_pair("format", "json");
        }
        Provider::Brave => {
            pairs
                .append_pair("q", query)
                .append_pair("count", &count.to_string())
                .append_pair("offset", &(page - 1).to_string());
        }
        _ => return Err("Unsupported search provider"),
    }
    drop(pairs);
    Ok(url)
}

fn plain_text(html: &str) -> String {
    Html::parse_fragment(html)
        .root_element()
        .text()
        .collect::<Vec<_>>()
        .join("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn result_url(raw: &str) -> Option<Url> {
    if raw.chars().any(char::is_control) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url)
}

fn parse(provider: Provider, body: &[u8], limit: usize) -> Result<Vec<Hit>, &'static str> {
    let json: Value = serde_json::from_slice(body).map_err(|_| "Invalid provider response")?;
    if json.get("error").is_some() {
        return Err("Provider rejected the request");
    }
    let results = match provider {
        Provider::Wikipedia => json.pointer("/query/search"),
        Provider::Brave => json.pointer("/web/results"),
        _ => return Err("Unsupported search provider"),
    };
    let Some(results) = results else {
        return if provider == Provider::Brave && json.get("web").is_none() && json.is_object() {
            Ok(Vec::new())
        } else {
            Err("Invalid provider response")
        };
    };
    let results = results.as_array().ok_or("Invalid provider response")?;
    Ok(results
        .iter()
        .filter_map(|item| {
            let raw_title = item.get("title")?.as_str()?;
            let (title, url) = match provider {
                Provider::Wikipedia => {
                    if raw_title.trim().is_empty() {
                        return None;
                    }
                    let mut url = Url::parse("https://en.wikipedia.org/wiki/").ok()?;
                    url.path_segments_mut()
                        .ok()?
                        .pop_if_empty()
                        .push(&raw_title.replace(' ', "_"));
                    (raw_title.to_owned(), url)
                }
                Provider::Brave => (
                    plain_text(raw_title),
                    result_url(item.get("url")?.as_str()?)?,
                ),
                _ => return None,
            };
            if title.trim().is_empty() {
                return None;
            }
            let snippet = plain_text(
                item.get(if provider == Provider::Wikipedia {
                    "snippet"
                } else {
                    "description"
                })
                .and_then(Value::as_str)
                .unwrap_or(""),
            );
            Some(Hit {
                title,
                url,
                snippet,
                preview: None,
            })
        })
        .take(limit)
        .collect())
}

pub async fn fetch(
    client: &Client,
    provider: Provider,
    search: crate::search::Query<'_>,
    key: Option<&HeaderValue>,
) -> Result<Vec<Hit>, &'static str> {
    let url = endpoint(provider, search.text, search.page, search.limit)?;
    let mut request = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json");
    if provider == Provider::Brave {
        let key = key
            .filter(|key| !key.is_empty())
            .ok_or("Brave API key is not configured")?;
        request = request.header("X-Subscription-Token", key);
    } else {
        request = request.header(reqwest::header::USER_AGENT, "SearchClient/1.0");
    }
    let response = request.send().await.map_err(|error| {
        if error.is_timeout() {
            "Timed out"
        } else {
            "Connection failed"
        }
    })?;
    match response.status() {
        StatusCode::UNAUTHORIZED => return Err("Authentication failed"),
        StatusCode::FORBIDDEN => return Err("Access denied"),
        StatusCode::TOO_MANY_REQUESTS => return Err("Rate limited"),
        _ => {}
    }
    let body = crate::search::read_response(response).await?;
    parse(provider, &body, search.limit)
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/official.rs");
}
