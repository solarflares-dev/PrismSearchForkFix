use std::{fmt::Write as _, time::Duration};

use reqwest::{Client, Url, header::HeaderValue};
use serde_json::Value;

use crate::{search::read_response, view::escape};

const WIKI: &str = "https://en.wikipedia.org/w/api.php";
const DICTIONARY: &str = "https://www.dictionaryapi.com/api/v3/references/collegiate/json/";
const TIMEOUT: Duration = Duration::from_secs(2);

fn word(query: &str) -> bool {
    query.len() <= 48
        && query
            .split(['-', '\''])
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphabetic()))
}

fn topic(query: &str) -> bool {
    query.chars().count() <= 80
        && (1..=7).contains(&query.split_whitespace().count())
        && query.chars().any(char::is_alphabetic)
        && query
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '\'' | '’' | '-' | '.'))
}

fn wiki_url(query: &str) -> Option<Url> {
    let mut url = Url::parse(WIKI).ok()?;
    url.query_pairs_mut().extend_pairs([
        ("action", "query"),
        ("format", "json"),
        ("formatversion", "2"),
        ("generator", "search"),
        ("gsrsearch", query),
        ("gsrnamespace", "0"),
        ("gsrlimit", "5"),
        ("prop", "extracts|pageprops"),
        ("ppprop", "disambiguation"),
        ("exintro", "1"),
        ("explaintext", "1"),
        ("exchars", "800"),
        ("exlimit", "5"),
    ]);
    Some(url)
}

fn path_url(base: &str, segment: &str) -> Option<Url> {
    let mut url = Url::parse(base).ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(segment);
    Some(url)
}

fn dictionary_url(word: &str, key: &HeaderValue) -> Option<Url> {
    let mut url = path_url(DICTIONARY, word)?;
    url.query_pairs_mut().append_pair("key", key.to_str().ok()?);
    Some(url)
}

async fn fetch(client: &Client, url: Url) -> Option<Value> {
    let response = client.get(url).timeout(TIMEOUT).send().await.ok()?;
    let json = read_response(response).await.ok()?;
    serde_json::from_slice(&json).ok()
}

pub async fn render(
    client: &Client,
    query: &str,
    wikipedia: bool,
    dictionary_key: Option<&HeaderValue>,
) -> Option<String> {
    if let Some(key) = dictionary_key.filter(|_| word(query))
        && let Some(url) = dictionary_url(query, key)
        && let Some(body) = fetch(client, url).await
        && let Some(card) = dictionary_card(query, &body)
    {
        return Some(card);
    }
    if !wikipedia || !topic(query) {
        return None;
    }
    let body = fetch(client, wiki_url(query)?).await?;
    wikipedia_card(query, &body)
}

fn normalized(title: &str) -> String {
    title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn wikipedia_card(query: &str, body: &Value) -> Option<String> {
    let expected = normalized(query);
    let page = body
        .pointer("/query/pages")?
        .as_array()?
        .iter()
        .find(|page| {
            page.pointer("/pageprops/disambiguation").is_none()
                && page
                    .get("title")
                    .and_then(Value::as_str)
                    .is_some_and(|title| normalized(title) == expected)
        })?;
    let title = page.get("title")?.as_str()?;
    let excerpt = page.get("extract")?.as_str()?.trim();
    if excerpt.is_empty() || excerpt.chars().count() > 1_200 {
        return None;
    }
    let url = path_url("https://en.wikipedia.org/wiki/", &title.replace(' ', "_"))?;
    let paragraphs = excerpt
        .lines()
        .filter(|line| !line.trim().is_empty())
        .take(3)
        .fold(String::new(), |mut html, line| {
            let _ = write!(html, "<p>{}</p>", escape(line.trim()));
            html
        });
    Some(format!(
        r#"<section class="rich-card knowledge-card"><p class="rich-kicker">Wikipedia</p><h2>{}</h2>{paragraphs}<p class="rich-actions"><a href="{}" rel="noreferrer">Read the Wikipedia article</a><a href="https://creativecommons.org/licenses/by-sa/4.0/" rel="noreferrer">CC BY-SA 4.0</a></p></section>"#,
        escape(title),
        escape(url.as_str())
    ))
}

fn dictionary_card(query: &str, body: &Value) -> Option<String> {
    let mut entries = String::new();
    let mut count = 0;
    for item in body.as_array()?.iter().filter(|item| {
        item.pointer("/meta/id")
            .and_then(Value::as_str)
            .is_some_and(|id| {
                id.split(':')
                    .next()
                    .is_some_and(|headword| headword.eq_ignore_ascii_case(query))
            })
    }) {
        let Some(definitions) = item.get("shortdef").and_then(Value::as_array) else {
            continue;
        };
        let mut list = String::new();
        for definition in definitions
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty() && text.len() <= 600)
            .take(3)
        {
            let _ = write!(list, "<li>{}</li>", escape(definition));
        }
        if list.is_empty() {
            continue;
        }
        if let Some(kind) = item
            .get("fl")
            .and_then(Value::as_str)
            .filter(|kind| kind.len() <= 60)
        {
            let _ = write!(entries, "<h3>{}</h3>", escape(kind));
        }
        let _ = write!(entries, "<ol>{list}</ol>");
        count += 1;
        if count == 3 {
            break;
        }
    }
    if count == 0 {
        return None;
    }
    let url = path_url("https://www.merriam-webster.com/dictionary/", query)?;
    Some(format!(
        r#"<section class="rich-card knowledge-card"><p class="rich-kicker">Definition</p><h2>{}</h2>{entries}<p class="rich-actions"><a href="{}" rel="noreferrer">Source: Merriam-Webster’s Collegiate Dictionary</a></p></section>"#,
        escape(query),
        escape(url.as_str())
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn picks_exact_wikipedia_article_and_escapes_summary() {
        let data = json!({"query": {"pages": [
            {"title": "Ada Lovelace Day", "extract": "Wrong topic"},
            {"title": "Ada Lovelace", "extract": "A <historical> figure.\n\nSecond paragraph."},
            {"title": "Mercury", "extract": "Ambiguous topic", "pageprops": {"disambiguation": ""}}
        ]}});
        let html = wikipedia_card("ada  lovelace", &data).unwrap();
        assert!(html.contains("A &lt;historical&gt; figure."));
        assert!(html.contains("https://en.wikipedia.org/wiki/Ada_Lovelace"));
        assert!(!html.contains("Wrong topic"));
        assert!(wikipedia_card("Mercury", &data).is_none());
        assert!(wikipedia_card("not a match", &data).is_none());
        assert!(topic("Ada Lovelace") && !topic("name@example.test"));
    }

    #[test]
    fn definitions_match_headwords_not_spellcheck_and_hide_keys() {
        let data = json!([
            {"meta":{"id":"test:1"},"fl":"noun","shortdef":["a <trial>"]},
            {"meta":{"id":"test:2"},"fl":"verb","shortdef":["to examine"]},
            {"meta":{"id":"testing"},"shortdef":["unrelated"]}
        ]);
        let html = dictionary_card("test", &data).unwrap();
        assert!(html.contains("a &lt;trial&gt;") && html.contains("to examine"));
        assert!(!html.contains("unrelated"));
        assert!(dictionary_card("test", &json!(["tests", "testy"])).is_none());
        let url = dictionary_url("test", &HeaderValue::from_static("fixture-key&private")).unwrap();
        assert_eq!(url.path(), "/api/v3/references/collegiate/json/test");
        assert_eq!(url.query(), Some("key=fixture-key%26private"));
        assert!(!html.contains("fixture-key"));
        assert!(word("self-aware") && word("don't"));
        assert!(
            ["one word", "test/path", "word42", "", "'leading"]
                .iter()
                .all(|query| !word(query))
        );
    }
}
