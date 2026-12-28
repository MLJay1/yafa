pub mod font_library;
pub mod font_squirrel;
pub mod fontshare;
pub mod fontsource;
pub mod google_fonts;
pub mod indie_foundries;
pub mod nerd_fonts;

pub use font_library::FontLibraryProvider;
pub use font_squirrel::FontSquirrelProvider;
pub use fontshare::FontshareProvider;
pub use fontsource::FontsourceProvider;
pub use google_fonts::GoogleFontsProvider;
pub use indie_foundries::IndieFoundriesProvider;
pub use nerd_fonts::NerdFontsProvider;

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::{Result, SourceError};

/// Reads the fonts of a provider's list one by one, so that a single odd entry doesn't hide all
/// the others. Fails if most are unreadable, because then the provider changed its format.
pub(crate) fn parse_items<T: DeserializeOwned>(items: Vec<Value>) -> Result<Vec<T>> {
    let total = items.len();
    let mut first_error = None;
    let mut parsed = Vec::with_capacity(total);
    for item in items {
        match serde_json::from_value(item) {
            Ok(value) => parsed.push(value),
            Err(err) => {
                first_error.get_or_insert(err);
            }
        }
    }
    match first_error {
        Some(err) if parsed.len() * 2 < total => Err(SourceError::Parse(format!(
            "unexpected data format: {} of {total} fonts are unreadable ({err})",
            total - parsed.len()
        ))),
        _ => Ok(parsed),
    }
}
