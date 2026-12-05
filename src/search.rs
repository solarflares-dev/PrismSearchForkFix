use std::{collections::HashMap, time::Duration};

use reqwest::{Client, StatusCode, Url, header::HeaderValue};
use tokio::task::JoinSet;

use crate::providers::{Category, Hit, Provider};

#[path = "ranking.rs"]
mod ranking;

pub const MAX_PAGE: usize = 20;

pub const fn pageable(category: Category) -> bool {
    matches!(
        category,
        Category::Web | Category::Images | Category::Videos | Category::News
    )
}

const MAX_BODY: usize = 1_500_000;
const MAX_SHOPPING_BODY: usize = 6 * 1024 * 1024;

pub struct ResultItem {
    pub hit: Hit,
    pub sources: Vec<Provider>,
    pub thumbnail: Option<String>,
    pub key: Url,
    pub favicon: Option<String>,
    relevance: f64,
    score: f64,
}

pub struct Results {
    pub items: Vec<ResultItem>,
    pub failed: Vec<(Provider, &'static str)>,
    pub has_more: bool,
}

#[derive(Clone, Copy)]
pub struct Query<'a> {
    pub text: &'a str,
    pub limit: usize,
    pub category: Category,
    pub page: usize,
    pub timeout: Duration,
}

async fn fetch(
    client: &Client,
    provider: Provider,
    search: Query<'_>,
    key: Option<&HeaderValue>,
) -> Result<Vec<Hit>, &'static str> {
    if matches!(provider, Provider::Brave | Provider::Wikipedia) {
        return crate::official::fetch(client, provider, search, key).await;
    }
    let Query {
        text: query,
        limit,
        category,
        page,
        ..
    } = search;
    let body = if category == Category::Web {
        crate::web_transport::fetch(client, provider, query, page).await?
    } else {
        let url = vertical_url(provider, category, query, page, limit)
            .ok_or("Unsupported search category")?;
        let response = client
            .get(url)
            .header(reqwest::header::ACCEPT, "text/html")
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    "Timed out"
                } else {
                    "Connection failed"
                }
            })?;
        read_vertical_response(response, provider, category).await?
    };
    let limit = match category {
        Category::Web if provider == Provider::Bing => 10,
        Category::Web if provider == Provider::Yahoo => 7,
        Category::Web if provider == Provider::DuckDuckGo && page > 1 => 15,
        Category::Web => 10,
        Category::News => limit.min(10),
        Category::Images => limit.min(35),
        Category::Videos => 70,
        _ => limit,
    };
    if category == Category::Web {
        provider.parse(&String::from_utf8_lossy(&body), limit)
    } else {
        provider.parse_category(category, &String::from_utf8_lossy(&body), limit)
    }
}

fn vertical_url(
    provider: Provider,
    category: Category,
    query: &str,
    page: usize,
    limit: usize,
) -> Option<Url> {
    let (endpoint, first) = match category {
        Category::News => (
            "https://www.bing.com/news/infinitescrollajax",
            (page - 1) * limit.min(10) + 1,
        ),
        Category::Images if page > 1 => (
            "https://www.bing.com/images/async",
            (page - 1) * limit.min(35) + 1,
        ),
        _ => return provider.category_url(category, query),
    };
    let mut url = Url::parse(endpoint).ok()?;
    let mut pairs = url.query_pairs_mut();
    pairs.append_pair("q", query);
    match category {
        Category::News => {
            pairs
                .append_pair("InfiniteScroll", "1")
                .append_pair("first", &first.to_string())
                .append_pair("SFX", &(page - 1).to_string())
                .append_pair("form", "PTFTNR");
        }
        Category::Images => {
            pairs
                .append_pair("async", "1")
                .append_pair("first", &first.to_string())
                .append_pair("count", &limit.min(35).to_string());
        }
        _ => {}
    }
    drop(pairs);
    Some(url)
}

pub async fn read_response(response: reqwest::Response) -> Result<Vec<u8>, &'static str> {
    read_bounded_response(response, MAX_BODY).await
}

async fn read_vertical_response(
    response: reqwest::Response,
    provider: Provider,
    category: Category,
) -> Result<Vec<u8>, &'static str> {
    let max_bytes = if provider == Provider::Bing && category == Category::Shopping {
        MAX_SHOPPING_BODY
    } else {
        MAX_BODY
    };
    read_bounded_response(response, max_bytes).await
}

pub async fn read_bounded_response(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, &'static str> {
    if response.status().is_redirection()
        && response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|location| location.contains("/sp/captcha"))
    {
        return Err("Search provider challenge");
    }
    match response.status() {
        StatusCode::TOO_MANY_REQUESTS => return Err("Rate limited"),
        StatusCode::FORBIDDEN | StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => {
            return Err("Access denied");
        }
        StatusCode::NOT_FOUND => return Err("Provider endpoint not found"),
        status if status.is_redirection() => return Err("Unexpected provider redirect"),
        status if status.is_server_error() => return Err("Provider unavailable"),
        status if !status.is_success() => return Err("Provider rejected the request"),
        _ => {}
    }
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err("Response too large");
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Response interrupted")? {
        if chunk.len() > max_bytes - body.len() {
            return Err("Response too large");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub struct Backends<'a> {
    pub client: &'a Client,
    pub brave_key: Option<&'a HeaderValue>,
}

pub async fn run(backends: &Backends<'_>, sources: &[Provider], search: Query<'_>) -> Results {
    let Query {
        text: query,
        limit,
        category,
        page,
        timeout,
    } = search;
    let mut tasks = JoinSet::new();
    let mut hits = HashMap::new();
    for &provider in sources.iter().filter(|source| source.supports(category)) {
        let client = backends.client.clone();
        let key = backends
            .brave_key
            .filter(|_| provider == Provider::Brave)
            .cloned();
        let query = query.to_owned();
        tasks.spawn(async move {
            let search = Query {
                text: &query,
                limit,
                category,
                page,
                timeout,
            };
            let hits =
                tokio::time::timeout(timeout, fetch(&client, provider, search, key.as_ref()))
                    .await
                    .unwrap_or(Err("Timed out"));
            (provider, hits)
        });
    }
    while let Some(result) = tasks.join_next().await {
        if let Ok((provider, result)) = result {
            hits.insert(provider, result);
        }
    }
    let mut results = merge(
        sources
            .iter()
            .filter_map(|provider| hits.remove(provider).map(|hits| (*provider, hits))),
        if category == Category::Videos {
            70
        } else {
            limit
        },
        query,
        category,
    );
    results.has_more = pageable(category) && !results.items.is_empty();
    if category == Category::Videos {
        video_page(&mut results, limit, page);
    }
    if category != Category::Web {
        crate::preview::attach(backends.client, &mut results.items).await;
    }
    results
}

fn video_page(results: &mut Results, limit: usize, page: usize) {
    let start = (page - 1) * limit;
    results.has_more = results.items.len() > start + limit;
    results.items = std::mem::take(&mut results.items)
        .into_iter()
        .skip(start)
        .take(limit)
        .collect();
}

fn merge(
    sources: impl IntoIterator<Item = (Provider, Result<Vec<Hit>, &'static str>)>,
    limit: usize,
    query: &str,
    category: Category,
) -> Results {
    let (terms, phrase) = if category == Category::Web {
        (Vec::new(), Vec::new())
    } else {
        (
            query_terms(query),
            positive_words(query).flat_map(words).take(32).collect(),
        )
    };
    let mut items: Vec<ResultItem> = Vec::new();
    let mut indexes = HashMap::new();
    let mut failed = Vec::new();
    for (provider, hits) in sources {
        let hits = match hits {
            Ok(hits) => hits,
            Err(error) => {
                failed.push((provider, error));
                continue;
            }
        };
        for (rank, mut hit) in (0_u32..).zip(hits) {
            if !matches!(hit.url.scheme(), "http" | "https")
                || !hit.url.has_host()
                || !hit.url.username().is_empty()
                || hit.url.password().is_some()
            {
                continue;
            }
            strip_tracking(&mut hit.url);
            let mut canonical = hit.url.clone();
            canonical.set_fragment(None);
            if canonical.scheme() == "http" && canonical.port().is_none() {
                let _ = canonical.set_scheme("https");
            }
            let relevance = if category == Category::Web {
                0.0
            } else {
                relevance(&terms, &phrase, &hit)
            };
            let score = 1.0 / (20.0 + f64::from(rank));
            let index = indexes.entry(canonical.clone()).or_insert(items.len());
            if let Some(item) = items.get_mut(*index) {
                if !item.sources.contains(&provider) {
                    item.sources.push(provider);
                    item.score += score;
                    if item.hit.url.scheme() == "http" && hit.url.scheme() == "https" {
                        item.hit.url = hit.url;
                    }
                    item.relevance = item.relevance.max(relevance);
                    if item.hit.snippet.is_empty() {
                        item.hit.snippet = hit.snippet;
                    }
                    if item.hit.preview.is_none() {
                        item.hit.preview = hit.preview;
                    }
                }
            } else {
                items.push(ResultItem {
                    hit,
                    sources: vec![provider],
                    thumbnail: None,
                    key: canonical,
                    favicon: None,
                    relevance,
                    score,
                });
            }
        }
    }
    if category == Category::Web {
        ranking::rank(&mut items, query);
    } else {
        let weight = if category == Category::Videos {
            2.0
        } else {
            1.0
        };
        items.sort_by(|left, right| {
            right
                .relevance
                .mul_add(weight, right.score)
                .total_cmp(&left.relevance.mul_add(weight, left.score))
        });
    }
    items.truncate(limit);
    Results {
        items,
        failed,
        has_more: false,
    }
}

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

fn positive_words(query: &str) -> impl Iterator<Item = &str> + Clone {
    query
        .split_whitespace()
        .filter(|word| !word.starts_with('-') && !word.contains(':'))
}

fn query_terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    for term in positive_words(query).flat_map(words) {
        if !matches!(
            term.as_str(),
            "a" | "an" | "and" | "for" | "in" | "is" | "of" | "on" | "or" | "the" | "to" | "with"
        ) && !terms.contains(&term)
        {
            terms.push(term);
        }
        if terms.len() == 24 {
            break;
        }
    }
    terms
}

fn relevance(terms: &[String], phrase: &[String], hit: &Hit) -> f64 {
    if terms.is_empty() {
        return 0.0;
    }
    let title: Vec<_> = words(&hit.title).collect();
    let snippet: Vec<_> = words(&hit.snippet).collect();
    let mut weight = 0.0;
    let mut count = 0.0;
    for term in terms {
        count += 1.0;
        if title.contains(term) {
            weight += 0.024;
        } else if snippet.contains(term) {
            weight += 0.008;
        }
    }
    let bonus = if title == phrase
        || (terms.len() > 1 && title.windows(terms.len()).any(|words| words == terms))
    {
        0.018
    } else {
        0.0
    };
    weight / count + bonus
}

fn strip_tracking(url: &mut Url) {
    let tracking = |key: &str| {
        let key = key.to_ascii_lowercase();
        key.starts_with("utm_") || matches!(key.as_str(), "gclid" | "fbclid" | "msclkid")
    };
    if url.query_pairs().any(|(key, _)| tracking(&key)) {
        let keep: Vec<_> = url
            .query_pairs()
            .filter(|(key, _)| !tracking(key))
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        url.set_query(None);
        if !keep.is_empty() {
            url.query_pairs_mut().extend_pairs(keep);
        }
    }
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/search.rs");
}
