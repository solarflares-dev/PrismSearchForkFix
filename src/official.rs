use std::num::NonZeroU16;

use reqwest::{Client, StatusCode, Url, header::HeaderValue};
use scraper::Html;
use serde_json::Value;

use crate::providers::{Hit, Provider};

fn endpoint(
    provider: Provider,
    query: &str,
    page: usize,
    limit: usize,
    yacy_port: Option<NonZeroU16>,
) -> Result<Url, &'static str> {
    if page == 0 || limit == 0 {
        return Err("Invalid page or result limit");
    }
    let (base, count) = match provider {
        Provider::Wikipedia => (
            "https://en.wikipedia.org/w/api.php".to_owned(),
            limit.min(50),
        ),
        Provider::Marginalia => (
            "https://api2.marginalia-search.com/search".to_owned(),
            limit.min(100),
        ),
        Provider::YaCy => (
            format!(
                "http://127.0.0.1:{}/yacysearch.json",
                yacy_port.ok_or("YaCy port is not configured")?
            ),
            limit.min(10),
        ),
        Provider::Brave => {
            if page > 10 {
                return Err("Brave supports only 10 pages");
            }
            (
                "https://api.search.brave.com/res/v1/web/search".to_owned(),
                limit.min(20),
            )
        }
        _ => return Err("Unsupported search provider"),
    };
    let mut url = Url::parse(&base).map_err(|_| "Invalid provider endpoint")?;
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
        Provider::Marginalia => {
            pairs
                .append_pair("query", query)
                .append_pair("count", &count.to_string())
                .append_pair("page", &page.to_string());
        }
        Provider::YaCy => {
            let offset = (page - 1).checked_mul(count).ok_or("Invalid page")?;
            pairs
                .append_pair("query", query)
                .append_pair("maximumRecords", &count.to_string())
                .append_pair("startRecord", &offset.to_string())
                .append_pair("resource", "local")
                .append_pair("verify", "cacheonly");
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
        Provider::Marginalia => json.get("results"),
        Provider::YaCy => json.pointer("/channels/0/items"),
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
                Provider::Brave | Provider::Marginalia | Provider::YaCy => (
                    plain_text(raw_title),
                    result_url(
                        item.get(if provider == Provider::YaCy {
                            "link"
                        } else {
                            "url"
                        })?
                        .as_str()?,
                    )?,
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
    yacy_port: Option<NonZeroU16>,
) -> Result<Vec<Hit>, &'static str> {
    let url = endpoint(provider, search.text, search.page, search.limit, yacy_port)?;
    let mut request = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json");
    if provider == Provider::Brave {
        let key = key
            .filter(|key| !key.is_empty())
            .ok_or("Brave API key is not configured")?;
        request = request.header("X-Subscription-Token", key);
    } else {
        if provider == Provider::Marginalia {
            request = request.header(
                "API-Key",
                key.cloned()
                    .unwrap_or_else(|| HeaderValue::from_static("public")),
            );
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn query(page: usize) -> crate::search::Query<'static> {
        crate::search::Query {
            text: "x",
            limit: 10,
            category: crate::providers::Category::Web,
            page,
            timeout: std::time::Duration::from_secs(1),
        }
    }

    #[tokio::test]
    async fn rejects_missing_key_and_excess_pages_before_sending() {
        let client = Client::new();
        assert!(matches!(
            fetch(&client, Provider::Brave, query(1), None, None).await,
            Err("Brave API key is not configured")
        ));
        assert!(matches!(
            fetch(&client, Provider::Brave, query(11), None, None).await,
            Err("Brave supports only 10 pages")
        ));
        assert!(matches!(
            fetch(&client, Provider::YaCy, query(1), None, None).await,
            Err("YaCy port is not configured")
        ));
    }

    #[test]
    fn endpoints_encode_queries_and_page_offsets() -> Result<(), &'static str> {
        let wiki = endpoint(Provider::Wikipedia, "a & b", 3, 24, None)?;
        assert_eq!(wiki.host_str(), Some("en.wikipedia.org"));
        assert!(wiki.as_str().contains("srsearch=a+%26+b"));
        assert!(wiki.as_str().contains("sroffset=48"));
        let brave = endpoint(Provider::Brave, "a & b", 10, 40, None)?;
        assert_eq!(brave.host_str(), Some("api.search.brave.com"));
        assert!(brave.as_str().contains("q=a+%26+b"));
        assert!(brave.as_str().contains("count=20&offset=9"));
        assert!(endpoint(Provider::Brave, "x", 11, 1, None).is_err());
        assert!(endpoint(Provider::Wikipedia, "x", 0, 1, None).is_err());
        Ok(())
    }

    #[test]
    fn new_provider_endpoints_and_responses() -> Result<(), &'static str> {
        let port = NonZeroU16::new(8090);
        assert_eq!(
            endpoint(Provider::Marginalia, "a & b", 3, 120, None)?.as_str(),
            "https://api2.marginalia-search.com/search?query=a+%26+b&count=100&page=3"
        );
        assert_eq!(
            endpoint(Provider::YaCy, "a & b", 3, 20, port)?.as_str(),
            "http://127.0.0.1:8090/yacysearch.json?query=a+%26+b&maximumRecords=10&startRecord=20&resource=local&verify=cacheonly"
        );
        assert!(endpoint(Provider::YaCy, "x", 1, 10, None).is_err());
        assert!(endpoint(Provider::YaCy, "x", usize::MAX, 10, port).is_err());
        for (provider, body) in [
            (Provider::Marginalia, br#"{"results":[{"url":"https://example.org/","title":"<b>Title</b>","description":"A &amp; B"},{"url":"javascript:bad","title":"bad"}]}"#.as_slice()),
            (Provider::YaCy, br#"{"channels":[{"items":[{"link":"https://example.org/","title":"<b>Title</b>","description":"A &amp; B"},{"link":"javascript:bad","title":"bad"}]}]}"#.as_slice()),
        ] {
            let hits = parse(provider, body, 10)?;
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].url.as_str(), "https://example.org/");
            assert_eq!(hits[0].title, "Title");
            assert_eq!(hits[0].snippet, "A & B");
            assert!(parse(provider, br#"{"results":{}}"#, 10).is_err());
        }
        assert!(parse(Provider::YaCy, br#"{"channels":[{"items":[]}]}"#, 10)?.is_empty());
        assert!(parse(Provider::Marginalia, br#"{"results":[]}"#, 10)?.is_empty());
        Ok(())
    }

    #[test]
    fn wikipedia_results_are_text_and_fixed_host() -> Result<(), &'static str> {
        let body = br#"{"query":{"search":[{"title":"Example / <script>","snippet":"A <span class='searchmatch'>match</span> &amp; text"}]}}"#;
        let hits = parse(Provider::Wikipedia, body, 10)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url.host_str(), Some("en.wikipedia.org"));
        assert!(hits[0].url.path().starts_with("/wiki/Example_"));
        assert!(hits[0].url.as_str().contains("%2F"));
        assert_eq!(hits[0].snippet, "A match & text");
        assert!(parse(Provider::Wikipedia, br#"{"query":{"search":[]}}"#, 10)?.is_empty());
        assert!(parse(Provider::Wikipedia, br#"{"error":{"info":"secret"}}"#, 10).is_err());
        Ok(())
    }

    #[test]
    fn brave_rejects_unsafe_urls_and_extracts_text() -> Result<(), &'static str> {
        let body = br#"{"web":{"results":[{"title":"<b>Safe</b> &amp; sound","url":"https://example.org/path?a=1&b=2","description":"A <img src=x onerror=alert(1)>snippet"},{"title":"bad","url":"javascript:alert(1)"},{"title":"bad","url":"https://user:pass@example.org/"},{"title":"bad","url":"//evil.example/"}]}}"#;
        let hits = parse(Provider::Brave, body, 10)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Safe & sound");
        assert_eq!(hits[0].snippet, "A snippet");
        assert!(parse(Provider::Brave, br"{}", 10)?.is_empty());
        assert!(parse(Provider::Brave, br#"{"web":{"results":{}}}"#, 10).is_err());
        Ok(())
    }
}
