//! A log for bug reports. It never leaves the computer, unless the user sends it to someone.
//!
//! It must not contain anything personal: no paths, because they contain the name of the user, no
//! names of fonts or collections, no texts, and no messages of the system, which can contain all
//! of these. So a line can only be made of numbers and of words from the source code of Yafa,
//! which [`Fact`] makes sure of. Of an error, only its kind and code are kept.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{SystemTime, UNIX_EPOCH};

use yafa_core::default_cache_dir;
use yafa_sources::ALL_PROVIDERS;

use crate::installs::InstallEnd;
use crate::library::describe_problem;
use crate::state::Message;

pub const FILE_NAME: &str = "yafa.log";
/// What was logged before, once the file got too long.
const OLD_FILE_NAME: &str = "yafa.old.log";
const MAX_BYTES: u64 = 256 * 1024;

/// Reasons listed for one event. There can be one for each of thousands of files.
const MAX_PROBLEMS: usize = 5;

/// What a line can consist of. Don't add a kind that takes a `String`.
#[derive(Debug, Clone, Copy)]
enum Fact {
    Number(u64),
    Word(&'static str),
}

struct Line(String);

impl Line {
    fn new(event: &'static str) -> Self {
        Self(event.to_string())
    }

    fn with(mut self, name: &'static str, fact: Fact) -> Self {
        let _ = match fact {
            Fact::Number(number) => write!(self.0, " {name}={number}"),
            Fact::Word(word) => write!(self.0, " {name}={}", word.replace(' ', "-")),
        };
        self
    }

    fn count(self, name: &'static str, count: usize) -> Self {
        self.with(name, Fact::Number(count as u64))
    }

    /// Adds the kind of an error, and its code if it has one.
    fn problem(self, message: &str) -> Self {
        let line = self.with("problem", Fact::Word(kind_of(message)));
        match code_in(message) {
            Some(code) => line.with("code", Fact::Number(code)),
            None => line,
        }
    }

    fn problems<'a>(self, messages: impl IntoIterator<Item = &'a String>) -> Self {
        let messages = messages.into_iter().take(MAX_PROBLEMS);
        messages.fold(self, |line, message| line.problem(message))
    }
}

/// What an error is about, in words of this file.
fn kind_of(message: &str) -> &'static str {
    const KINDS: [(&str, &str); 15] = [
        ("could not connect", "no-connection"),
        ("in time", "timeout"),
        ("allows no more downloads", "rate-limit"),
        ("answered with error", "http-status"),
        ("was interrupted", "connection-lost"),
        ("another program", "in-use"),
        ("administrator rights", "not-permitted"),
        ("could not be activated", "not-activated"),
        ("another version of this style", "other-version"),
        ("SQLite", "database"),
        ("ZIP", "zip"),
        ("TOML", "toml"),
        ("JSON", "json"),
        ("Win32 error", "windows"),
        ("os error", "io"),
    ];
    KINDS
        .iter()
        .find(|(text, _)| message.contains(text))
        .map_or("other", |(_, kind)| kind)
}

/// The number the system or a server has given an error.
fn code_in(message: &str) -> Option<u64> {
    ["(os error ", ": code ", "answered with error "]
        .iter()
        .find_map(|before| {
            // The last one, because a path in front of it can contain the same words.
            let (_, rest) = message.rsplit_once(before)?;
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
}

/// What `message` says about the work of Yafa, if that helps to find a mistake.
pub fn line_about(message: &Message) -> Option<String> {
    let line = match message {
        Message::LibraryReloaded(snapshot) => {
            let files = snapshot.local_files_by_family.values().map(Vec::len);
            let line = Line::new("library")
                .count("fonts", snapshot.local_families.len())
                .count("files", files.sum())
                .count("notes", snapshot.issues.len())
                .count("conflicts", snapshot.collisions.len())
                .count("missing", snapshot.missing_active.len());
            let line = match &snapshot.problem {
                Some(problem) => line.with("on-hold", Fact::Word(describe_problem(problem).0)),
                None => line,
            };
            line.problems(&snapshot.activation_problem)
        }
        Message::InstallFinished { end, .. } => match end {
            InstallEnd::Done(outcome) => Line::new("installed")
                .count("files", outcome.installed_files)
                .count("conflicts", outcome.conflicts)
                .problems(&outcome.activation_problem),
            InstallEnd::Cancelled => Line::new("install-cancelled"),
            InstallEnd::Failed(reason) => Line::new("install-failed").problem(reason),
        },
        // The times between these steps show what takes long.
        Message::SystemFontsMoving { progress, .. } if progress.done <= 1 => Line::new("moving")
            .with("step", Fact::Word(progress.step.name()))
            .count("files", progress.total),
        Message::SystemFontsMoved { result, .. } => match result {
            Ok((report, _)) => {
                let in_use = report.in_use.iter().map(|font| font.files.len());
                Line::new("moved")
                    .count("fonts", report.moved.len())
                    .count("kept", report.kept.len())
                    .count("in-use", in_use.sum())
                    .count("refused", usize::from(report.is_refused))
                    .problems(report.kept.iter().map(|(_, reason)| reason))
            }
            Err(problem) => Line::new("move-failed").problem(problem),
        },
        Message::SystemFontsScanned(fonts) => {
            Line::new("system-fonts").count("styles", fonts.len())
        }
        Message::SystemFontsScanFailed => Line::new("system-fonts-failed"),
        Message::SystemFontsChanged => Line::new("system-fonts-changed"),
        Message::FontsImported(Ok(snapshot)) => Line::new("imported")
            .count("fonts", snapshot.local_families.len())
            .count("notes", snapshot.issues.len()),
        Message::FontsImported(Err(problem)) => Line::new("import-failed").problem(problem),
        Message::SystemFontCopied { result, .. } => match result {
            Ok(_) => Line::new("copied"),
            Err(problem) => Line::new("copy-failed").problem(problem),
        },
        Message::FamiliesUninstalled(Ok((report, _))) => Line::new("uninstalled")
            .count("fonts", report.removed.len())
            .count("failed", report.failed.len())
            .problems(report.failed.iter().map(|(_, reason)| reason)),
        Message::FamiliesUninstalled(Err(problem)) => {
            Line::new("uninstall-failed").problem(problem)
        }
        Message::CatalogSynced(Ok(result)) => {
            let line = Line::new("catalogs")
                .count("fonts", result.families.len())
                .count("asked", result.attempted.len());
            result.failures.iter().fold(line, |line, failure| {
                let source = ALL_PROVIDERS.iter().find(|p| p.id == failure.provider_id);
                let source = source.map_or("unknown", |provider| provider.id);
                line.with("failed", Fact::Word(source))
                    .problem(&failure.reason)
            })
        }
        Message::CatalogSynced(Err(problem)) => Line::new("catalogs-failed").problem(problem),
        Message::StateSaved {
            problem: Some(problem),
            ..
        } => Line::new("activation-failed").problem(problem),
        Message::SyncFailed(problem) => Line::new("failed").problem(problem),
        Message::FamiliesExported { result, .. } => match result {
            Ok(report) => Line::new("exported").count("files", report.files_exported),
            Err(problem) => Line::new("export-failed").problem(problem),
        },
        Message::DetailsSaved {
            result: Err(problem),
            ..
        } => Line::new("details-failed").problem(problem),
        Message::FontLinked {
            result: Err(problem),
            ..
        } => Line::new("link-failed").problem(problem),
        Message::PackageLoaded {
            result: Err(problem),
            ..
        } => Line::new("preview-download-failed").problem(problem),
        Message::LinkedFontsFound {
            result: Err(problem),
            ..
        } => Line::new("link-lookup-failed").problem(problem),
        Message::LinkedDownloaded {
            result: Err(problem),
            ..
        } => Line::new("link-download-failed").problem(problem),
        Message::FontsDownloaded(files) => Line::new("downloads").count("files", files.len()),
        Message::DoublesFound(found) => Line::new("duplicates").count("fonts", found.len()),
        Message::UpdateChecked {
            result: Err(problem),
            ..
        } => Line::new("update-check-failed").problem(problem),
        Message::AppVersionChecked {
            result: Err(problem),
            ..
        } => Line::new("version-check-failed").problem(problem),
        _ => return None,
    };
    Some(line.0)
}

/// The place in the source code, without the folder it was built in.
fn place_in_source(file: &str) -> String {
    let parts: Vec<&str> = file.split(['/', '\\']).collect();
    let src = parts.iter().rposition(|part| *part == "src");
    let start = src.map_or(parts.len() - 1, |src| src.saturating_sub(1));
    parts[start..].join("/")
}

/// `2026-12-30T14:05:09Z`
fn timestamp(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Counts from March, so that the leap day is the last one of a year. See
    // https://howardhinnant.github.io/date_algorithms.html#civil_from_days
    let days = days + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let (hour, minute, second) = (rest / 3_600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn append(folder: &Path, line: &str) {
    // One thread writes at a time, also when two of them panic.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let file = folder.join(FILE_NAME);
    if fs::metadata(&file).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let _ = fs::rename(&file, folder.join(OLD_FILE_NAME));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = timestamp(now.unwrap_or_default().as_secs());
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(file) {
        let _ = file.write_all(format!("{now} {line}\n").as_bytes());
    }
}

static LINES: OnceLock<mpsc::Sender<String>> = OnceLock::new();

/// Starts logging. Before that, as in tests, nothing is written.
pub fn start() {
    let Ok(folder) = default_cache_dir() else {
        return;
    };
    let (sender, lines) = mpsc::channel::<String>();
    if LINES.set(sender).is_err() {
        return;
    }
    log_panics(folder.clone());
    // The interface doesn't have to wait for the disk.
    std::thread::spawn(move || {
        let _ = fs::create_dir_all(&folder);
        for line in lines {
            append(&folder, &line);
        }
    });
    let started = Line::new("started")
        .with("version", Fact::Word(env!("CARGO_PKG_VERSION")))
        .with("os", Fact::Word(std::env::consts::OS))
        .with("arch", Fact::Word(std::env::consts::ARCH));
    write(started.0);
}

fn write(line: String) {
    if let Some(lines) = LINES.get() {
        let _ = lines.send(line);
    }
}

pub(crate) fn log(message: &Message) {
    if LINES.get().is_some()
        && let Some(line) = line_about(message)
    {
        write(line);
    }
}

fn log_panics(folder: PathBuf) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let mut line = Line::new("panic").0;
        if let Some(place) = info.location() {
            let _ = write!(
                line,
                " at={}:{}",
                place_in_source(place.file()),
                place.line()
            );
        }
        // Only a text that was written like this in the source code. Others are put together
        // when it happens, and could contain anything.
        if let Some(text) = info.payload().downcast_ref::<&'static str>() {
            let _ = write!(line, " text={text:?}");
        }
        // Not through the channel, because the program may be about to end.
        append(&folder, &line);
        before(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_times_are_written_without_the_folder() {
        for file in [
            r"C:\Users\Ada Smith\.cargo\registry\src\index-1\iced-0.14.0\src\a\b.rs",
            "/home/ada/.cargo/registry/src/index-1/iced-0.14.0/src/a/b.rs",
        ] {
            assert_eq!(place_in_source(file), "iced-0.14.0/src/a/b.rs");
        }
        assert_eq!(place_in_source(r"C:\Users\Ada\build.rs"), "build.rs");
        assert_eq!(timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(timestamp(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(timestamp(951_868_799), "2000-02-29T23:59:59Z");
        assert_eq!(timestamp(1_798_639_509), "2026-12-30T14:05:09Z");
    }
}
