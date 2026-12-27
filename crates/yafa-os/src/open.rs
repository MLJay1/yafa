//! Opens web links in the user's default browser and reveals paths in the OS file manager.

use std::path::Path;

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
    use std::ptr;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let (verb, target) = (wide("open"), wide(url));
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

/// Formats the raw `explorer.exe` argument used to reveal and highlight a file on Windows.
///
/// Strips any `\\?\` extended-length prefix and normalizes forward slashes to backslashes.
pub fn windows_select_arg(path: &Path) -> String {
    let clean = crate::trash::normalize_windows_path_str(path);
    format!("/select,\"{clean}\"")
}

/// Reveals `path` in the OS file manager, highlighting the exact file when supported.
pub fn reveal_in_file_manager(path: &Path) -> Result<()> {
    let meta = std::fs::metadata(path).map_err(|e| OsError::io(path, e))?;
    let abs = std::path::absolute(path).map_err(|e| OsError::io(path, e))?;
    reveal_platform(&abs, meta.is_dir())
}

#[cfg(target_os = "windows")]
fn reveal_platform(path: &Path, is_dir: bool) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let mut cmd = Command::new("explorer.exe");
    if is_dir {
        let clean = crate::trash::normalize_windows_path_str(path);
        cmd.arg(&clean);
    } else {
        cmd.raw_arg(windows_select_arg(path));
    }
    cmd.spawn().map(|_| ()).map_err(|e| OsError::Command {
        command: "explorer.exe".into(),
        message: e.to_string(),
    })
}

#[cfg(not(target_os = "windows"))]
fn reveal_platform(path: &Path, is_dir: bool) -> Result<()> {
    use std::process::{Command, Stdio};

    if is_dir {
        return Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| OsError::Command {
                command: "xdg-open".into(),
                message: e.to_string(),
            });
    }

    if let Ok(file_url) = Url::from_file_path(path) {
        // `dbus-send` splits `array:string:` items on commas, so percent-encode them.
        let dbus_url = file_url.as_str().replace(',', "%2C");
        let ok = Command::new("dbus-send")
            .args([
                "--session",
                "--print-reply=literal",
                "--reply-timeout=2000",
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
                &format!("array:string:{dbus_url}"),
                "string:",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if ok {
            return Ok(());
        }
    }

    let parent = path.parent().unwrap_or(path);
    Command::new("xdg-open")
        .arg(parent)
        .spawn()
        .map(|_| ())
        .map_err(|e| OsError::Command {
            command: "xdg-open".into(),
            message: e.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use tempfile::TempDir;

    use super::{parse_web_url, reveal_in_file_manager, windows_select_arg};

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

    #[test]
    fn formats_windows_explorer_select_argument() {
        assert_eq!(
            windows_select_arg(Path::new(r"C:\Users\Alice\Fonts\Inter.ttf")),
            r#"/select,"C:\Users\Alice\Fonts\Inter.ttf""#
        );
        assert_eq!(
            windows_select_arg(Path::new(r"\\?\C:\Users\Alice\My Fonts\Inter Regular.ttf")),
            r#"/select,"C:\Users\Alice\My Fonts\Inter Regular.ttf""#
        );
        assert_eq!(
            windows_select_arg(Path::new("C:/Users/Alice/Fonts/Inter.ttf")),
            r#"/select,"C:\Users\Alice\Fonts\Inter.ttf""#
        );
        assert_eq!(
            windows_select_arg(Path::new(r"\\?\UNC\server\share\Fonts\Inter.ttf")),
            r#"/select,"\\server\share\Fonts\Inter.ttf""#
        );
    }

    #[test]
    fn reveal_in_file_manager_errors_on_missing_path() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("missing-font.ttf");
        assert!(reveal_in_file_manager(&missing).is_err());
    }
}
