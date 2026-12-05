use std::sync::LazyLock;

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use reqwest::Url;
use scraper::{ElementRef, Html, Selector};

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    #[default]
    Web,
    Images,
    Videos,
    News,
    Shopping,
    Maps,
}

impl Category {
    pub const ALL: [Self; 6] = [
        Self::Web,
        Self::Images,
        Self::Videos,
        Self::News,
        Self::Shopping,
        Self::Maps,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Images => "images",
            Self::Videos => "videos",
            Self::News => "news",
            Self::Shopping => "shopping",
            Self::Maps => "maps",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Web => "Web",
            Self::Images => "Images",
            Self::Videos => "Videos",
            Self::News => "News",
            Self::Shopping => "Shopping",
            Self::Maps => "Maps",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    #[serde(rename = "duckduckgo")]
    DuckDuckGo,
    Bing,
    Startpage,
    Yahoo,
    Brave,
    Wikipedia,
}

pub const DEFAULT_PROVIDERS: [Provider; 4] = [
    Provider::DuckDuckGo,
    Provider::Bing,
    Provider::Startpage,
    Provider::Yahoo,
];

pub const ALL: [Provider; 6] = [
    Provider::DuckDuckGo,
    Provider::Bing,
    Provider::Startpage,
    Provider::Yahoo,
    Provider::Brave,
    Provider::Wikipedia,
];

#[derive(Clone, Debug)]
pub struct Hit {
    pub title: String,
    pub url: Url,
    pub snippet: String,
    pub preview: Option<Url>,
}

struct Selectors {
    result: Selector,
    link: Selector,
    snippet: Selector,
}

fn selectors(result: &str, link: &str, snippet: &str) -> Selectors {
    // These selectors are fixed literals, so failure indicates a programming error.
    Selectors {
        result: Selector::parse(result).expect("valid result selector"),
        link: Selector::parse(link).expect("valid link selector"),
        snippet: Selector::parse(snippet).expect("valid snippet selector"),
    }
}

static DDG: LazyLock<Selectors> =
    LazyLock::new(|| selectors(".result", "a.result__a", ".result__snippet"));
static BING: LazyLock<Selectors> = LazyLock::new(|| selectors("li.b_algo", "h2 a", ".b_caption p"));
static BING_NEWS: LazyLock<Selectors> =
    LazyLock::new(|| selectors("div.newsitem", "a.title", "div.snippet"));
static STARTPAGE: LazyLock<Selectors> = LazyLock::new(|| {
    selectors(
        ".w-gl__result, .result",
        "a.result-link, .w-gl__result-title a, h3 a, a:has(h3)",
        ".w-gl__description, .result-description, .description",
    )
});
static YAHOO: LazyLock<Selectors> =
    LazyLock::new(|| selectors("div.algo, div.algo-sr", "h3 a, a:has(h3)", ".compText"));

impl Provider {
    pub const fn id(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "duckduckgo",
            Self::Bing => "bing",
            Self::Startpage => "startpage",
            Self::Yahoo => "yahoo",
            Self::Brave => "brave",
            Self::Wikipedia => "wikipedia",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
            Self::Startpage => "Startpage",
            Self::Yahoo => "Yahoo",
            Self::Brave => "Brave Search",
            Self::Wikipedia => "Wikipedia",
        }
    }

    pub const fn supports(self, category: Category) -> bool {
        matches!(category, Category::Web)
            || matches!(
                (self, category),
                (
                    Self::Bing,
                    Category::Images
                        | Category::Videos
                        | Category::News
                        | Category::Shopping
                        | Category::Maps
                )
            )
    }

    pub fn category_url(self, category: Category, query: &str) -> Option<Url> {
        let (base, key, extra) = match (self, category) {
            (_, Category::Web) => return Some(self.search_url(query)),
            (Self::DuckDuckGo, Category::Images) => {
                ("https://duckduckgo.com/", "q", Some(("iax", "images")))
            }
            (Self::DuckDuckGo, Category::Videos) => {
                ("https://duckduckgo.com/", "q", Some(("iax", "videos")))
            }
            (Self::DuckDuckGo, Category::News) => {
                ("https://duckduckgo.com/", "q", Some(("iar", "news")))
            }
            (Self::DuckDuckGo, Category::Shopping) => {
                ("https://duckduckgo.com/", "q", Some(("ia", "shopping")))
            }
            (Self::DuckDuckGo, Category::Maps) => {
                ("https://duckduckgo.com/", "q", Some(("ia", "maps")))
            }
            (Self::Bing, Category::Images) => ("https://www.bing.com/images/search", "q", None),
            (Self::Bing, Category::Videos) => ("https://www.bing.com/videos/search", "q", None),
            (Self::Bing, Category::News) => ("https://www.bing.com/news/search", "q", None),
            (Self::Bing, Category::Shopping) => ("https://www.bing.com/shop", "q", None),
            (Self::Bing, Category::Maps) => ("https://www.bing.com/maps", "q", None),
            (Self::Startpage, Category::Images) => (
                "https://www.startpage.com/sp/search",
                "query",
                Some(("cat", "images")),
            ),
            (Self::Startpage, Category::Videos) => (
                "https://www.startpage.com/sp/search",
                "query",
                Some(("cat", "video")),
            ),
            (Self::Startpage, Category::News) => (
                "https://www.startpage.com/sp/search",
                "query",
                Some(("cat", "news")),
            ),
            (Self::Yahoo, Category::Images) => {
                ("https://images.search.yahoo.com/search/images", "p", None)
            }
            (Self::Yahoo, Category::Videos) => {
                ("https://video.search.yahoo.com/search/video", "p", None)
            }
            (Self::Yahoo, Category::News) => ("https://news.search.yahoo.com/search", "p", None),
            _ => return None,
        };
        let mut url = Url::parse(base).expect("valid category endpoint");
        url.query_pairs_mut().append_pair(key, query);
        if let Some((key, value)) = extra {
            url.query_pairs_mut().append_pair(key, value);
        }
        Some(url)
    }

    pub fn search_url(self, query: &str) -> Url {
        let (base, key) = match self {
            Self::DuckDuckGo => ("https://html.duckduckgo.com/html/", "q"),
            Self::Bing => ("https://www.bing.com/search", "q"),
            Self::Startpage => ("https://www.startpage.com/sp/search", "query"),
            Self::Yahoo => ("https://search.yahoo.com/search", "p"),
            Self::Brave => ("https://search.brave.com/search", "q"),
            Self::Wikipedia => ("https://en.wikipedia.org/w/index.php", "search"),
        };
        // The endpoint literals are fixed and valid.
        let mut url = Url::parse(base).expect("valid search endpoint");
        url.query_pairs_mut().append_pair(key, query);
        url
    }

    pub fn parse(self, html: &str, limit: usize) -> Result<Vec<Hit>, &'static str> {
        self.parse_category(Category::Web, html, limit)
    }

    pub fn parse_category(
        self,
        category: Category,
        html: &str,
        limit: usize,
    ) -> Result<Vec<Hit>, &'static str> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if !self.supports(category) {
            return Err("Unsupported search category");
        }
        let lower = html.to_ascii_lowercase();
        if lower.contains("challenge-form")
            || lower.contains("/sp/captcha")
            || lower.contains("verify you are human")
            || lower.contains("unusual traffic")
        {
            return Err("Search provider challenge");
        }
        if self == Self::Startpage && html.contains("UIStartpage.AppSerpWeb") {
            return parse_startpage(html, limit);
        }
        let document = Html::parse_document(html);
        if self == Self::Bing && matches!(category, Category::Shopping | Category::Maps) {
            return parse_bing_structured(category, &document, &lower, limit);
        }
        if self == Self::Bing && matches!(category, Category::Images | Category::Videos) {
            return parse_bing_media(category, &document, &lower, limit);
        }
        if self == Self::Bing && category == Category::News {
            return parse_bing_news(&document, &lower, limit);
        }
        let selectors = match (self, category) {
            (Self::DuckDuckGo, _) => &*DDG,
            (Self::Bing, _) => &*BING,
            (Self::Startpage, _) => &*STARTPAGE,
            (Self::Yahoo, _) => &*YAHOO,
            (Self::Brave | Self::Wikipedia, _) => {
                return Err("Provider uses structured results");
            }
        };
        let mut hits = Vec::new();
        let mut recognized = false;
        for result in document.select(&selectors.result) {
            let Some(link) = result.select(&selectors.link).next() else {
                continue;
            };
            recognized = true;
            let Some(url) = link
                .value()
                .attr("href")
                .and_then(|href| result_url(self, href))
            else {
                continue;
            };
            let title = link.value().attr("aria-label").map_or_else(
                || text(link, 300),
                |label| label.chars().take(300).collect(),
            );
            if title.is_empty() {
                continue;
            }
            let snippet = result
                .select(&selectors.snippet)
                .next()
                .map_or_default(|element| text(element, 1000));
            hits.push(Hit {
                title,
                url,
                snippet,
                preview: None,
            });
            if hits.len() == limit {
                break;
            }
        }
        if !recognized {
            if lower.contains("no results found")
                || lower.contains("no results.")
                || lower.contains("did not match any documents")
            {
                return Ok(Vec::new());
            }
            return Err("Unrecognized search response");
        }
        Ok(hits)
    }
}

fn parse_bing_news(document: &Html, lower: &str, limit: usize) -> Result<Vec<Hit>, &'static str> {
    static SOURCE: LazyLock<Selector> = LazyLock::new(|| {
        Selector::parse(".source span[aria-label]").expect("valid source selector")
    });
    let hits: Vec<_> = document
        .select(&BING_NEWS.result)
        .filter_map(|card| {
            let anchor = card.select(&BING_NEWS.link).next();
            let actual_url = card
                .value()
                .attr("data-url")
                .and_then(safe_url)
                .or_else(|| {
                    anchor
                        .and_then(|link| link.value().attr("href"))
                        .and_then(safe_url)
                })?;
            let url = if actual_url.host_str() == Some("www.bing.com")
                && actual_url.path() == "/news/apiclick.aspx"
            {
                let target = actual_url.query_pairs().find(|(key, _)| key == "url")?.1;
                safe_url(&target)?
            } else {
                actual_url
            };
            let title = card
                .value()
                .attr("data-title")
                .filter(|title| !title.trim().is_empty())
                .map_or_else(
                    || anchor.map_or_default(|link| text(link, 300)),
                    |title| title.chars().take(300).collect(),
                );
            if title.is_empty() {
                return None;
            }
            let source = card
                .select(&SOURCE)
                .next()
                .and_then(|element| element.value().attr("aria-label"))
                .or_else(|| card.value().attr("data-author"))
                .unwrap_or_default();
            let summary = card
                .select(&BING_NEWS.snippet)
                .next()
                .map_or_default(|element| text(element, 1000));
            let snippet = [source, &summary]
                .into_iter()
                .filter(|part| !part.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
                .chars()
                .take(1000)
                .collect();
            let preview = ["data-src-hq", "src", "data-src"]
                .into_iter()
                .find_map(|attribute| image_attribute(card, "a.imagelink img", attribute));
            Some(Hit {
                title,
                url,
                snippet,
                preview,
            })
        })
        .take(limit)
        .collect();
    if hits.is_empty() && !lower.contains("no results") {
        return Err("Unrecognized news response");
    }
    Ok(hits)
}

fn parse_bing_media(
    category: Category,
    document: &Html,
    lower: &str,
    limit: usize,
) -> Result<Vec<Hit>, &'static str> {
    static IMAGES: LazyLock<Selector> =
        LazyLock::new(|| Selector::parse("li:has(a.iusc[m])").expect("valid image selector"));
    static VIDEOS: LazyLock<Selector> = LazyLock::new(|| {
        Selector::parse("div[id*=mc_vtvc_video]:has(.vrhdata[vrhm]), div[id*=mc_vtvc_video][mmeta], div.mc_vtvc[mmeta]")
            .expect("valid video selector")
    });
    static IMAGE_METADATA: LazyLock<Selector> =
        LazyLock::new(|| Selector::parse("a.iusc[m]").expect("valid selector"));
    static VIDEO_METADATA: LazyLock<Selector> =
        LazyLock::new(|| Selector::parse(".vrhdata[vrhm]").expect("valid selector"));
    let images = category == Category::Images;
    let hits: Vec<_> = document
        .select(if images { &IMAGES } else { &VIDEOS })
        .filter_map(|card| {
            let metadata_attr = if images {
                card.select(&IMAGE_METADATA).next()?.value().attr("m")?
            } else {
                card.select(&VIDEO_METADATA)
                    .next()
                    .and_then(|node| node.value().attr("vrhm"))
                    .or_else(|| card.value().attr("mmeta"))?
            };
            let metadata: serde_json::Value = serde_json::from_str(metadata_attr).ok()?;
            let field = |key| metadata.get(key).and_then(serde_json::Value::as_str);
            let href = if images {
                field("purl")
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| field("murl"))
            } else {
                field("murl")
            }?;
            let url = safe_url(href)?;
            let title = card_text(
                card,
                if images {
                    ".infnmpt a"
                } else {
                    ".mc_vtvc_title"
                },
                300,
            )
            .filter(|title| !title.is_empty())
            .or_else(|| {
                field(if images { "t" } else { "vt" })
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.chars().take(300).collect())
            })
            .or_else(|| {
                field("desc")
                    .filter(|s| images && !s.trim().is_empty())
                    .map(|s| s.chars().take(300).collect())
            })
            .or_else(|| url.host_str().map(str::to_owned))?;
            let parts = if images {
                vec![
                    field("desc").map(str::to_owned),
                    card_text(card, ".imgpt .lnkw a", 300),
                    card_text(card, ".imgpt > div > span", 300),
                ]
            } else {
                vec![field("du").map(str::to_owned), video_metadata(card)]
            };
            let snippet = parts
                .into_iter()
                .flatten()
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
                .chars()
                .take(1000)
                .collect();
            let preview = media_preview(card, images, field("turl"));
            Some(Hit {
                title,
                url,
                snippet,
                preview,
            })
        })
        .take(limit)
        .collect();
    if hits.is_empty() && !lower.contains("no results") {
        return Err("Unrecognized search response");
    }
    Ok(hits)
}

fn media_preview(card: ElementRef<'_>, images: bool, turl: Option<&str>) -> Option<Url> {
    static IMAGE_THUMBNAILS: LazyLock<Selector> =
        LazyLock::new(|| Selector::parse(".iusc img, img.mimg").expect("valid image selector"));
    static VIDEO_THUMBNAILS: LazyLock<Selector> = LazyLock::new(|| {
        Selector::parse("img[data-src-hq], .mc_vtvc_th img")
            .expect("valid video thumbnail selector")
    });
    let from_img = |attribute| {
        card.select(if images {
            &IMAGE_THUMBNAILS
        } else {
            &VIDEO_THUMBNAILS
        })
        .filter_map(|img| img.value().attr(attribute))
        .find_map(bing_thumbnail)
    };
    let from_metadata = || turl.and_then(bing_thumbnail);
    if images {
        from_metadata()
            .or_else(|| from_img("data-src-hq"))
            .or_else(|| from_img("data-src"))
            .or_else(|| from_img("src"))
    } else {
        from_img("data-src-hq")
            .or_else(from_metadata)
            .or_else(|| from_img("src"))
            .or_else(|| from_img("data-src"))
    }
}

fn bing_thumbnail(value: &str) -> Option<Url> {
    static BASE: LazyLock<Url> =
        LazyLock::new(|| Url::parse("https://www.bing.com/").expect("valid thumbnail base"));
    BASE.join(value).ok().filter(crate::preview::allowed)
}

fn video_metadata(card: ElementRef<'_>) -> Option<String> {
    static FIELDS: LazyLock<Selector> = LazyLock::new(|| {
        Selector::parse(".mc_vtvc_meta_block span:not(:has(span))")
            .expect("valid metadata selector")
    });
    let parts: Vec<_> = card
        .select(&FIELDS)
        .map(|field| text(field, 80))
        .filter(|part| !part.is_empty())
        .take(4)
        .collect();
    if parts.is_empty() {
        card_text(card, ".mc_vtvc_meta_block", 320)
    } else {
        Some(parts.join(" · "))
    }
}

fn safe_url(href: &str) -> Option<Url> {
    if href.trim().is_empty() {
        return None;
    }
    result_url(Provider::Bing, href)
}

fn image_attribute(card: ElementRef<'_>, selector: &str, attribute: &str) -> Option<Url> {
    let selector = Selector::parse(selector).ok()?;
    card.select(&selector)
        .next()?
        .value()
        .attr(attribute)
        .and_then(safe_url)
}

fn card_text(card: ElementRef<'_>, selector: &str, limit: usize) -> Option<String> {
    let selector = Selector::parse(selector).ok()?;
    card.select(&selector)
        .next()
        .map(|element| text(element, limit))
}

fn bing_products(document: &Html, limit: usize) -> Vec<Hit> {
    static CARDS: LazyLock<Selector> =
        LazyLock::new(|| Selector::parse("li.br-item").expect("valid product selector"));
    static TITLES: LazyLock<Selector> = LazyLock::new(|| {
        Selector::parse("a.br-titlelink[href]").expect("valid product title selector")
    });
    document
        .select(&CARDS)
        .filter_map(|card| {
            let anchor = card.select(&TITLES).next()?;
            let url = result_url(Provider::Bing, anchor.value().attr("href")?)?;
            if url.host_str() != Some("www.bing.com") || url.path() != "/shop/productdetails" {
                return None;
            }
            let title = text(anchor, 300);
            if title.is_empty() {
                return None;
            }
            let snippet = [
                card_text(card, ".br-standardPrice, .br-price", 80),
                card_text(card, ".br-sellerName", 120),
            ]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            let preview = image_attribute(card, ".br-pdMainImg img", "src")
                .or_else(|| image_attribute(card, ".br-pdMainImg img", "data-src"));
            Some(Hit {
                title,
                url,
                snippet,
                preview,
            })
        })
        .take(limit)
        .collect()
}

fn parse_bing_structured(
    category: Category,
    document: &Html,
    lower: &str,
    limit: usize,
) -> Result<Vec<Hit>, &'static str> {
    static SCRIPTS: LazyLock<Selector> = LazyLock::new(|| {
        Selector::parse("script[type='application/ld+json']").expect("valid selector")
    });
    let mut hits = if category == Category::Shopping {
        bing_products(document, limit)
    } else {
        Vec::new()
    };
    if !hits.is_empty() {
        return Ok(hits);
    }
    for script in document.select(&SCRIPTS) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&script.inner_html()) {
            collect_structured(&value, category, limit, &mut hits);
        }
    }
    if hits.is_empty() && !lower.contains("no results") {
        return Err("Unrecognized search response");
    }
    Ok(hits)
}

fn collect_structured(
    value: &serde_json::Value,
    category: Category,
    limit: usize,
    hits: &mut Vec<Hit>,
) {
    if hits.len() >= limit {
        return;
    }
    if let Some(array) = value.as_array() {
        for item in array {
            collect_structured(item, category, limit, hits);
        }
        return;
    }
    let Some(object) = value.as_object() else {
        return;
    };
    let matches_type = |kind: &str| match category {
        Category::Shopping => kind == "Product",
        Category::Maps => matches!(kind, "Place" | "LocalBusiness"),
        _ => false,
    };
    let valid_type = object.get("@type").is_some_and(|kind| {
        kind.as_str().is_some_and(matches_type)
            || kind.as_array().is_some_and(|kinds| {
                kinds
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .any(matches_type)
            })
    });
    if valid_type {
        let string = |key: &str| {
            object
                .get(key)
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.trim().is_empty())
        };
        let offer = object.get("offers").and_then(|v| {
            if v.is_array() {
                v.as_array()?.first()
            } else {
                Some(v)
            }
        });
        let href = string("url").or_else(|| {
            offer
                .and_then(|v| v.get("url"))
                .and_then(serde_json::Value::as_str)
        });
        if let (Some(title), Some(url)) = (string("name"), href.and_then(safe_url)) {
            let snippet = structured_snippet(value, offer, category);
            let image = object.get("image").and_then(|v| {
                if v.is_array() {
                    v.as_array()?.first()
                } else {
                    Some(v)
                }
            });
            let preview = image
                .and_then(|v| {
                    v.as_str()
                        .or_else(|| v.get("url").and_then(serde_json::Value::as_str))
                })
                .and_then(safe_url);
            hits.push(Hit {
                title: title.chars().take(300).collect(),
                url,
                snippet: snippet.chars().take(1000).collect(),
                preview,
            });
        }
    }
    for key in ["@graph", "itemListElement", "item", "mainEntity"] {
        if let Some(child) = object.get(key) {
            collect_structured(child, category, limit, hits);
        }
    }
}

fn structured_snippet(
    value: &serde_json::Value,
    offer: Option<&serde_json::Value>,
    category: Category,
) -> String {
    if category == Category::Shopping {
        let price = offer.and_then(|v| v.get("price")).and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_number().map(ToString::to_string))
        });
        let currency = offer
            .and_then(|v| v.get("priceCurrency"))
            .and_then(serde_json::Value::as_str);
        let seller = offer
            .and_then(|v| v.pointer("/seller/name"))
            .and_then(serde_json::Value::as_str);
        let price = price.map(|price| {
            if let Some(currency) = currency {
                format!("{currency} {price}")
            } else {
                price
            }
        });
        return [price.as_deref(), seller]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
    }
    value.get("address").map_or_default(|address| {
        address.as_str().map_or_else(
            || {
                [
                    "streetAddress",
                    "addressLocality",
                    "addressRegion",
                    "postalCode",
                    "addressCountry",
                ]
                .into_iter()
                .filter_map(|key| address.get(key).and_then(serde_json::Value::as_str))
                .collect::<Vec<_>>()
                .join(", ")
            },
            str::to_owned,
        )
    })
}

fn parse_startpage(html: &str, limit: usize) -> Result<Vec<Hit>, &'static str> {
    let json = html
        .split_once("UIStartpage.AppSerpWeb")
        .ok_or("Unrecognized search response")?
        .1
        .trim_start()
        .strip_prefix(',')
        .ok_or("Unrecognized search response")?
        .trim_start();
    let value: serde_json::Value = serde_json::Deserializer::from_str(json)
        .into_iter()
        .next()
        .ok_or("Unrecognized search response")?
        .map_err(|_| "Unrecognized search response")?;
    let groups = value
        .pointer("/render/presenter/regions/mainline")
        .and_then(serde_json::Value::as_array)
        .ok_or("Unrecognized search response")?;
    let mut hits = Vec::new();
    for group in groups {
        if group
            .get("display_type")
            .and_then(serde_json::Value::as_str)
            != Some("web-google")
        {
            continue;
        }
        let Some(results) = group.get("results").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for result in results {
            let Some(url) = result
                .get("clickUrl")
                .and_then(serde_json::Value::as_str)
                .and_then(|href| result_url(Provider::Startpage, href))
            else {
                continue;
            };
            let Some(title) = result.get("title").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let title_fragment = Html::parse_fragment(title);
            let title = text(title_fragment.root_element(), 300);
            if title.is_empty() {
                continue;
            }
            let snippet_fragment = Html::parse_fragment(
                result
                    .get("description")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(""),
            );
            hits.push(Hit {
                title,
                url,
                snippet: text(snippet_fragment.root_element(), 1000),
                preview: None,
            });
            if hits.len() == limit {
                return Ok(hits);
            }
        }
    }
    Ok(hits)
}

fn text(element: ElementRef<'_>, limit: usize) -> String {
    let mut normalized = String::new();
    let mut count = 0;
    let mut space = false;
    for ch in element.text().flat_map(str::chars) {
        if ch.is_whitespace() {
            space = count != 0;
            continue;
        }
        if count + usize::from(space) >= limit {
            break;
        }
        if space {
            normalized.push(' ');
            count += 1;
            space = false;
        }
        normalized.push(ch);
        count += 1;
    }
    normalized
}

fn result_url(provider: Provider, href: &str) -> Option<Url> {
    let base = provider.search_url("");
    let mut url = base.join(href).ok()?;
    for _ in 0..4 {
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        let host = url.host_str()?;
        let next = match provider {
            Provider::DuckDuckGo
                if host == "duckduckgo.com" || host.ends_with(".duckduckgo.com") =>
            {
                url.query_pairs()
                    .find(|(key, _)| key == "uddg")
                    .map(|(_, value)| value.into_owned())
            }
            Provider::Bing
                if (host == "bing.com" || host.ends_with(".bing.com"))
                    && url.path().starts_with("/ck/a") =>
            {
                let value = url.query_pairs().find(|(key, _)| key == "u")?.1;
                let encoded = value.strip_prefix("a1")?;
                let bytes = URL_SAFE_NO_PAD
                    .decode(encoded)
                    .or_else(|_| URL_SAFE.decode(encoded))
                    .or_else(|_| STANDARD_NO_PAD.decode(encoded))
                    .or_else(|_| STANDARD.decode(encoded))
                    .ok()?;
                Some(String::from_utf8(bytes).ok()?)
            }
            Provider::Yahoo if host == "yahoo.com" || host.ends_with(".yahoo.com") => {
                if let Some((_, rest)) = url.path().split_once("/RU=") {
                    let encoded = rest.split("/RK=").next()?;
                    if !rest.contains("/RK=") {
                        return None;
                    }
                    let query = format!("v={}", encoded.replace('+', "%2B"));
                    Some(
                        Url::parse(&format!("https://example.invalid/?{query}"))
                            .ok()?
                            .query_pairs()
                            .next()?
                            .1
                            .into_owned(),
                    )
                } else {
                    None
                }
            }
            _ => None,
        };
        match next {
            Some(next) => url = Url::parse(&next).ok()?,
            None => return Some(url),
        }
    }
    None
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/providers.rs");
}
