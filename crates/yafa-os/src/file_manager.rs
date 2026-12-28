//! Shows files and folders in the file manager of the user.

use std::path::Path;

use crate::error::{OsError, Result};

/// Reveals `path` in the OS file manager, highlighting the exact file when supported.
pub fn reveal_in_file_manager(path: &Path) -> Result<()> {
    let meta = std::fs::metadata(path).map_err(|e| OsError::io(path, e))?;
    let abs = std::path::absolute(path).map_err(|e| OsError::io(path, e))?;
    platform::reveal(&abs, meta.is_dir())
}

fn spawn(command: &mut std::process::Command) -> Result<()> {
    command.spawn().map(|_| ()).map_err(|e| OsError::Command {
        command: command.get_program().to_string_lossy().into_owned(),
        message: e.to_string(),
    })
}

/// Which program shows folders on Windows, and how to talk to it.
#[cfg(any(target_os = "windows", test))]
mod handler {
    use std::path::{Path, PathBuf};

    use crate::win_path;

    /// What to do to show a file.
    #[derive(Debug, PartialEq, Eq)]
    pub enum Reveal {
        /// Start this program with this command line.
        Select { program: PathBuf, argument: String },
        /// The program is unknown, so it only gets the folder, as with a double click.
        OpenFolder,
    }

    /// `open_command` is what Windows runs to open a folder. Another file manager than Explorer
    /// is asked directly: it would only take over after Explorer's window has already appeared.
    pub fn reveal(file: &Path, open_command: Option<&str>) -> Reveal {
        let argument = format!("/select,\"{}\"", win_path::clean(file));
        match open_command.and_then(program_of) {
            Some(program) => match name_of(&program).as_str() {
                "explorer" => Reveal::Select {
                    program: "explorer.exe".into(),
                    argument,
                },
                // Understands the same argument as Explorer.
                "rustyfiles" => Reveal::Select { program, argument },
                _ => Reveal::OpenFolder,
            },
            None => Reveal::Select {
                program: "explorer.exe".into(),
                argument,
            },
        }
    }

    /// The program in a command line from the registry, e.g. `"C:\Tools\files.exe" "%1"`.
    fn program_of(command: &str) -> Option<PathBuf> {
        let command = command.trim();
        let program = if let Some(quoted) = command.strip_prefix('"') {
            quoted.split('"').next()?
        } else if let Some(end) = command.to_ascii_lowercase().find(".exe") {
            // The path may contain spaces without being quoted.
            &command[..end + ".exe".len()]
        } else {
            command.split_whitespace().next()?
        };
        (!program.is_empty()).then(|| PathBuf::from(program))
    }

    fn name_of(program: &Path) -> String {
        // Not `file_stem`, which doesn't know backslashes on other systems.
        let path = win_path::key(program);
        let file = path.rsplit('\\').next().unwrap_or_default();
        file.trim_end_matches(".exe").to_string()
    }

    #[cfg(test)]
    mod tests {
        use std::path::{Path, PathBuf};

        use super::{Reveal, program_of, reveal};

        const FILE: &str = r"\\?\C:\Users\Alice\My Fonts\Inter Regular.ttf";
        const ARGUMENT: &str = r#"/select,"C:\Users\Alice\My Fonts\Inter Regular.ttf""#;

        fn select(program: &str) -> Reveal {
            Reveal::Select {
                program: program.into(),
                argument: ARGUMENT.into(),
            }
        }

        #[test]
        fn explorer_highlights_the_file() {
            for command in [None, Some(r"C:\WINDOWS\Explorer.exe"), Some("  ")] {
                assert_eq!(
                    reveal(Path::new(FILE), command),
                    select("explorer.exe"),
                    "{command:?}"
                );
            }
        }

        #[test]
        fn rustyfiles_is_asked_without_a_detour() {
            let command = r#""C:\Apps\rustyfiles\current\rustyfiles.exe" "%1""#;
            assert_eq!(
                reveal(Path::new(FILE), Some(command)),
                select(r"C:\Apps\rustyfiles\current\rustyfiles.exe")
            );
        }

        #[test]
        fn an_unknown_file_manager_only_gets_the_folder() {
            let command = r#""C:\Apps\Other Files\other.exe" "%1""#;
            assert_eq!(reveal(Path::new(FILE), Some(command)), Reveal::OpenFolder);
        }

        #[test]
        fn finds_the_program_in_a_command() {
            for (command, program) in [
                (r#""C:\My Apps\files.exe" "%1""#, r"C:\My Apps\files.exe"),
                (r"C:\My Apps\Files.EXE %1", r"C:\My Apps\Files.EXE"),
                ("files %1", "files"),
            ] {
                assert_eq!(program_of(command), Some(PathBuf::from(program)));
            }
            assert_eq!(program_of(r#""" "%1""#), None);
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    use windows_sys::Win32::System::Registry::HKEY_CLASSES_ROOT;

    use super::handler::{Reveal, reveal as reveal_with};
    use super::spawn;
    use crate::error::Result;
    use crate::{open, registry, win_path};

    pub fn reveal(path: &Path, is_dir: bool) -> Result<()> {
        if is_dir {
            return open_folder(path);
        }
        // Windows also looks at them in this order. What the user has chosen comes before what
        // is set for the whole computer.
        let open_command = ["Directory", "Folder"].iter().find_map(|class| {
            registry::read_text(
                HKEY_CLASSES_ROOT,
                &format!(r"{class}\shell\open\command"),
                "",
            )
        });
        match reveal_with(path, open_command.as_deref()) {
            Reveal::Select { program, argument } => spawn(Command::new(program).raw_arg(argument)),
            Reveal::OpenFolder => open_folder(path.parent().unwrap_or(path)),
        }
    }

    fn open_folder(path: &Path) -> Result<()> {
        // With the backslash it can only be a folder, whatever its name ends with.
        let folder = win_path::clean(path);
        open::shell_open(&format!("{}\\", folder.trim_end_matches('\\')))
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use std::path::Path;
    use std::process::{Command, Stdio};

    use url::Url;

    use super::spawn;
    use crate::error::Result;

    pub fn reveal(path: &Path, is_dir: bool) -> Result<()> {
        if !is_dir && ask_file_manager(path) {
            return Ok(());
        }
        let folder = if is_dir {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        spawn(Command::new("xdg-open").arg(folder))
    }

    /// Most file managers can highlight a file when they are asked over D-Bus.
    fn ask_file_manager(file: &Path) -> bool {
        let Ok(file_url) = Url::from_file_path(file) else {
            return false;
        };
        // `dbus-send` splits `array:string:` items on commas, so percent-encode them.
        let dbus_url = file_url.as_str().replace(',', "%2C");
        Command::new("dbus-send")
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
            .is_ok_and(|status| status.success())
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::reveal_in_file_manager;

    #[test]
    fn errors_on_a_missing_path() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("missing-font.ttf");
        assert!(reveal_in_file_manager(&missing).is_err());
    }
}
