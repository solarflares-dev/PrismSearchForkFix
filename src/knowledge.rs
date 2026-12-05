use std::time::Duration;

use percent_encoding::percent_decode_str;
use reqwest::{Client, Url};
use serde_json::Value;

use crate::{preview, providers::Hit, search::read_response, view::escape};

const WIKI_HOST: &str = "en.wikipedia.org";
const WIKI_API: &str = "https://en.wikipedia.org/w/api.php";

fn article_title(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str() != Some(WIKI_HOST)
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
    {
        return None;
    }
    let path = url.path().strip_prefix("/wiki/")?;
    let title = percent_decode_str(path)
        .decode_utf8()
        .ok()?
        .replace('_', " ");
    (!title.trim().is_empty()
        && title.chars().count() <= 200
        && !title.contains(['#', '|', ':', '/'])
        && !title.chars().any(char::is_control))
    .then_some(title)
}

fn endpoint(title: &str) -> Option<Url> {
    let mut url = Url::parse(WIKI_API).ok()?;
    url.query_pairs_mut().extend_pairs([
        ("action", "query"),
        ("format", "json"),
        ("formatversion", "2"),
        ("titles", title),
        ("prop", "extracts|pageimages|pageprops"),
        ("piprop", "thumbnail|name"),
        ("pithumbsize", "250"),
        ("pilicense", "free"),
        ("ppprop", "disambiguation"),
        ("exintro", "1"),
        ("explaintext", "1"),
        ("exsentences", "2"),
    ]);
    Some(url)
}

pub async fn render(client: &Client, top: &Hit) -> Option<String> {
    let source = &top.url;
    let title = article_title(source)?;
    let body = fetch(client, &title).await?;
    let article = article(&title, &body)?;
    let image = if let Some((thumbnail, credits)) = article.photo {
        preview::wikimedia_thumbnail(client, thumbnail)
            .await
            .map(|data| (data, credits))
    } else {
        None
    };
    format_card(
        article.title,
        source,
        article.lead,
        image
            .as_ref()
            .map(|(data, credits)| (data.as_str(), credits)),
    )
}

async fn fetch(client: &Client, title: &str) -> Option<Value> {
    let response = client
        .get(endpoint(title)?)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .ok()?;
    let body = read_response(response).await.ok()?;
    serde_json::from_slice(&body).ok()
}

fn years(excerpt: &str) -> Option<(&str, &str)> {
    let (prefix, tail) = excerpt.split_once('(')?;
    if prefix.chars().count() > 120 || prefix.contains(['\n', '!', '?']) {
        return None;
    }
    let (dates, _) = tail.split_once(')')?;
    let (start, end) = dates
        .rsplit(';')
        .next()?
        .split_once('–')
        .or_else(|| dates.split_once(" - "))?;
    let start = year_at_end(start)?;
    let end = year_at_end(end)?;
    (start.parse::<u16>().ok()? <= end.parse::<u16>().ok()?).then_some((start, end))
}

fn year_at_end(date: &str) -> Option<&str> {
    let date = date.trim();
    let (day_and_month, year) = date.rsplit_once(' ').unwrap_or(("", date));
    if !day_and_month.split_whitespace().all(|word| {
        matches!(
            word,
            "January"
                | "February"
                | "March"
                | "April"
                | "May"
                | "June"
                | "July"
                | "August"
                | "September"
                | "October"
                | "November"
                | "December"
        ) || word.parse::<u8>().is_ok_and(|day| (1..=31).contains(&day))
    }) {
        return None;
    }
    ((3..=4).contains(&year.len()) && year.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(year)
}

struct Article<'a> {
    title: &'a str,
    lead: &'a str,
    photo: Option<(Url, Url)>,
}

fn article<'a>(title: &str, body: &'a Value) -> Option<Article<'a>> {
    let page = body.pointer("/query/pages/0")?;
    if page.pointer("/pageprops/disambiguation").is_some() || page.get("missing").is_some() {
        return None;
    }
    let heading = page.get("title")?.as_str()?;
    let lead = page.get("extract")?.as_str()?.trim();
    if heading.to_lowercase() != title.to_lowercase() || lead.is_empty() {
        return None;
    }
    Some(Article {
        title: heading,
        lead,
        photo: lead_photo(page),
    })
}

fn lead_photo(page: &Value) -> Option<(Url, Url)> {
    let mut thumbnail = Url::parse(page.pointer("/thumbnail/source")?.as_str()?).ok()?;
    // PageImages adds campaign parameters even to thumbnails fetched by the server.
    thumbnail.set_query(None);
    thumbnail.set_fragment(None);
    let file = page.get("pageimage")?.as_str()?.trim();
    if file.is_empty() || file.contains(['#', '|', '/']) || file.chars().any(char::is_control) {
        return None;
    }
    let mut credits = Url::parse("https://en.wikipedia.org/wiki/").ok()?;
    credits
        .path_segments_mut()
        .ok()?
        .pop_if_empty()
        .push(&format!("File:{file}"));
    Some((thumbnail, credits))
}

fn format_card(
    heading: &str,
    source: &Url,
    extract: &str,
    image: Option<(&str, &Url)>,
) -> Option<String> {
    let excerpt = extract.split_whitespace().collect::<Vec<_>>().join(" ");
    if excerpt.is_empty() {
        return None;
    }
    let cut = excerpt.char_indices().nth(900);
    let excerpt = cut.map_or(excerpt.as_str(), |(end, _)| {
        excerpt[..end]
            .rsplit_once(' ')
            .map_or(&excerpt[..end], |(text, _)| text)
    });
    let ellipsis = if cut.is_some() { "…" } else { "" };
    let dates = years(excerpt).map_or_else(String::new, |(start, end)| {
        format!(r#"<p class="knowledge-dates">{start}–{end}</p>"#)
    });
    let photo = image.map_or_else(String::new, |(data, credits)| {
        format!(
            r#"<figure class="knowledge-photo"><img src="{}" alt="" decoding="async"><figcaption><a href="{}" rel="noreferrer">Image credits and license</a></figcaption></figure>"#,
            escape(data),
            escape(credits.as_str())
        )
    });
    Some(format!(
        r#"<section class="rich-card knowledge-card"><p class="rich-kicker">Wikipedia</p><h2>{}</h2>{dates}<div class="knowledge-content"><p>{}{ellipsis}</p>{photo}</div><p class="rich-actions"><a href="{}" rel="noreferrer">Read on Wikipedia</a><a href="https://creativecommons.org/licenses/by-sa/4.0/" rel="noreferrer">CC BY-SA 4.0</a></p></section>"#,
        escape(heading),
        escape(excerpt),
        escape(source.as_str())
    ))
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/knowledge.rs");
}
