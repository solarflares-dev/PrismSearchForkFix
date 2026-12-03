use std::{collections::HashMap, num::NonZeroU16, time::Duration};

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
    yacy_port: Option<NonZeroU16>,
) -> Result<Vec<Hit>, &'static str> {
    if matches!(
        provider,
        Provider::Brave | Provider::Wikipedia | Provider::Marginalia | Provider::YaCy
    ) {
        return crate::official::fetch(client, provider, search, key, yacy_port).await;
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
        read_response(response).await?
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

pub async fn read_response(mut response: reqwest::Response) -> Result<Vec<u8>, &'static str> {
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
        .is_some_and(|length| length > MAX_BODY as u64)
    {
        return Err("Response too large");
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Response interrupted")? {
        if chunk.len() > MAX_BODY - body.len() {
            return Err("Response too large");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub struct Backends<'a> {
    pub client: &'a Client,
    pub brave_key: Option<&'a HeaderValue>,
    pub marginalia_key: Option<&'a HeaderValue>,
    pub local_yacy: Option<(&'a Client, NonZeroU16)>,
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
        let (client, key, yacy_port) = match provider {
            Provider::YaCy => {
                let Some((client, port)) = backends.local_yacy else {
                    hits.insert(provider, Err("YaCy is only available on the Direct route"));
                    continue;
                };
                (client, None, Some(port))
            }
            Provider::Brave => (backends.client, backends.brave_key, None),
            Provider::Marginalia => (backends.client, backends.marginalia_key, None),
            _ => (backends.client, None, None),
        };
        let client = client.clone();
        let key = key.cloned();
        let query = query.to_owned();
        tasks.spawn(async move {
            let search = Query {
                text: &query,
                limit,
                category,
                page,
                timeout,
            };
            let hits = tokio::time::timeout(
                timeout,
                fetch(&client, provider, search, key.as_ref(), yacy_port),
            )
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
    let terms = if category == Category::Web {
        Vec::new()
    } else {
        query_terms(query)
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
                relevance(&terms, &hit)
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

fn query_terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    for term in query
        .split_whitespace()
        .filter(|word| !word.starts_with('-') && !word.contains(':'))
        .flat_map(words)
    {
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

fn relevance(terms: &[String], hit: &Hit) -> f64 {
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
    let phrase = if terms.len() > 1 && title.windows(terms.len()).any(|words| words == terms) {
        0.018
    } else {
        0.0
    };
    weight / count + phrase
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

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(url: &str) -> Result<Hit, Box<dyn std::error::Error>> {
        Ok(Hit {
            title: "Title".into(),
            url: Url::parse(url)?,
            snippet: String::new(),
            preview: None,
        })
    }

    #[tokio::test]
    async fn web_results_show_site_above_title_without_changing_media_markup()
    -> Result<(), Box<dyn std::error::Error>> {
        let results = merge(
            [(Provider::Bing, Ok(vec![hit("https://example.com/a")?]))],
            1,
            "",
            Category::Web,
        );
        let config = crate::config::Config::default();
        let mut page = crate::view::Page::new(&config);
        page.results = Some(&results);
        for category in [Category::Web, Category::Videos] {
            page.category = category;
            let rendered = page.render(StatusCode::OK);
            let body = axum::body::to_bytes(rendered.into_body(), 65_536).await?;
            let html = std::str::from_utf8(&body)?;
            assert!(html.contains(r#"data-result-key="https://example.com/a""#));
            if category == Category::Web {
                assert!(html.contains(r#"<p class="result-source"><span class="site-icon""#));
                assert!(html.contains(r#"<span class="result-host">example.com</span></p><h2>"#));
            } else {
                assert!(html.contains("result-grid--videos"));
                assert!(!html.contains("result-source"));
                assert!(html.contains(r#"href="https://example.com/a"><span class="site-icon""#));
            }
        }
        Ok(())
    }

    #[test]
    fn second_video_page_starts_after_the_first_group() -> Result<(), Box<dyn std::error::Error>> {
        let mut results = merge(
            [(
                Provider::Bing,
                Ok(vec![
                    hit("https://example.com/a")?,
                    hit("https://example.com/b")?,
                    hit("https://example.com/c")?,
                ]),
            )],
            70,
            "",
            Category::Videos,
        );
        video_page(&mut results, 2, 2);
        assert_eq!(results.items.len(), 1);
        assert_eq!(results.items[0].hit.url.path(), "/c");
        assert!(!results.has_more);
        Ok(())
    }

    #[test]
    fn later_vertical_pages_use_real_bing_offsets() -> Result<(), &'static str> {
        let images = vertical_url(Provider::Bing, Category::Images, "red roses", 3, 12)
            .ok_or("no image URL")?;
        assert_eq!(images.path(), "/images/async");
        assert!(
            images
                .query_pairs()
                .any(|(key, value)| key == "first" && value == "25")
        );
        let news =
            vertical_url(Provider::Bing, Category::News, "science", 2, 24).ok_or("no news URL")?;
        assert!(
            news.query_pairs()
                .any(|(key, value)| key == "first" && value == "11")
        );
        Ok(())
    }

    #[test]
    fn exact_titles_move_up_and_https_duplicates_keep_attribution()
    -> Result<(), Box<dyn std::error::Error>> {
        let noise = hit("https://example.com/general")?;
        let mut matched = hit("http://example.com/roses#care")?;
        matched.title = "Red roses care guide".into();
        let mut secure = hit("https://example.com/roses")?;
        secure.title = "Rose tips".into();
        let single = merge(
            [(Provider::Bing, Ok(vec![noise, matched]))],
            3,
            "red roses site:example.com -buy",
            Category::Web,
        );
        assert_eq!(single.items[0].hit.title, "Red roses care guide");
        let mut single_items = single.items.into_iter();
        let first = single_items.next().ok_or("missing result")?;
        let results = merge(
            [
                (Provider::Bing, Ok(vec![first.hit])),
                (Provider::Yahoo, Ok(vec![secure])),
            ],
            3,
            "red roses",
            Category::Web,
        );
        assert_eq!(results.items.len(), 1);
        assert_eq!(
            results.items[0].hit.url.as_str(),
            "https://example.com/roses"
        );
        assert_eq!(results.items[0].sources, [Provider::Bing, Provider::Yahoo]);
        Ok(())
    }

    #[test]
    fn merges_distinct_sources_without_counting_repeats() -> Result<(), Box<dyn std::error::Error>>
    {
        let results = merge(
            [
                (
                    Provider::Bing,
                    Ok(vec![
                        hit("https://example.com/first")?,
                        hit("https://example.com/?v=1&utm_medium=test#intro")?,
                        hit("https://example.com/?v=1")?,
                    ]),
                ),
                (
                    Provider::Yahoo,
                    Ok(vec![
                        hit("javascript:noop")?,
                        hit("https://example.com/?gclid=test&v=1")?,
                    ]),
                ),
                (Provider::Startpage, Err("Timed out")),
            ],
            1,
            "",
            Category::Web,
        );
        assert_eq!(results.items.len(), 1);
        let first = &results.items[0];
        assert_eq!(first.hit.url.as_str(), "https://example.com/?v=1#intro");
        assert_eq!(first.sources, [Provider::Bing, Provider::Yahoo]);
        assert!((first.score - 2.0 / 21.0).abs() < f64::EPSILON);
        assert_eq!(results.failed, [(Provider::Startpage, "Timed out")]);
        Ok(())
    }
}
