use std::collections::HashMap;

use super::{ResultItem, words};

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
        let frequency = f64::from(frequency);
        *score += weight * frequency / (normalization + frequency);
    }
}

pub(super) fn rank(items: &mut [ResultItem], query: &str) {
    let phrase: Vec<_> = query
        .split_whitespace()
        .filter(|word| !word.starts_with('-') && !word.contains(':'))
        .flat_map(words)
        .take(32)
        .collect();
    let mut terms = Vec::new();
    for term in &phrase {
        if !matches!(
            term.as_str(),
            "a" | "an" | "and" | "for" | "in" | "is" | "of" | "on" | "or" | "the" | "to" | "with"
        ) && !terms.contains(term)
        {
            terms.push(term.clone());
        }
        if terms.len() == MAX_TERMS {
            break;
        }
    }
    if terms.is_empty() {
        items.sort_by(|left, right| right.score.total_cmp(&left.score));
        return;
    }
    let terms: HashMap<_, _> = terms
        .iter()
        .enumerate()
        .map(|(i, term)| (term.as_str(), i))
        .collect();
    let mut frequencies = [0.0; MAX_TERMS];
    let documents: Vec<_> = items
        .iter()
        .map(|item| {
            let mut scores = [0.0; MAX_TERMS];
            let title: Vec<_> = words(&item.hit.title).collect();
            add_field(&title, &terms, 0.70, 8.0, &mut scores);
            add_field(words(&item.hit.snippet), &terms, 0.20, 30.0, &mut scores);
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
            let bonus = if phrase_match {
                if title.len() == phrase.len() {
                    0.12
                } else {
                    0.08
                }
            } else {
                0.0
            };
            (scores, bonus)
        })
        .collect();
    let total = f64::from(u32::try_from(items.len()).unwrap_or(u32::MAX));
    let idf = frequencies.map(|frequency| ((total - frequency + 0.5) / (frequency + 0.5)).ln_1p());
    let idf = &idf[..terms.len()];
    let total_idf: f64 = idf.iter().sum();
    for (item, (scores, bonus)) in items.iter_mut().zip(documents) {
        let lexical: f64 = scores
            .into_iter()
            .zip(idf)
            .map(|(score, idf)| score * idf)
            .sum();
        item.relevance = (0.4 / total_idf).mul_add(lexical, bonus);
    }
    items.sort_by(|left, right| {
        let score = |item: &ResultItem| item.relevance + 0.12 * item.score / (item.score + 0.1);
        score(right).total_cmp(&score(left))
    });
}

#[cfg(test)]
mod tests {
    use super::super::{Category, Hit, Provider, merge};
    use reqwest::Url;

    fn hit(url: &str, title: &str, snippet: &str) -> Result<Hit, Box<dyn std::error::Error>> {
        Ok(Hit {
            url: Url::parse(url)?,
            title: title.into(),
            snippet: snippet.into(),
            preview: None,
        })
    }

    #[test]
    fn specific_phrase_beats_generic_agreement() -> Result<(), Box<dyn std::error::Error>> {
        let generic = || {
            hit(
                "https://example.com/generic",
                "Guide to roses",
                "roses roses roses",
            )
        };
        let specific = hit("https://example.org/specific", "The care of blue roses", "")?;
        let results = merge(
            [
                (Provider::Bing, Ok(vec![generic()?, specific])),
                (Provider::Yahoo, Ok(vec![generic()?])),
                (Provider::Startpage, Ok(vec![generic()?])),
            ],
            1,
            "the care of blue roses",
            Category::Web,
        );
        assert_eq!(results.items[0].hit.title, "The care of blue roses");
        Ok(())
    }

    #[test]
    fn rare_terms_and_ties_follow_candidate_set() -> Result<(), Box<dyn std::error::Error>> {
        let results = merge(
            [(
                Provider::Bing,
                Ok(vec![
                    hit("https://example.com/a", "roses", "")?,
                    hit("https://example.com/b", "red", "")?,
                    hit("https://example.com/c", "roses", "")?,
                    hit("https://example.com/d", "roses", "")?,
                ]),
            )],
            4,
            "red roses",
            Category::Web,
        );
        assert_eq!(results.items[0].hit.title, "red");
        let tied = merge(
            [
                (
                    Provider::Bing,
                    Ok(vec![hit("https://example.com/a", "Same", "")?]),
                ),
                (
                    Provider::Yahoo,
                    Ok(vec![hit("https://example.com/b", "Same", "")?]),
                ),
            ],
            2,
            "same",
            Category::Web,
        );
        assert_eq!(tied.items[0].key.path(), "/a");
        Ok(())
    }

    #[test]
    fn agreement_and_stable_ties_survive_duplicates() -> Result<(), Box<dyn std::error::Error>> {
        let first = || hit("https://example.com/a", "Blue roses", "");
        let second = || hit("https://example.com/b", "Blue roses", "");
        let results = merge(
            [
                (Provider::Bing, Ok(vec![first()?, second()?, first()?])),
                (Provider::Yahoo, Ok(vec![second()?])),
            ],
            3,
            "blue roses",
            Category::Web,
        );
        assert_eq!(results.items.len(), 2);
        assert_eq!(results.items[0].key.path(), "/b");
        assert_eq!(results.items[1].sources.len(), 1);
        let ties = merge(
            [(Provider::Bing, Ok(vec![first()?, first()?]))],
            2,
            "the and site:example.com -blue",
            Category::Web,
        );
        assert_eq!(ties.items.len(), 1);
        assert_eq!(ties.items[0].relevance, 0.0);
        Ok(())
    }
}
