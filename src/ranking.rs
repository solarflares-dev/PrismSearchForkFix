use std::collections::HashMap;

use super::{ResultItem, positive_words, words};

const MAX_TERMS: usize = 24;

fn add_field(
    tokens: impl IntoIterator<Item = impl AsRef<str>>,
    terms: &HashMap<&str, usize>,
    weight: f64,
    typical_length: f64,
    scores: &mut [f64; MAX_TERMS],
) {
    let mut occurrences = [0_u32; MAX_TERMS];
    let mut length = 0.0;
    for token in tokens {
        length += 1.0;
        if let Some(&index) = terms.get(token.as_ref()) {
            occurrences[index] = occurrences[index].saturating_add(1);
        }
    }
    let normalization = 1.2 * 0.75_f64.mul_add(length / typical_length, 0.25);
    for (score, frequency) in scores.iter_mut().zip(occurrences).take(terms.len()) {
        let frequency = f64::from(if terms.len() == 1 {
            frequency.min(1)
        } else {
            frequency
        });
        *score += weight * frequency / (normalization + frequency);
    }
}

fn homepage_matches(url: &reqwest::Url, term: &str) -> bool {
    let Some(host) = url.domain() else {
        return false;
    };
    let host = host.strip_prefix("www.").unwrap_or(host);
    // shortcut: use common single-label suffixes until public-suffix data is available.
    url.path() == "/"
        && url.query().is_none()
        && url.port().is_none()
        && host
            .split_once('.')
            .is_some_and(|(label, suffix)| label == term && matches!(suffix, "com" | "org" | "net"))
}

fn identifier_tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '.' | '-' | '_' | '+'))
        .map(|word| word.trim_matches(['.', '-', '_']))
        .filter(|word| !word.is_empty())
}

fn query_identifiers<'a>(words: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut identifiers: Vec<&str> = Vec::new();
    for token in words.flat_map(identifier_tokens) {
        if (token.contains('_')
            || (token.bytes().any(|byte| byte.is_ascii_digit())
                && (token.contains(['.', '-', '+'])
                    || token.bytes().any(|byte| byte.is_ascii_alphabetic()))))
            && !identifiers
                .iter()
                .any(|word| word.eq_ignore_ascii_case(token))
        {
            identifiers.push(token);
            if identifiers.len() == MAX_TERMS {
                break;
            }
        }
    }
    identifiers
}

fn dotted_version(token: &str) -> Option<&str> {
    let digits = token.strip_prefix(['v', 'V']).unwrap_or(token);
    (digits.contains('.')
        && digits
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())))
    .then_some(digits)
}

fn exact_identifier_bonus(item: &ResultItem, identifiers: &[&str]) -> f64 {
    if identifiers.is_empty() {
        return 0.0;
    }
    let fields = [item.hit.title.as_str(), &item.hit.snippet, item.key.path()];
    let score: f64 = identifiers
        .iter()
        .map(|identifier| {
            let version = dotted_version(identifier);
            fields
                .into_iter()
                .flat_map(identifier_tokens)
                .fold(0.0_f64, |best, token| {
                    best.max(if token.eq_ignore_ascii_case(identifier) {
                        0.30
                    } else if version.is_some() && version == dotted_version(token) {
                        0.20
                    } else {
                        0.0
                    })
                })
        })
        .sum();
    score / f64::from(u32::try_from(identifiers.len()).unwrap_or(1))
}

fn nearby_cues(tokens: &[String], terms: &HashMap<&str, usize>, idf: &[f64], cluster: bool) -> f64 {
    let mut pair: f64 = 0.0;
    let mut triple: f64 = 0.0;
    for (position, token) in tokens.iter().enumerate() {
        let Some(&left) = terms.get(token.as_str()) else {
            continue;
        };
        let nearby = &tokens[position + 1..(position + 6).min(tokens.len())];
        for (offset, (token, proximity)) in nearby.iter().zip([1.0, 1.0, 0.8, 0.6, 0.4]).enumerate()
        {
            if let Some(&right) = terms.get(token.as_str()).filter(|&&right| right != left) {
                let rarity = idf[left].min(idf[right]);
                pair = pair.max(proximity * rarity);
                if cluster {
                    for &third in nearby[offset + 1..]
                        .iter()
                        .filter_map(|token| terms.get(token.as_str()))
                    {
                        if third != left && third != right {
                            triple = triple.max(rarity.min(idf[third]));
                        }
                    }
                }
            }
        }
    }
    0.45_f64.mul_add(pair, 0.15 * triple)
}

pub(super) fn rank(items: &mut [ResultItem], query: &str) {
    let query_words = positive_words(query);
    let phrase: Vec<_> = query_words.clone().flat_map(words).take(32).collect();
    let navigation = match phrase.as_slice() {
        [term]
            if query.trim().eq_ignore_ascii_case(term)
                && !matches!(term.as_str(), "dictionary" | "news" | "time" | "weather") =>
        {
            Some(term)
        }
        _ => None,
    };
    let mut terms = HashMap::new();
    for term in phrase.iter().map(String::as_str) {
        if !matches!(
            term,
            "a" | "an" | "and" | "for" | "in" | "is" | "of" | "on" | "or" | "the" | "to" | "with"
        ) {
            let index = terms.len();
            terms.entry(term).or_insert(index);
        }
        if terms.len() == MAX_TERMS {
            break;
        }
    }
    if terms.is_empty() {
        items.sort_by(|left, right| right.score.total_cmp(&left.score));
        return;
    }
    let identifiers = query_identifiers(query_words);
    let mut frequencies = [0.0; MAX_TERMS];
    let documents: Vec<_> = items
        .iter()
        .map(|item| {
            let mut scores = [0.0; MAX_TERMS];
            let title = words(&item.hit.title).collect::<Vec<_>>();
            let snippet = words(&item.hit.snippet).collect::<Vec<_>>();
            add_field(&title, &terms, 0.70, 8.0, &mut scores);
            add_field(&snippet, &terms, 0.20, 30.0, &mut scores);
            let covers_terms =
                terms.len() >= 3 && scores[..terms.len()].iter().all(|&score| score > 0.0);
            add_field(
                words(item.key.host_str().unwrap_or_default()),
                &terms,
                0.05,
                4.0,
                &mut scores,
            );
            add_field(words(item.key.path()), &terms, 0.05, 6.0, &mut scores);
            for (frequency, score) in frequencies.iter_mut().zip(scores).take(terms.len()) {
                if score > 0.0 {
                    *frequency += 1.0;
                }
            }
            let phrase_match =
                phrase.len() > 1 && title.windows(phrase.len()).any(|window| window == phrase);
            let bonus = if navigation.is_some_and(|term| {
                title.first() == Some(term) && homepage_matches(&item.key, term)
            }) {
                0.30
            } else if title == phrase {
                0.12
            } else if phrase_match {
                0.08
            } else if covers_terms {
                0.07
            } else {
                0.0
            };
            (scores, bonus, title, snippet)
        })
        .collect();
    let total = f64::from(u32::try_from(items.len()).unwrap_or(u32::MAX));
    let idf = frequencies.map(|frequency| {
        if frequency > 0.0 {
            ((total - frequency + 0.5) / (frequency + 0.5)).ln_1p()
        } else {
            0.0
        }
    });
    let idf = &idf[..terms.len()];
    let total_idf: f64 = idf.iter().sum();
    let normalization = if total_idf > 0.0 { total_idf } else { 1.0 };
    for (item, (scores, bonus, title, snippet)) in items.iter_mut().zip(documents) {
        let lexical: f64 = scores
            .into_iter()
            .zip(idf)
            .map(|(score, idf)| score * idf)
            .sum();
        let cluster = identifiers.is_empty() && terms.len() >= 3;
        let proximity = nearby_cues(&title, &terms, idf, cluster)
            .max(nearby_cues(&snippet, &terms, idf, cluster));
        item.relevance = normalization.recip().mul_add(
            proximity,
            (0.4 / normalization)
                .mul_add(lexical, bonus + exact_identifier_bonus(item, &identifiers)),
        );
    }
    let score = |item: &ResultItem| item.relevance + 0.12 * item.score / (item.score + 0.1);
    items.sort_by(|left, right| score(right).total_cmp(&score(left)));
}

#[cfg(all(test, prism_local_tests))]
mod tests {
    include!("../tests/rust/ranking.rs");
}
