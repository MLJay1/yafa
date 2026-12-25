use crate::state::FontCardItem;

#[derive(Debug, PartialEq, Eq)]
enum QueryToken {
    /// Strict exact phrase inside `"..."` (e.g. `"Proxima Nova"`).
    Phrase(String),
    /// Unquoted whitespace-delimited token (fuzzy unless `exact_mode == true`).
    Word(String),
}

/// Parses a search query into quoted exact phrases and unquoted tokens.
fn parse_query_tokens(query: &str) -> Vec<QueryToken> {
    let mut tokens = Vec::new();
    let mut chars = query.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next(); // consume opening quote
            let mut phrase = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                phrase.push(c);
            }
            let norm = normalize_phrase(&phrase);
            if !norm.is_empty() {
                tokens.push(QueryToken::Phrase(norm));
            }
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == '"' {
                    break;
                }
                chars.next();
                if c.is_alphanumeric() || c == '-' {
                    word.push(c.to_ascii_lowercase());
                }
            }
            let trimmed = word.trim_matches('-');
            if !trimmed.is_empty() {
                tokens.push(QueryToken::Word(trimmed.to_string()));
            }
        }
    }

    tokens
}

fn normalize_phrase(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Pre-parsed query reused across all cards in a single filter pass so tokenization
/// happens once per keystroke instead of once per font card.
#[derive(Debug)]
pub struct CompiledQuery {
    tokens: Vec<QueryToken>,
    exact_mode: bool,
}

impl CompiledQuery {
    pub fn parse(query: &str, exact_mode: bool) -> Self {
        Self {
            tokens: parse_query_tokens(query),
            exact_mode,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    pub fn score_card(&self, card: &FontCardItem) -> Option<u32> {
        score_card_tokens(card, &self.tokens, self.exact_mode)
    }
}

/// Scores a font card against a multi-token search query covering family name,
/// slug, foundry, designer, and canonical/provider tags.
///
/// - Quoted phrases (`"Proxima Nova"`) always require an exact case-insensitive substring/tag match.
/// - When `exact_mode` is `true`, unquoted tokens also require exact/substring/tag matching (no fuzzy typos).
/// - When `exact_mode` is `false`, unquoted tokens allow Damerau-Levenshtein typo tolerance.
pub fn score_card(card: &FontCardItem, query: &str, exact_mode: bool) -> Option<u32> {
    let compiled = CompiledQuery::parse(query, exact_mode);
    compiled.score_card(card)
}

fn score_card_tokens(card: &FontCardItem, tokens: &[QueryToken], exact_mode: bool) -> Option<u32> {
    if tokens.is_empty() {
        return Some(0);
    }

    let name_lower = normalize_phrase(&card.name);
    let foundry_lower = card
        .foundry
        .as_deref()
        .map(normalize_phrase)
        .unwrap_or_default();
    let designer_lower = card
        .designer
        .as_deref()
        .map(normalize_phrase)
        .unwrap_or_default();

    let mut name_terms: Vec<String> = Vec::new();
    name_terms.push(name_lower.clone());
    for word in name_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        name_terms.push(word.to_string());
    }
    name_terms.push(card.slug.to_ascii_lowercase());
    for part in card.slug.split('-').filter(|p| !p.is_empty()) {
        name_terms.push(part.to_string());
    }
    for source in [&designer_lower, &foundry_lower] {
        for w in source
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            name_terms.push(w.to_string());
        }
    }

    // Keep tags whole so `"sans-serif"` never falsely matches `"serif"`.
    let tag_terms: Vec<String> = card.tags.iter().map(|t| t.to_ascii_lowercase()).collect();

    let mut total_score = 0u32;
    for token in tokens {
        let best = match token {
            QueryToken::Phrase(phrase) => {
                if name_lower == *phrase {
                    120
                } else if name_lower.contains(phrase) {
                    100
                } else if foundry_lower.contains(phrase) || designer_lower.contains(phrase) {
                    85
                } else if tag_terms.iter().any(|t| t == phrase)
                    || tag_alias(phrase).is_some_and(|a| tag_terms.iter().any(|t| t == a))
                {
                    90
                } else {
                    0
                }
            }
            QueryToken::Word(word) => {
                let mut best_word = 0u32;
                let alias = tag_alias(word);

                for term in &name_terms {
                    let s = score_token_against_term(word, term, true, !exact_mode);
                    if s > best_word {
                        best_word = s;
                    }
                }

                for tag in &tag_terms {
                    let s = score_token_against_term(word, tag, false, !exact_mode);
                    if s > best_word {
                        best_word = s;
                    }
                    if let Some(a) = alias {
                        let sa = score_token_against_term(a, tag, false, !exact_mode);
                        if sa > best_word {
                            best_word = sa;
                        }
                    }
                }

                if !exact_mode
                    && best_word == 0
                    && word.len() >= 3
                    && (is_subsequence(word, &name_lower) || is_subsequence(word, &card.slug))
                {
                    best_word = 20;
                }

                best_word
            }
        };

        if best == 0 {
            return None;
        }
        total_score += best;
    }

    Some(total_score)
}

fn tag_alias(token: &str) -> Option<&'static str> {
    match token {
        "sans" => Some("sans-serif"),
        "mono" => Some("monospace"),
        "scifi" => Some("sci-fi"),
        "hand" => Some("handwriting"),
        "var" => Some("variable"),
        "grotesk" | "grotesque" => Some("sans-serif"),
        _ => None,
    }
}

fn score_token_against_term(
    token: &str,
    term: &str,
    allow_substring: bool,
    allow_fuzzy: bool,
) -> u32 {
    if token == term {
        return 100;
    }
    if term.starts_with(token) {
        return 75;
    }
    if allow_substring && token.len() >= 3 && term.contains(token) {
        return 55;
    }
    if !allow_fuzzy {
        return 0;
    }
    let max_dist = if token.len() >= 7 {
        2
    } else if token.len() >= 4 {
        1
    } else {
        0
    };
    if max_dist > 0 && token.len().abs_diff(term.len()) <= max_dist {
        let dist = damerau_levenshtein(token, term);
        if dist <= max_dist {
            return if dist == 1 { 42 } else { 30 };
        }
    }
    0
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut n = needle.chars();
    let mut current = n.next();
    for ch in haystack.chars() {
        if current == Some(ch) {
            current = n.next();
            if current.is_none() {
                return true;
            }
        }
    }
    false
}

/// Optimal string alignment (restricted Damerau-Levenshtein) edit distance using
/// three flat rolling rows (stack-allocated for terms <= 63 chars, zero heap allocs
/// on the hot search path).
fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let m = a.len();
    let n = b.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }

    if n < 64 {
        let mut prev2 = [0usize; 64];
        let mut prev1 = [0usize; 64];
        let mut curr = [0usize; 64];
        for (j, slot) in prev1.iter_mut().enumerate().take(n + 1) {
            *slot = j;
        }
        for i in 1..=m {
            curr[0] = i;
            for j in 1..=n {
                let cost = usize::from(a[i - 1] != b[j - 1]);
                let mut val = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    val = val.min(prev2[j - 2] + 1);
                }
                curr[j] = val;
            }
            prev2[..=n].copy_from_slice(&prev1[..=n]);
            prev1[..=n].copy_from_slice(&curr[..=n]);
        }
        return prev1[n];
    }

    let mut prev2 = vec![0usize; n + 1];
    let mut prev1: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
        }
        std::mem::swap(&mut prev2, &mut prev1);
        std::mem::swap(&mut prev1, &mut curr);
    }
    prev1[n]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use yafa_core::LicenseKind;
    use yafa_sources::LocalStatus;

    use super::*;
    use crate::state::NavView;

    fn card(name: &str, slug: &str, tags: &[&str]) -> FontCardItem {
        FontCardItem {
            id: format!("online:{slug}"),
            slug: slug.into(),
            name: name.into(),
            designer: None,
            foundry: Some("Test Foundry".into()),
            license: LicenseKind::Ofl,
            is_variable: false,
            axes: Vec::new(),
            style_count: 1,
            tags: tags
                .iter()
                .map(|s| (*s).to_string())
                .collect::<BTreeSet<_>>(),
            local_status: LocalStatus::NotInstalled,
            is_favorite: false,
            local_preview_path: None,
            online_preview_url: None,
            primary_offer: None,
            alternative_sources: Vec::new(),
            source_name: "Google Fonts".into(),
            source_url: None,
            source_view: NavView::BrowseOnline,
            system_origin: None,
            popularity_score: None,
            date_added: None,
            updated_at: 0,
        }
    }

    #[test]
    fn matches_name_plus_tag_fuzzy_and_exact_quoted_phrases() {
        let nova_serif = card("Bona Nova", "bona-nova", &["serif", "editorial"]);
        let nova_sans = card("Nova Sans", "nova-sans", &["sans-serif"]);
        let proxima = card("Proxima Nova", "proxima-nova", &["sans-serif", "modern"]);
        let reversed = card("Nova Proxima", "nova-proxima", &["sans-serif"]);
        let swanky = card(
            "Fontdiner Swanky",
            "fontdiner-swanky",
            &["display", "friendly"],
        );

        // Fuzzy mode: tag + typos work, sans-serif doesn't falsely match serif.
        assert!(score_card(&nova_serif, "nova serif", false).is_some());
        assert!(score_card(&nova_sans, "nova serif", false).is_none());
        assert!(score_card(&nova_sans, "nova sans", false).is_some());
        assert!(score_card(&nova_serif, "nova seirf", false).is_some());
        assert!(score_card(&swanky, "fntdiner", false).is_some());
        assert!(score_card(&swanky, "zzzzz", false).is_none());

        // Exact mode rejects typos.
        assert!(score_card(&swanky, "fntdiner", true).is_none());
        assert!(score_card(&nova_serif, "nova seirf", true).is_none());
        assert!(score_card(&nova_serif, "nova serif", true).is_some());

        // Quoted phrases require exact word order even in fuzzy mode.
        assert!(score_card(&proxima, "\"Proxima Nova\"", false).is_some());
        assert!(score_card(&reversed, "\"Proxima Nova\"", false).is_none());
        assert!(score_card(&proxima, "\"Prxima Nova\"", false).is_none());
        assert!(score_card(&nova_serif, "\"nova\" serif", false).is_some());
        assert!(score_card(&nova_sans, "\"nova\" serif", false).is_none());
    }
}
