//! Opens web links in the user's default browser.

use url::Url;

use crate::error::{OsError, Result};

/// Validates `raw` as a web link and returns its normalized form.
///
/// Links can come from font metadata or remote catalogs, so nothing but a well-formed
/// `http(s)` URL with a host is accepted.
pub fn parse_web_url(raw: &str) -> Result<String> {
    let invalid = |reason: &str| OsError::Config(format!("not a valid web link ({reason}): {raw}"));
    let url = Url::parse(raw.trim()).map_err(|e| invalid(&e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("only http and https are allowed"));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(invalid("missing host"));
    }
    Ok(url.into())
}

/// Opens a web link in the default browser without involving a command interpreter.
pub fn open_web_url(raw: &str) -> Result<()> {
    open_validated(&parse_web_url(raw)?)
}

#[cfg(target_os = "windows")]
fn open_validated(url: &str) -> Result<()> {
    shell_open(url)
}

/// Opens a checked link or folder like a double click would. Never for anything that could be
/// a program.
#[cfg(target_os = "windows")]
pub(crate) fn shell_open(target: &str) -> Result<()> {
    use std::ptr;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use crate::win_path::to_wide_null;

    let (verb, target) = (to_wide_null("open"), to_wide_null(target));
    // SAFETY: both strings are NUL-terminated and outlive the call; the rest may be null.
    let code = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    } as usize;
    // Documented contract: values above 32 mean success.
    if code > 32 {
        Ok(())
    } else {
        Err(OsError::Win32 {
            operation: "ShellExecuteW",
            code: code as u32,
        })
    }
}

#[cfg(not(target_os = "windows"))]
fn open_validated(url: &str) -> Result<()> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| OsError::Command {
            command: "xdg-open".into(),
            message: e.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use super::parse_web_url;

    #[test]
    fn accepts_web_links_including_ampersands() {
        assert_eq!(
            parse_web_url(" https://example.com/f?a=1&b=2 ").unwrap(),
            "https://example.com/f?a=1&b=2"
        );
        assert!(parse_web_url("http://scripts.sil.org/OFL").is_ok());
    }

    #[test]
    fn rejects_everything_that_is_not_a_web_link() {
        for raw in [
            "",
            "calc.exe",
            r"C:\Windows\System32\calc.exe",
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:display",
            "http://",
            "scripts.sil.org/OFL",
        ] {
            assert!(parse_web_url(raw).is_err(), "{raw:?}");
        }
    }

    #[test]
    fn escapes_characters_with_special_meaning() {
        let url = parse_web_url("https://example.com/a b\"c").unwrap();
        assert!(!url.contains(' ') && !url.contains('"'), "{url}");
    }
}
