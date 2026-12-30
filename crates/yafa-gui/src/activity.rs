//! What Yafa is doing, and what it has done since it was started.

use std::collections::HashSet;

use iced::widget::{column, container, keyed_column, mouse_area, opaque, row, space};
use iced::{Alignment, Color, Element, Length, Padding};
use yafa_core::{IssueSeverity, LibraryIssue};

use crate::lettering::text;
use crate::library::describe_age;
use crate::state::{AppState, Message, ToastNotice};
use crate::theme::{
    active_green, danger_red, dialog_style, ghost_btn_style, text_muted, text_primary, warn_amber,
};
use crate::tooltip::tip;
use crate::view::{view_install_job, view_progress};
use crate::widgets::{caption, dot, label_btn, modal, section_divider, slim_scrollable, small_btn};

/// Older entries are forgotten.
const MAX_ENTRIES: usize = 200;

/// Something that takes a while. Installs are listed in [`AppState::installs`] until they end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Work {
    /// Slugs of the fonts.
    Move(Vec<String>),
    /// Slug of the font.
    Copy(String),
    Import,
    /// A download from a link, by its address.
    Link(String),
    Uninstall,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunningWork {
    pub work: Work,
    pub title: String,
    /// How far it is in words, and from 0 to 1. Not known for everything.
    pub progress: Option<(String, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    /// Done, but the user has to know something about it.
    Incomplete,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub outcome: Outcome,
    pub title: String,
    /// One thing per line.
    pub details: Vec<String>,
    /// In seconds since 1970.
    pub at: i64,
}

impl Entry {
    /// For the clipboard.
    fn as_text(&self) -> String {
        let mut lines = vec![self.title.clone()];
        lines.extend(self.details.iter().cloned());
        lines.join("\n")
    }
}

#[derive(Debug, Clone, Default)]
pub struct ActivityLog {
    pub running: Vec<RunningWork>,
    /// Oldest first.
    pub entries: Vec<Entry>,
    next_id: u64,
    /// Entries whose details are shown.
    opened: HashSet<u64>,
}

impl ActivityLog {
    pub(crate) fn start(&mut self, work: Work, title: String) {
        self.running.push(RunningWork {
            work,
            title,
            progress: None,
        });
    }

    pub(crate) fn set_progress(&mut self, work: &Work, detail: String, fraction: f32) {
        if let Some(running) = self.running.iter_mut().find(|r| r.work == *work) {
            running.progress = Some((detail, fraction));
        }
    }

    /// Work of the same kind is done in the order it was started.
    pub(crate) fn end(&mut self, work: &Work) {
        if let Some(place) = self.running.iter().position(|r| r.work == *work) {
            self.running.remove(place);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.opened.clear();
    }

    pub(crate) fn toggle(&mut self, id: u64) {
        if !self.opened.remove(&id) {
            self.opened.insert(id);
        }
    }

    pub(crate) fn text_of(&self, id: u64) -> Option<String> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(entry.as_text())
    }

    /// Work whose progress is known. It is shown above the fonts, like installs.
    pub(crate) fn in_progress(&self) -> impl Iterator<Item = (&RunningWork, &str, f32)> {
        self.running.iter().filter_map(|running| {
            let (detail, fraction) = running.progress.as_ref()?;
            Some((running, detail.as_str(), *fraction))
        })
    }
}

/// `subject: detail` for each of the notes.
pub(crate) fn note_lines<'a>(notes: impl IntoIterator<Item = &'a LibraryIssue>) -> Vec<String> {
    let line = |note: &LibraryIssue| format!("{}: {}", note.subject, note.detail);
    notes.into_iter().map(line).collect()
}

impl AppState {
    /// Adds something that is over to the history.
    pub(crate) fn log(&mut self, outcome: Outcome, title: impl Into<String>, details: Vec<String>) {
        let log = &mut self.activity;
        log.next_id += 1;
        log.entries.push(Entry {
            id: log.next_id,
            outcome,
            title: title.into(),
            details,
            at: self.now,
        });
        if log.entries.len() > MAX_ENTRIES {
            let oldest = log.entries.remove(0);
            log.opened.remove(&oldest.id);
        }
    }

    /// Shows a message, and keeps it in the history.
    pub(crate) fn notify_and_log(&mut self, toast: ToastNotice, details: Vec<String>) {
        let outcome = if toast.is_warning {
            Outcome::Incomplete
        } else {
            Outcome::Completed
        };
        self.log(outcome, toast.message.clone(), details);
        self.notify(toast);
    }

    /// Shows why something didn't work, and keeps it in the history.
    pub(crate) fn report_failure(&mut self, problem: impl Into<String>) {
        let problem = problem.into();
        self.log(Outcome::Failed, problem.clone(), Vec::new());
        self.notify(ToastNotice::warning(problem));
    }

    /// What was done with the library, and the notes about it.
    pub(crate) fn log_notice(&mut self, notice: &str, notes: &[LibraryIssue]) {
        let has_warning = notes
            .iter()
            .any(|note| note.severity == IssueSeverity::Warning);
        let outcome = if has_warning {
            Outcome::Incomplete
        } else {
            Outcome::Completed
        };
        self.log(outcome, notice, note_lines(notes));
    }
}

/// The window that opens with a click on the status in the sidebar.
pub(crate) fn view_activity(state: &AppState) -> Element<'_, Message> {
    let log = &state.activity;
    let header = row![
        text("Activity").size(20).color(text_primary()),
        space::horizontal(),
    ]
    .push((!log.entries.is_empty()).then(|| {
        tip(
            label_btn("Clear History", 11.0, text_primary(), 28.0)
                .on_press(Message::ClearActivity)
                .style(ghost_btn_style(false)),
            "Forget everything that is over. This doesn't undo it.",
        )
    }))
    .push(
        label_btn("✕", 14.0, text_muted(), 28.0)
            .padding([0, 9])
            .on_press(Message::ToggleActivity)
            .style(ghost_btn_style(false)),
    )
    .spacing(8)
    .align_y(Alignment::Center);

    let mut running = column![].spacing(8);
    let mut is_busy = false;
    for work in &log.running {
        is_busy = true;
        let (detail, fraction) = match &work.progress {
            Some((detail, fraction)) => (detail.as_str(), *fraction),
            None => ("Working…", 0.0),
        };
        running = running.push(view_progress(&work.title, fraction, detail, None));
    }
    for job in state.installs.iter().filter(|job| job.is_running()) {
        is_busy = true;
        running = running.push(view_install_job(job));
    }
    if state.is_syncing_catalog {
        is_busy = true;
        running = running.push(view_progress("Online font lists", 0.0, "Loading…", None));
    }

    // The keys keep the place in the list when something is added above.
    let entries = log.entries.iter().rev();
    let entries =
        entries.map(|entry| (entry.id, view_entry(entry, log.opened.contains(&entry.id))));
    let is_empty = log.entries.is_empty();
    let history: Element<'_, Message> = if is_empty {
        let hint = "Installs, moved fonts, imports and problems are listed here until you close \
                    Yafa.";
        text(hint).size(12).color(text_muted()).into()
    } else {
        keyed_column(entries).spacing(12).into()
    };
    let list = column![]
        .push(is_busy.then(|| column![caption("Now", 10.0), running].spacing(10)))
        .push(column![caption("History", 10.0), history].spacing(10))
        .spacing(22)
        .width(Length::Fill)
        .padding(Padding::ZERO.right(14));

    let content = column![header, section_divider(), slim_scrollable(list)]
        .spacing(16)
        .width(Length::Fill);
    let panel = container(content)
        .max_width(660)
        .max_height(560)
        .padding(24)
        .style(|_| dialog_style(None));
    modal(
        opaque(mouse_area(panel).on_press(Message::Noop)),
        Message::ToggleActivity,
    )
}

fn view_entry(entry: &Entry, is_open: bool) -> Element<'_, Message> {
    let (color, is_problem): (Color, bool) = match entry.outcome {
        Outcome::Completed => (active_green(), false),
        Outcome::Incomplete => (warn_amber(), true),
        Outcome::Failed => (danger_red(), true),
        Outcome::Cancelled => (text_muted(), false),
    };
    let title = column![
        text(&entry.title).size(12).color(text_primary()),
        text(describe_age(entry.at)).size(11).color(text_muted()),
    ]
    .spacing(2)
    .width(Length::Fill);
    let has_details = !entry.details.is_empty();
    let head = row![
        container(dot(7.0, color)).padding(Padding::ZERO.top(5)),
        title
    ]
    .push(has_details.then(|| {
        let label = if is_open { "Hide" } else { "Details" };
        small_btn(label, Message::ToggleActivityDetails(entry.id), false)
    }))
    .push(
        (is_problem || has_details)
            .then(|| small_btn("Copy", Message::CopyActivity(entry.id), false)),
    )
    .spacing(10);
    let details = (is_open && has_details).then(|| {
        let lines = entry.details.iter();
        let lines = lines.map(|line| text(line).size(12).color(text_muted()).into());
        column(lines).spacing(4).padding(Padding::ZERO.left(17))
    });
    column![head].push(details).spacing(6).into()
}
