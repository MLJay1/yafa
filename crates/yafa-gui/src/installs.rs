//! Fonts being installed from an online source, and how their progress is worded.

use std::collections::BTreeSet;

use yafa_core::FormatPreference;
use yafa_sources::{DownloadProgress, FontSourceOffer};

use crate::library::{Rebuild, RebuildReport};

/// One font the user asked to install. Failed ones stay listed until retried or dismissed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallJob {
    pub slug: String,
    pub name: String,
    pub offer: FontSourceOffer,
    /// Set if the font is installed already and gets other files.
    pub rebuild: Option<Rebuild>,
    pub status: InstallStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallStatus {
    /// Other downloads go first.
    Waiting,
    Downloading(DownloadProgress),
    /// The download is complete and is being added to the library.
    Saving,
    Failed(String),
}

impl InstallStatus {
    /// Finished share of the download from 0 to 1, if the size is known.
    pub fn fraction(&self) -> Option<f32> {
        match self {
            Self::Downloading(p) if p.files_total > 1 => {
                Some(p.files_done as f32 / p.files_total as f32)
            }
            Self::Downloading(p) => p
                .total
                .filter(|total| *total > 0)
                .map(|total| (p.received as f64 / total as f64).min(1.0) as f32),
            Self::Saving => Some(1.0),
            Self::Waiting | Self::Failed(_) => None,
        }
    }

    /// Progress in words, e.g. `12.4 of 134.0 MB`.
    pub fn detail(&self) -> String {
        match self {
            Self::Waiting => "Waiting".to_string(),
            Self::Downloading(p) if p.files_total > 1 => {
                format!("{} of {} files", p.files_done, p.files_total)
            }
            Self::Downloading(p) => match p.total {
                Some(total) => {
                    format!("{:.1} of {:.1} MB", megabytes(p.received), megabytes(total))
                }
                None => format!("{:.1} MB", megabytes(p.received)),
            },
            Self::Saving => "Adding to library".to_string(),
            Self::Failed(reason) => reason.clone(),
        }
    }
}

/// How an install ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallEnd {
    Done(InstallOutcome),
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstallOutcome {
    pub installed_files: usize,
    /// Library families that hold the font now, whether new or there before.
    pub families: BTreeSet<String>,
    /// Files left out because the library has a different file of the same name.
    pub conflicts: usize,
    pub activated: bool,
    pub activation_problem: Option<String>,
    /// What happened to the files the font had before.
    pub rebuilt: Option<(Rebuild, RebuildReport)>,
}

impl InstallJob {
    pub fn is_running(&self) -> bool {
        !matches!(self.status, InstallStatus::Failed(_))
    }

    pub fn can_cancel(&self) -> bool {
        matches!(
            self.status,
            InstallStatus::Waiting | InstallStatus::Downloading(_)
        )
    }

    /// Finished share of the download from 0 to 1, if the size is known.
    pub fn fraction(&self) -> Option<f32> {
        self.status.fraction()
    }

    /// Progress in words, e.g. `12.4 of 134.0 MB`.
    pub fn detail(&self) -> String {
        self.status.detail()
    }

    /// What was to be done, as in "Lato was not installed".
    pub(crate) fn verb(&self) -> &'static str {
        if self.rebuild.is_some() {
            "changed"
        } else {
            "installed"
        }
    }

    /// Text for the small button on a font card.
    pub fn button_label(&self) -> String {
        match (&self.status, self.fraction()) {
            (InstallStatus::Waiting, _) => "Waiting…".to_string(),
            (InstallStatus::Downloading(_), Some(done)) => format!("{:.0} %", done * 100.0),
            _ => "Installing…".to_string(),
        }
    }
}

impl InstallOutcome {
    /// Whether the user should not miss the [`Self::summary`].
    pub fn needs_attention(&self) -> bool {
        self.conflicts > 0
            || self.activation_problem.is_some()
            || self.rebuilt.as_ref().is_some_and(|(_, report)| {
                report.not_removed.is_some() || !report.has_wanted_format
            })
    }

    /// One sentence for the status line. `family_name` looks up a library family by its slug.
    pub fn summary(&self, name: &str, slug: &str, family_name: impl Fn(&str) -> String) -> String {
        let mut text = if let Some((rebuild, report)) = &self.rebuilt {
            rebuild_summary(name, *rebuild, report)
        } else if self.installed_files > 0 {
            let files = plural(self.installed_files, "file");
            if self.activated {
                format!("Installed and activated {name} ({files}).")
            } else {
                format!("Installed {name} ({files}).")
            }
        } else if self.conflicts > 0 {
            format!("{name} was not installed.")
        } else {
            match self.families.iter().find(|family| *family != slug) {
                Some(other) if !self.families.contains(slug) => format!(
                    "{name} is already in your library, as part of {}.",
                    family_name(other)
                ),
                _ => format!("{name} is already in your library."),
            }
        };
        if self.conflicts > 0 {
            text.push_str(&format!(
                " Your library has other versions of {}, which were kept.",
                plural(self.conflicts, "file")
            ));
        }
        if let Some(problem) = &self.activation_problem {
            text.push_str(&format!(" Activation failed for {problem}"));
        }
        text
    }
}

fn rebuild_summary(name: &str, rebuild: Rebuild, report: &RebuildReport) -> String {
    let kind = |format| match format {
        FormatPreference::VariablePreferred => "a variable font",
        FormatPreference::StaticPreferred => "static fonts",
    };
    let mut text = match rebuild {
        _ if !report.has_wanted_format => format!(
            "This source does not offer {name} as {}.",
            kind(rebuild.format())
        ),
        Rebuild::Switch(format) => format!("{name} is installed as {} now.", kind(format)),
        Rebuild::Again(_) | Rebuild::Update(_) if report.written == 0 => {
            format!("{name} was up to date already.")
        }
        Rebuild::Update(_) => {
            let files = plural(report.written, "file");
            format!("Updated {name} ({files}).")
        }
        Rebuild::Again(_) => {
            let files = plural(report.written, "file");
            format!("Downloaded {name} again ({files}).")
        }
    };
    if let Some((file, reason)) = &report.not_removed {
        text.push_str(&format!(
            " The old file {file} could not be moved to the Recycle Bin: {reason}"
        ));
    }
    text
}

/// `a`, `a and b`, or `a, b and c`.
pub(crate) fn listed(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [word] => word.to_string(),
        [words @ .., last] => format!("{} and {last}", words.join(", ")),
    }
}

pub(crate) fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}
