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
                    for lower in c.to_lowercase() {
                        word.push(lower);
                    }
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
        .to_lowercase()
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

    /// How well a font matches, or `None` if it doesn't. Every token has to match.
    pub fn score(&self, terms: &SearchTerms) -> Option<u32> {
        let mut total = 0;
        for token in &self.tokens {
            match terms.score(token, self.exact_mode) {
                0 => return None,
                score => total += score,
            }
        }
        Some(total)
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
    compiled.score(&SearchTerms::of(card))
}

/// Lowercase texts a font can be found by, prepared once instead of for every keystroke.
#[derive(Debug, Clone)]
pub struct SearchTerms {
    name: String,
    slug: String,
    foundry: String,
    designer: String,
    notes: String,
    /// Name, slug and the single words of all texts above.
    words: Vec<String>,
    tags: Vec<String>,
}

impl SearchTerms {
    pub fn of(card: &FontCardItem) -> Self {
        let normalize =
            |text: &Option<String>| text.as_deref().map(normalize_phrase).unwrap_or_default();
        let name = normalize_phrase(&card.name);
        let slug = card.slug.to_lowercase();
        let (foundry, designer) = (normalize(&card.foundry), normalize(&card.designer));

        let mut words = vec![name.clone(), slug.clone()];
        for text in [&name, &slug, &designer, &foundry] {
            words.extend(
                text.split(|c: char| !c.is_alphanumeric())
                    .filter(|word| !word.is_empty())
                    .map(str::to_owned),
            );
        }
        // The user's notes: words of them are found, but without the typos of long texts.
        let notes = normalize(&card.notes);
        words.sort_unstable();
        words.dedup();

        let mut tags: Vec<String> = card.tags.iter().map(|t| t.to_lowercase()).collect();
        if card.is_variable && !tags.iter().any(|t| t == "variable") {
            tags.push("variable".to_string());
        }

        Self {
            name,
            slug,
            foundry,
            designer,
            notes,
            words,
            tags,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn score(&self, token: &QueryToken, exact_mode: bool) -> u32 {
        match token {
            QueryToken::Phrase(phrase) => self.score_phrase(phrase),
            QueryToken::Word(word) => self.score_word(word, exact_mode),
        }
    }

    fn score_phrase(&self, phrase: &str) -> u32 {
        // Tags are compared whole so `"sans-serif"` never falsely matches `"serif"`.
        let has_tag = |tag: &str| self.tags.iter().any(|t| t == tag);
        if self.name == phrase {
            120
        } else if self.name.contains(phrase) {
            100
        } else if self.foundry.contains(phrase) || self.designer.contains(phrase) {
            85
        } else if has_tag(phrase) || tag_alias(phrase).is_some_and(has_tag) {
            90
        } else if self.notes.contains(phrase) {
            40
        } else {
            0
        }
    }

    fn score_word(&self, word: &str, exact_mode: bool) -> u32 {
        let fuzzy = !exact_mode;
        let by_word = self
            .words
            .iter()
            .map(|term| score_token_against_term(word, term, true, fuzzy));
        let by_tag = std::iter::once(word)
            .chain(tag_alias(word))
            .flat_map(|wanted| {
                self.tags
                    .iter()
                    .map(move |tag| score_token_against_term(wanted, tag, false, fuzzy))
            });
        let best = by_word.chain(by_tag).max().unwrap_or(0);
        if best < 40 && word.chars().count() >= 3 && self.notes.contains(word) {
            return 40;
        }
        if best == 0
            && fuzzy
            && word.chars().count() >= 3
            && (is_subsequence(word, &self.name) || is_subsequence(word, &self.slug))
        {
            return 20;
        }
        best
    }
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
    let token_chars = token.chars().count();
    if allow_substring && token_chars >= 3 && term.contains(token) {
        return 55;
    }
    if !allow_fuzzy {
        return 0;
    }
    let max_dist = if token_chars >= 7 {
        2
    } else if token_chars >= 4 {
        1
    } else {
        0
    };
    let term_chars = term.chars().count();
    if max_dist > 0 && token_chars.abs_diff(term_chars) <= max_dist {
        let dist = typos(token, term);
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

/// Number of typos (wrong, missing, extra or swapped characters) between two words.
fn typos(a: &str, b: &str) -> usize {
    if a.is_ascii() && b.is_ascii() {
        return edit_distance(a.as_bytes(), b.as_bytes());
    }
    let chars = |s: &str| s.chars().collect::<Vec<_>>();
    edit_distance(&chars(a), &chars(b))
}

/// Optimal string alignment (restricted Damerau-Levenshtein) distance with three rolling
/// rows, which live on the stack for words of usual length.
fn edit_distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    const ON_STACK: usize = 32;
    let width = b.len() + 1;
    let mut stack = [0usize; 3 * ON_STACK];
    let mut heap;
    let rows = if width <= ON_STACK {
        &mut stack[..3 * width]
    } else {
        heap = vec![0usize; 3 * width];
        &mut heap[..]
    };
    let (mut before_last, rest) = rows.split_at_mut(width);
    let (mut last, mut row) = rest.split_at_mut(width);
    for (j, slot) in last.iter_mut().enumerate() {
        *slot = j;
    }
    for i in 1..=a.len() {
        row[0] = i;
        for j in 1..width {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut value = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                value = value.min(before_last[j - 2] + 1);
            }
            row[j] = value;
        }
        (before_last, last, row) = (last, row, before_last);
    }
    last[b.len()]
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
            local_face_index: 0,
            online_preview_url: None,
            primary_offer: None,
            alternative_sources: Vec::new(),
            source_name: "Google Fonts".into(),
            source_url: None,
            notes: None,
            source_view: NavView::BrowseOnline,
            system_origin: None,
            is_movable: false,
            popularity_score: None,
            date_added: None,
            updated_at: 0,
            scripts: Default::default(),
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

    #[test]
    fn counts_typos() {
        for (a, b, expected) in [
            ("", "", 0),
            ("abc", "", 3),
            ("", "abc", 3),
            ("serif", "serif", 0),
            ("seirf", "serif", 1),
            ("fntdiner", "fontdiner", 1),
            ("kitten", "sitting", 3),
            ("grün", "grun", 1),
        ] {
            assert_eq!(typos(a, b), expected, "{a} {b}");
        }
        let long = "x".repeat(80);
        assert_eq!(typos(&long, &format!("{long}y")), 1);
    }
}
