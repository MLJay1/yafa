//! The spellings of a Windows path. Everything but the last function also works elsewhere, where
//! only the tests need it.

use std::path::Path;

/// Strips Windows extended-length prefixes (`\\?\` and `\\?\UNC\`) and normalizes
/// path separators to backslashes.
pub(crate) fn clean(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    let mut normalized = stripped.replace('/', "\\");
    // Strip trailing backslashes except for drive roots like `C:\`.
    while normalized.ends_with('\\') && normalized.len() > 3 {
        normalized.pop();
    }
    normalized
}

/// The same text for every spelling of a path, for comparing.
pub(crate) fn key(path: &Path) -> String {
    clean(path).to_ascii_lowercase()
}

/// The form that Windows functions take.
#[cfg(target_os = "windows")]
pub(crate) fn to_wide_null(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{clean, key};

    #[test]
    fn strips_prefixes_and_normalizes_separators() {
        for (raw, expected) in [
            (
                r"\\?\C:\Users\Alice\Fonts\Inter.ttf",
                r"C:\Users\Alice\Fonts\Inter.ttf",
            ),
            (
                r"\\?\UNC\server\share\Fonts\Inter.ttf",
                r"\\server\share\Fonts\Inter.ttf",
            ),
            (
                "C:/Users/Alice/Fonts/Inter.ttf",
                r"C:\Users\Alice\Fonts\Inter.ttf",
            ),
            (r"C:\Users\Alice\Fonts\", r"C:\Users\Alice\Fonts"),
            (r"C:\", r"C:\"),
        ] {
            assert_eq!(clean(Path::new(raw)), expected);
        }
    }

    #[test]
    fn every_spelling_has_the_same_key() {
        let expected = key(Path::new(r"C:\Fonts\Inter.ttf"));
        for spelling in [
            "c:/fonts/inter.TTF",
            r"\\?\C:\Fonts\Inter.ttf",
            r"C:\FONTS\Inter.ttf\",
        ] {
            assert_eq!(key(Path::new(spelling)), expected);
        }
    }
}
