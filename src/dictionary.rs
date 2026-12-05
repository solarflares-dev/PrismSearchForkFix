use std::time::Duration;

use reqwest::{Client, Url};
use serde::Deserialize;

use crate::{search::read_bounded_response, view::escape};

const ENDPOINT: &str = "https://api.dictionaryapi.dev/api/v2/entries/en/";

fn lookup_word(query: &str) -> Option<String> {
    let word = query.trim();
    (!word.is_empty() && word.chars().count() <= 48 && word.chars().all(char::is_alphabetic))
        .then(|| word.to_lowercase())
}

pub async fn render(client: &Client, query: &str) -> Option<String> {
    let word = lookup_word(query)?;
    let url = Url::parse(ENDPOINT).ok()?.join(&word).ok()?;
    let response = client
        .get(url)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .ok()?;
    let body = read_bounded_response(response, 128 * 1024).await.ok()?;
    format_card(&word, &body)
}

#[derive(Deserialize)]
struct Entry {
    word: String,
    meanings: Vec<Meaning>,
}

#[derive(Deserialize)]
struct Meaning {
    #[serde(rename = "partOfSpeech")]
    part_of_speech: String,
    definitions: Vec<Definition>,
}

#[derive(Deserialize)]
struct Definition {
    definition: String,
}

fn format_card(word: &str, body: &[u8]) -> Option<String> {
    let entries: Vec<Entry> = serde_json::from_slice(body).ok()?;
    let (part, definition) = entries
        .iter()
        .filter(|entry| entry.word.to_lowercase() == word)
        .flat_map(|entry| &entry.meanings)
        .flat_map(|meaning| {
            meaning
                .definitions
                .iter()
                .map(|sense| (meaning.part_of_speech.trim(), sense.definition.trim()))
        })
        .find(|(part, text)| {
            !part.is_empty()
                && part.chars().count() <= 30
                && !text.is_empty()
                && text.chars().count() <= 400
        })?;
    let source = Url::parse("https://en.wiktionary.org/wiki/")
        .ok()?
        .join(word)
        .ok()?;
    Some(format!(
        r#"<section class="rich-card dictionary-card"><p class="rich-kicker">Dictionary</p><h2>{}</h2><p class="rich-kicker">{}</p><p>{}</p><p class="rich-actions"><a href="{}" rel="noreferrer">Wiktionary</a><a href="https://dictionaryapi.dev/" rel="noreferrer">Free Dictionary API</a><a href="https://creativecommons.org/licenses/by-sa/3.0/" rel="noreferrer">CC BY-SA 3.0</a></p></section>"#,
        escape(word),
        escape(part),
        escape(definition),
        escape(source.as_str())
    ))
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/dictionary.rs");
}
