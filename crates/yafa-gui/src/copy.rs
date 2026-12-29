//! What the copy buttons of the overview put on the clipboard.

use std::collections::BTreeSet;

use yafa_core::FontStyle;
use yafa_sources::{FontSourceOffer, ProviderKind};

use crate::state::DrawerState;

/// Something about the font in the overview that can be copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyKind {
    Name,
    Css,
    /// The license file, or one line that credits the font if there is none.
    License,
}

/// A `font-family` declaration, after the `@import` it needs if `offer` can be embedded.
pub(crate) fn css(name: &str, tags: &BTreeSet<String>, offer: Option<&FontSourceOffer>) -> String {
    let quoted = name.replace('\\', "\\\\").replace('\'', "\\'");
    let fallback = generic_family(tags).map_or_else(String::new, |family| format!(", {family}"));
    let mut css: String = offer
        .map(import_urls)
        .unwrap_or_default()
        .iter()
        .map(|url| format!("@import url('{url}');\n"))
        .collect();
    if !css.is_empty() {
        css.push('\n');
    }
    css.push_str(&format!("font-family: '{quoted}'{fallback};"));
    css
}

/// Nothing if the tags don't tell, as a wrong fallback is worse than the browser's own.
fn generic_family(tags: &BTreeSet<String>) -> Option<&'static str> {
    [
        ("monospace", "monospace"),
        ("handwriting", "cursive"),
        ("sans-serif", "sans-serif"),
        ("serif", "serif"),
        ("slab", "serif"),
    ]
    .into_iter()
    .find_map(|(tag, family)| tags.contains(tag).then_some(family))
}

/// Style sheets of providers that host their fonts for websites.
fn import_urls(offer: &FontSourceOffer) -> Vec<String> {
    // Italics and weights, in the order Google Fonts insists on.
    let cuts: BTreeSet<(bool, u16)> = offer
        .styles
        .iter()
        .filter(|style| !style.is_variable)
        .map(|style| (style.style != FontStyle::Normal, style.weight))
        .collect();
    match offer.provider {
        ProviderKind::GoogleFonts => {
            // The address of the font's page has the name the way Google spells it.
            let Some(family) = offer
                .homepage_url
                .as_deref()
                .and_then(|url| url.rsplit_once("/specimen/"))
                .map(|(_, family)| family.replace("%20", "+"))
            else {
                return Vec::new();
            };
            let join = |cuts: Vec<String>| cuts.join(";");
            let axes = if cuts.is_empty() || cuts.iter().eq([&(false, 400)]) {
                String::new()
            } else if cuts.iter().any(|(italic, _)| *italic) {
                let cuts = cuts.iter().map(|(i, w)| format!("{},{w}", u8::from(*i)));
                format!(":ital,wght@{}", join(cuts.collect()))
            } else {
                format!(
                    ":wght@{}",
                    join(cuts.iter().map(|(_, w)| w.to_string()).collect())
                )
            };
            vec![format!(
                "https://fonts.googleapis.com/css2?family={family}{axes}&display=swap"
            )]
        }
        ProviderKind::Fontshare => {
            // Italics have the number after their weight; 1 and 2 are the variable fonts.
            let mut cuts: Vec<String> = cuts
                .iter()
                .map(|(italic, weight)| (weight + u16::from(*italic)).to_string())
                .collect();
            if cuts.is_empty() {
                cuts.push("1".to_string());
            }
            vec![format!(
                "https://api.fontshare.com/v2/css?f[]={}@{}&display=swap",
                offer.provider_font_id,
                cuts.join(",")
            )]
        }
        ProviderKind::Fontsource => {
            // There is a style sheet for every cut, so only the usual ones are taken.
            let usual: Vec<_> = cuts
                .iter()
                .filter(|(_, w)| matches!(w, 400 | 700))
                .collect();
            let chosen = if usual.is_empty() {
                cuts.iter().take(1).collect()
            } else {
                usual
            };
            chosen
                .into_iter()
                .map(|(italic, weight)| {
                    let id = &offer.provider_font_id;
                    let italic = if *italic { "-italic" } else { "" };
                    format!("https://cdn.jsdelivr.net/npm/@fontsource/{id}/{weight}{italic}.css")
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// One line that credits the font. Nothing if neither its maker nor its license is known.
pub(crate) fn attribution(drawer: &DrawerState, license: Option<&str>) -> Option<String> {
    let maker = drawer.designer.as_deref().or(drawer.foundry.as_deref());
    if maker.is_none() && license.is_none() {
        return None;
    }
    let mut line = drawer.name.clone();
    if let Some(maker) = maker {
        line.push_str(&format!(" by {maker}"));
    }
    if let Some(license) = license {
        line.push_str(&format!(", licensed under {license}"));
    }
    if let Some(url) = &drawer.source_url {
        line.push_str(&format!(" ({url})"));
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use yafa_core::{FontFormat, LicenseKind};
    use yafa_sources::CatalogStyle;

    fn offer(provider: ProviderKind, id: &str, cuts: &[(u16, bool, bool)]) -> FontSourceOffer {
        FontSourceOffer {
            provider,
            provider_font_id: id.into(),
            license: LicenseKind::Ofl,
            license_url: None,
            homepage_url: Some("https://fonts.google.com/specimen/Open+Sans".into()),
            is_variable: false,
            download_url: None,
            version: None,
            preview_font_url: None,
            styles: cuts
                .iter()
                .map(|&(weight, italic, is_variable)| CatalogStyle {
                    name: weight.to_string(),
                    weight,
                    style: if italic {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    },
                    format: FontFormat::Ttf,
                    is_variable,
                    download_url: None,
                })
                .collect(),
            missing_charsets: Vec::new(),
        }
    }

    fn tags(tag: &str) -> BTreeSet<String> {
        BTreeSet::from([tag.to_string()])
    }

    #[test]
    fn css_names_the_font_and_a_fallback_only_if_it_is_known() {
        assert_eq!(
            css("Bob's", &tags("serif"), None),
            r"font-family: 'Bob\'s', serif;"
        );
        assert_eq!(
            css("Arial", &tags("variable"), None),
            "font-family: 'Arial';"
        );
        let nerd = offer(ProviderKind::NerdFonts, "Hack", &[(400, false, false)]);
        assert_eq!(
            css("Hack", &tags("monospace"), Some(&nerd)),
            "font-family: 'Hack', monospace;"
        );
    }

    #[test]
    fn css_embeds_the_cuts_each_provider_offers() {
        let cuts = [
            (700, false, false),
            (400, true, false),
            (400, false, false),
            (300, false, false),
            (400, false, true),
        ];
        let urls = |provider, cuts: &[_]| import_urls(&offer(provider, "open-sans", cuts));
        assert_eq!(
            urls(ProviderKind::GoogleFonts, &cuts),
            [
                "https://fonts.googleapis.com/css2?family=Open+Sans:ital,wght@0,300;0,400;0,700;1,400&display=swap"
            ]
        );
        assert_eq!(
            urls(ProviderKind::GoogleFonts, &cuts[2..4]),
            ["https://fonts.googleapis.com/css2?family=Open+Sans:wght@300;400&display=swap"]
        );
        assert_eq!(
            urls(ProviderKind::GoogleFonts, &cuts[2..3]),
            ["https://fonts.googleapis.com/css2?family=Open+Sans&display=swap"]
        );
        assert_eq!(
            urls(ProviderKind::Fontshare, &cuts),
            ["https://api.fontshare.com/v2/css?f[]=open-sans@300,400,700,401&display=swap"]
        );
        assert_eq!(
            urls(ProviderKind::Fontsource, &cuts),
            [
                "https://cdn.jsdelivr.net/npm/@fontsource/open-sans/400.css",
                "https://cdn.jsdelivr.net/npm/@fontsource/open-sans/700.css",
                "https://cdn.jsdelivr.net/npm/@fontsource/open-sans/400-italic.css",
            ]
        );
    }
}
