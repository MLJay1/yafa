//! License classification from free text and SPDX identifiers.
//!
//! The result feeds the "commercial-safe" filter, so every ambiguous case must resolve to
//! [`LicenseKind::Unknown`] or [`LicenseKind::PersonalOnly`], never to a permissive kind.

use crate::model::LicenseKind;

/// Phrases that forbid commercial use outright, even next to the name of an open license.
const RESTRICTED: &[&str] = &[
    "personal use only",
    "only for personal use",
    "personal non commercial",
    "non commercial use only",
    "noncommercial use only",
    "not for commercial",
    "not licensed for commercial",
    "not free for commercial",
    "no commercial use",
    "commercial use is prohibited",
    "commercial use prohibited",
    "commercial use is not",
    "commercial use not",
    "commercial use is forbidden",
    "commercial use requires",
    "cc by nc",
    "creativecommons.org/licenses/by nc",
    "attribution noncommercial",
    "attribution non commercial",
];

/// Phrases that point at personal use without being conclusive on their own.
const PERSONAL_HINTS: &[&str] = &[
    "for personal use",
    "non commercial",
    "noncommercial",
    "demo version",
];

/// Phrases that explicitly grant commercial use.
const COMMERCIAL_GRANTS: &[&str] = &[
    "free for commercial",
    "free for both personal and commercial",
    "free for personal and commercial",
    "free for private and commercial",
    "free for any commercial",
    "commercial use is allowed",
    "commercial use allowed",
    "commercial use is permitted",
    "commercial use permitted",
    "commercial use is free",
    "used for commercial",
    "used commercially",
    "personal and commercial use",
    "commercial and personal use",
];

/// Words that make a sentence about commercial use conditional or negative.
const QUALIFIERS: &[&str] = &[
    "no",
    "not",
    "non",
    "never",
    "without",
    "cannot",
    "can't",
    "don't",
    "mustn't",
    "unless",
    "except",
    "excluding",
    "only",
    "prohibited",
    "forbidden",
    "restricted",
    "require",
    "requires",
    "required",
    "purchase",
    "buy",
    "paid",
    "pay",
    "payment",
    "fee",
    "contact",
];

/// Whether `url` leads to the text of a license. Many fonts name only that instead of a website.
pub fn is_license_page(url: &str) -> bool {
    const NAMES: [&str; 8] = [
        "ofl", "license", "licence", "licenses", "licences", "copying", "copyleft", "eula",
    ];
    let url = url.trim().to_lowercase();
    let address = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    let (address, query) = address.split_once(['?', '#']).unwrap_or((address, ""));
    let (host, path) = address.split_once('/').unwrap_or((address, ""));
    let host = host.trim_start_matches("www.");
    if matches!(host, "openfontlicense.org" | "creativecommons.org") || query.contains("id=ofl") {
        return true;
    }
    let mut parts = path.split('/').filter(|part| !part.is_empty()).rev();
    let last = parts.next().unwrap_or_default();
    let stem = last.split_once('.').map_or(last, |(stem, _)| stem);
    // Google keeps fonts in a folder called `ofl`.
    NAMES.contains(&stem) || parts.any(|part| part != "ofl" && NAMES.contains(&part))
}

impl LicenseKind {
    /// Best-effort classification from license file contents or OpenType name strings.
    pub fn infer_from_text(text: &str) -> Self {
        let lower = text.to_lowercase().replace(['’', '‘'], "'");
        let flat = lower
            .split(|c: char| c.is_whitespace() || matches!(c, '-' | '‐' | '‑' | '–'))
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let has = |needle: &str| flat.contains(needle);
        let has_word = |word: &str| {
            flat.split(|c: char| !c.is_alphanumeric())
                .any(|w| w == word)
        };

        if RESTRICTED.iter().any(|p| has(p)) {
            return Self::PersonalOnly;
        }

        if has("open font license")
            || has("openfontlicense")
            || has("scripts.sil.org/ofl")
            || has_word("ofl")
        {
            return Self::Ofl;
        }
        if has("apache license") || has("apache 2") {
            return Self::Apache;
        }
        if has("mit license") || has("permission is hereby granted, free of charge") {
            return Self::Mit;
        }
        if has("itf free") || (has("indian type foundry") && has("free font license")) {
            return Self::ItfFree;
        }
        let public_domain = has("public domain")
            && ![
                "not public domain",
                "not in the public domain",
                "not in public domain",
            ]
            .iter()
            .any(|p| has(p));
        if has_word("cc0") || has_word("unlicense") || public_domain {
            return Self::PublicDomain;
        }

        // Any qualified sentence about commercial use means a person has to read the terms.
        let commercial_is_qualified = flat
            .split(['.', ';', '!', '?'])
            .filter(|sentence| sentence.contains("commercial"))
            .any(|sentence| {
                sentence
                    .split(|c: char| !c.is_alphanumeric() && c != '\'')
                    .any(|w| QUALIFIERS.contains(&w))
            });
        let commercial_is_granted = COMMERCIAL_GRANTS.iter().any(|p| has(p));

        if commercial_is_granted && !commercial_is_qualified {
            Self::CommercialFree
        } else if PERSONAL_HINTS.iter().any(|p| has(p)) {
            Self::PersonalOnly
        } else {
            Self::Unknown
        }
    }

    /// Exact classification of an SPDX license expression such as `OFL-1.1-no-RFN`,
    /// `Bitstream-Vera AND MIT`, `MIT OR OFL-1.1`, or `(OFL-1.1 OR MIT) AND CC-BY-NC-4.0`.
    /// Respects parentheses and `AND` > `OR` precedence. Unrecognized or malformed expressions
    /// stay `Unknown`.
    pub fn from_spdx(expression: &str) -> Self {
        let tokens = tokenize_spdx(expression);
        if tokens.is_empty() {
            return Self::Unknown;
        }
        let mut pos = 0;
        match parse_spdx_or(&tokens, &mut pos) {
            Some(kind) if pos == tokens.len() => kind,
            _ => Self::Unknown,
        }
    }

    fn combine_spdx_and(left: Self, right: Self) -> Self {
        if !left.is_commercial_safe() {
            return left;
        }
        if !right.is_commercial_safe() {
            return right;
        }
        if left == right {
            left
        } else {
            Self::OpenSource
        }
    }

    fn combine_spdx_or(left: Self, right: Self) -> Self {
        if left.is_commercial_safe() {
            left
        } else if right.is_commercial_safe() {
            right
        } else {
            left
        }
    }

    fn from_spdx_id(id: &str) -> Self {
        match id.trim() {
            "ofl" | "ofl-1.0" | "ofl-1.1" => Self::Ofl,
            _ if id.starts_with("ofl-1.0-") || id.starts_with("ofl-1.1-") => Self::Ofl,
            "apache" | "apache-2.0" => Self::Apache,
            "mit" => Self::Mit,
            "cc0-1.0" | "unlicense" => Self::PublicDomain,
            "bsd-2-clause"
            | "bsd-3-clause"
            | "bsd-3-clause-clear"
            | "isc"
            | "zlib"
            | "wtfpl"
            | "bitstream-vera"
            | "licenseref-ubuntufont"
            | "ubuntu-font-1.0"
            | "ufl"
            | "ufl-1.0"
            | "cc-by-3.0"
            | "cc-by-4.0"
            | "cc-by-sa-3.0"
            | "cc-by-sa-4.0"
            | "lgpl-2.1-only"
            | "lgpl-2.1-or-later"
            | "gpl-2.0-only"
            | "gpl-2.0-or-later"
            | "gpl-3.0-only"
            | "gpl-3.0-or-later" => Self::OpenSource,
            _ if id.starts_with("cc-by-nc") => Self::PersonalOnly,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SpdxToken {
    LParen,
    RParen,
    And,
    Or,
    With,
    Word(String),
}

fn tokenize_spdx(expression: &str) -> Vec<SpdxToken> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let flush = |current: &mut String, tokens: &mut Vec<SpdxToken>| {
        if current.is_empty() {
            return;
        }
        let word = std::mem::take(current).to_ascii_lowercase();
        match word.as_str() {
            "and" => tokens.push(SpdxToken::And),
            "or" => tokens.push(SpdxToken::Or),
            "with" => tokens.push(SpdxToken::With),
            _ => tokens.push(SpdxToken::Word(word)),
        }
    };
    for ch in expression.chars() {
        if ch == '(' {
            flush(&mut current, &mut tokens);
            tokens.push(SpdxToken::LParen);
        } else if ch == ')' {
            flush(&mut current, &mut tokens);
            tokens.push(SpdxToken::RParen);
        } else if ch.is_whitespace() {
            flush(&mut current, &mut tokens);
        } else {
            current.push(ch);
        }
    }
    flush(&mut current, &mut tokens);
    tokens
}

fn is_known_permissive_spdx_exception(exception: &str) -> bool {
    matches!(
        exception,
        "font-exception-2.0"
            | "gcc-exception-3.1"
            | "llvm-exception"
            | "classpath-exception-2.0"
            | "u-boot-exception-2.0"
            | "mif-exception"
            | "bison-exception-2.2"
            | "autoconf-exception-2.0"
            | "autoconf-exception-3.0"
            | "libtool-exception"
            | "wxwindows-exception-3.1"
    )
}

fn parse_spdx_or(tokens: &[SpdxToken], pos: &mut usize) -> Option<LicenseKind> {
    let mut acc = parse_spdx_and(tokens, pos)?;
    while matches!(tokens.get(*pos), Some(SpdxToken::Or)) {
        *pos += 1;
        let rhs = parse_spdx_and(tokens, pos)?;
        acc = LicenseKind::combine_spdx_or(acc, rhs);
    }
    Some(acc)
}

fn parse_spdx_and(tokens: &[SpdxToken], pos: &mut usize) -> Option<LicenseKind> {
    let mut acc = parse_spdx_atom(tokens, pos)?;
    while matches!(tokens.get(*pos), Some(SpdxToken::And)) {
        *pos += 1;
        let rhs = parse_spdx_atom(tokens, pos)?;
        acc = LicenseKind::combine_spdx_and(acc, rhs);
    }
    Some(acc)
}

fn parse_spdx_atom(tokens: &[SpdxToken], pos: &mut usize) -> Option<LicenseKind> {
    match tokens.get(*pos)? {
        SpdxToken::LParen => {
            *pos += 1;
            let inner = parse_spdx_or(tokens, pos)?;
            if !matches!(tokens.get(*pos), Some(SpdxToken::RParen)) {
                return None;
            }
            *pos += 1;
            Some(inner)
        }
        SpdxToken::Word(first) => {
            let mut kind = LicenseKind::from_spdx_id(first);
            *pos += 1;
            if matches!(tokens.get(*pos), Some(SpdxToken::With)) {
                *pos += 1;
                let Some(SpdxToken::Word(exception)) = tokens.get(*pos) else {
                    return None;
                };
                *pos += 1;
                if !is_known_permissive_spdx_exception(exception) {
                    kind = LicenseKind::Unknown;
                }
            }
            Some(kind)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_a_license_are_not_the_website_of_a_font() {
        for url in [
            "http://scripts.sil.org/OFL",
            "https://scripts.sil.org/cms/scripts/page.php?site_id=nrsi&id=OFL",
            "https://openfontlicense.org",
            "http://www.apache.org/licenses/LICENSE-2.0",
            "https://creativecommons.org/publicdomain/zero/1.0/",
            "https://opensource.org/licenses/MIT",
            "http://www.gnu.org/copyleft/gpl.html",
            "https://github.com/example/font/blob/main/LICENSE.txt",
        ] {
            assert!(is_license_page(url), "{url}");
        }
        for url in [
            "",
            "https://www.latofonts.com",
            "https://fonts.google.com/specimen/Lato",
            "https://github.com/google/fonts/tree/main/ofl/lato",
            "https://www.theleagueofmoveabletype.com/license-plate",
            "https://software.sil.org/charis/",
        ] {
            assert!(!is_license_page(url), "{url}");
        }
    }

    #[test]
    fn restrictive_wording_is_never_commercial_safe() {
        for text in [
            "Not licensed for commercial use.",
            "Free for non commercial use only",
            "Free for non-commercial use.",
            "Commercial use is prohibited without a license",
            "For personal use. Commercial use requires payment",
            "FREE FOR PERSONAL USE ONLY",
            "Free for personal use, contact me for commercial use",
            "This font can’t be used for commercial projects",
            "You may not use this font for commercial use",
            "Commercial use: please buy a license",
            "Desktop license. Commercial use subject to terms.",
            "Licensed under CC BY-NC 4.0",
            "Demo version. The full family uses the SIL Open Font License. Personal use only.",
            "This work is not in the public domain",
        ] {
            let kind = LicenseKind::infer_from_text(text);
            assert!(!kind.is_commercial_safe(), "{text:?} -> {kind:?}");
        }
    }

    #[test]
    fn recognizes_open_and_explicitly_free_licenses() {
        for (text, expected) in [
            (
                "This Font Software is licensed under the SIL Open Font License, Version 1.1.",
                LicenseKind::Ofl,
            ),
            ("https://scripts.sil.org/OFL", LicenseKind::Ofl),
            (
                "Licensed under the Apache License, Version 2.0",
                LicenseKind::Apache,
            ),
            ("MIT License", LicenseKind::Mit),
            (
                "ITF Free Font License (FFL)\nIndian Type Foundry designs fonts. In addition to \
                 commercial fonts that are available for a fee, ITF offers free fonts.",
                LicenseKind::ItfFree,
            ),
            ("Released into the public domain", LicenseKind::PublicDomain),
            ("100% free for commercial use", LicenseKind::CommercialFree),
            (
                "Free for personal and commercial use. Do not resell the files.",
                LicenseKind::CommercialFree,
            ),
        ] {
            assert_eq!(LicenseKind::infer_from_text(text), expected, "{text:?}");
        }
    }

    #[test]
    fn spdx_expressions_are_matched_exactly() {
        for (id, expected) in [
            ("OFL-1.1", LicenseKind::Ofl),
            ("OFL-1.1-no-RFN", LicenseKind::Ofl),
            ("OFL-1.1-RFN", LicenseKind::Ofl),
            ("Apache-2.0", LicenseKind::Apache),
            ("CC0-1.0", LicenseKind::PublicDomain),
            ("CC-BY-SA-4.0", LicenseKind::OpenSource),
            ("LicenseRef-UbuntuFont", LicenseKind::OpenSource),
            ("Bitstream-Vera AND MIT", LicenseKind::OpenSource),
            ("OFL-1.1 AND CC-BY-4.0", LicenseKind::OpenSource),
            ("MIT OR OFL-1.1-no-RFN", LicenseKind::Mit),
            ("OFL-1.1-no-RFN or LGPL-2.1-only", LicenseKind::Ofl),
            ("LicenseRef-Monofur", LicenseKind::Unknown),
            ("MIT AND LicenseRef-Monofur", LicenseKind::Unknown),
            ("CC-BY-NC-4.0", LicenseKind::PersonalOnly),
            (
                "(OFL-1.1 OR MIT) AND CC-BY-NC-4.0",
                LicenseKind::PersonalOnly,
            ),
            (
                "(MIT OR Apache-2.0) AND LicenseRef-Proprietary",
                LicenseKind::Unknown,
            ),
            ("MIT OR (OFL-1.1 AND CC-BY-NC-4.0)", LicenseKind::Mit),
            (
                "GPL-2.0-only WITH Font-exception-2.0",
                LicenseKind::OpenSource,
            ),
            ("MIT with no commercial use", LicenseKind::Unknown),
            ("OFL-1.1 WITH LicenseRef-PersonalOnly", LicenseKind::Unknown),
            ("(OFL-1.1", LicenseKind::Unknown),
            ("", LicenseKind::Unknown),
        ] {
            assert_eq!(LicenseKind::from_spdx(id), expected, "{id:?}");
        }
    }
}
