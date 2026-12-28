//! The writing systems a font can be used for.

use std::collections::BTreeSet;

struct Script {
    id: &'static str,
    label: &'static str,
    /// Letters that every font made for it has, and hardly any other.
    letters: &'static str,
}

const fn script(id: &'static str, label: &'static str, letters: &'static str) -> Script {
    Script { id, label, letters }
}

/// In the order they are listed in.
const SCRIPTS: &[Script] = &[
    script("latin", "Latin", "Aaz"),
    script("latin-ext", "Latin Extended", "ąěőș"),
    script("vietnamese", "Vietnamese", "ạơệ"),
    script("cyrillic", "Cyrillic", "Яжи"),
    script("greek", "Greek", "αλψ"),
    script("arabic", "Arabic", "\u{627}\u{628}\u{645}"),
    script("hebrew", "Hebrew", "\u{5d0}\u{5ea}"),
    script("devanagari", "Devanagari", "\u{905}\u{915}"),
    script("bengali", "Bengali", "\u{985}\u{995}"),
    script("gujarati", "Gujarati", "\u{a85}\u{a95}"),
    script("gurmukhi", "Gurmukhi", "\u{a05}\u{a15}"),
    script("kannada", "Kannada", "\u{c85}\u{c95}"),
    script("malayalam", "Malayalam", "\u{d05}\u{d15}"),
    script("sinhala", "Sinhala", "\u{d85}\u{d9a}"),
    script("tamil", "Tamil", "\u{b85}\u{b95}"),
    script("telugu", "Telugu", "\u{c05}\u{c15}"),
    script("thai", "Thai", "\u{e01}\u{e02}"),
    script("khmer", "Khmer", "\u{1780}\u{1781}"),
    script("armenian", "Armenian", "\u{531}\u{561}"),
    script("georgian", "Georgian", "\u{10d0}\u{10d1}"),
    // See `is_made_for` for what tells these two apart.
    script("chinese", "Chinese", "一"),
    script("japanese", "Japanese", "あア込"),
    script("korean", "Korean", "가한"),
];

/// How a script is called in the interface.
pub fn script_label(id: &str) -> &str {
    SCRIPTS
        .iter()
        .find(|script| script.id == id)
        .map_or(id, |script| script.label)
}

/// Where a script belongs in a list.
pub fn script_position(id: &str) -> usize {
    SCRIPTS
        .iter()
        .position(|script| script.id == id)
        .unwrap_or(SCRIPTS.len())
}

/// The scripts behind the character sets a provider lists, e.g. `cyrillic-ext`. Sets that are
/// no script or too rare to filter by are left out.
pub fn scripts_of_charsets<'a>(charsets: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    charsets
        .into_iter()
        .filter_map(|charset| {
            let charset = charset.trim().to_ascii_lowercase();
            let id = match charset.as_str() {
                "cyrillic-ext" => "cyrillic",
                "greek-ext" => "greek",
                other if other.starts_with("chinese") => "chinese",
                other => other,
            };
            SCRIPTS.iter().find(|script| script.id == id)
        })
        .map(|script| script.id.to_string())
        .collect()
}

/// Fonts for Chinese usually have kana as well, and fonts for Japanese most traditional Chinese
/// characters. Only simplified characters and Japanese unit signs are left out by the others.
fn is_made_for(script: &str, has_letter: &impl Fn(char) -> bool) -> bool {
    let (simplified, japanese_sign) = (has_letter('们'), has_letter('㌔'));
    match script {
        "chinese" => simplified || (has_letter('嗎') && !japanese_sign),
        "japanese" => japanese_sign || !simplified,
        _ => true,
    }
}

/// The scripts a font has letters for.
pub(crate) fn scripts_with_letters(has_letter: impl Fn(char) -> bool) -> BTreeSet<String> {
    SCRIPTS
        .iter()
        .filter(|script| script.letters.chars().all(&has_letter))
        .filter(|script| is_made_for(script.id, &has_letter))
        .map(|script| script.id.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charsets_of_providers_become_scripts() {
        let charsets = [
            "menu",
            "latin",
            "cyrillic-ext",
            "chinese-hongkong",
            "nushu",
            "extra",
        ];
        let scripts: Vec<_> = scripts_of_charsets(charsets).into_iter().collect();
        assert_eq!(scripts, ["chinese", "cyrillic", "latin"]);
    }

    #[test]
    fn all_letters_of_a_script_are_needed() {
        // Many Latin fonts have a few Greek letters for formulas.
        let scripts = scripts_with_letters(|c| c.is_ascii() || "απΩ".contains(c));
        assert_eq!(scripts.into_iter().collect::<Vec<_>>(), ["latin"]);
        // What typical fonts of Windows contain.
        let scripts_of = |letters: &str| -> Vec<String> {
            let scripts = scripts_with_letters(|c| letters.contains(c));
            scripts.into_iter().collect()
        };
        assert_eq!(scripts_of("一们嗎あア込"), ["chinese"]);
        assert_eq!(scripts_of("一嗎"), ["chinese"]);
        assert_eq!(scripts_of("一嗎あア込㌔"), ["japanese"]);
        assert_eq!(script_label("latin-ext"), "Latin Extended");
        assert!(script_position("latin") < script_position("cyrillic"));
    }
}
