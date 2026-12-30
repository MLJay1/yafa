//! Fonts that exist more than once: in several files of the library, or also in the system.
//! Nothing is changed here, only shown.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use iced::widget::{column, container, mouse_area, opaque, row, space};
use iced::{Alignment, Element, Length, Padding};
use yafa_core::{FontBuild, IndexedFontFile, parse_font_file, slugify_family};
use yafa_os::{Removal, SystemFontEntry, SystemFontOrigin};

use crate::installs::plural;
use crate::lettering::text;
use crate::state::{AppEffect, AppState, LoadStatus, Message, NavView, ToastNotice};
use crate::theme::{dialog_style, ghost_btn_style, text_muted, text_primary};
use crate::tooltip::tip;
use crate::widgets::{caption, label_btn, modal, section_divider, slim_scrollable, small_btn};

/// Styles listed for one font. A family can have hundreds of files.
const MAX_STYLES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DoubleKind {
    /// In the library and also in the system, not as the same file.
    OtherVersionInSystem,
    /// The same file is in the library and in the system.
    SameInSystem,
    /// The same style is in several files of the library.
    TwiceInLibrary,
    /// The library has a variable font and static ones that it includes.
    BothFormats,
    /// Several files outside of the library have the same style.
    TwiceInSystem,
}

/// A font of which there is more than one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Double {
    pub slug: String,
    pub name: String,
    pub kind: DoubleKind,
    /// One line for each style, and then how many more there are.
    pub styles: Vec<String>,
    /// Moving the font to the library solves it.
    pub can_move: bool,
}

/// Everything there is to compare.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AllFonts {
    /// The folder that the paths of the files start in.
    pub library: PathBuf,
    /// Slugs with names.
    pub families: Vec<(String, String)>,
    pub files: HashMap<String, Vec<IndexedFontFile>>,
    pub system: Vec<SystemFontEntry>,
}

/// The window with the list, while it is open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Doubles {
    /// None until the search is over.
    pub found: Option<Vec<Double>>,
}

/// One font in a file.
struct Copy {
    path: PathBuf,
    build: FontBuild,
    style: String,
    version: Option<String>,
    /// For files outside of the library.
    system: Option<(SystemFontOrigin, Removal)>,
}

impl Copy {
    fn describe(&self) -> String {
        let place = match self.system {
            None => "My Library",
            Some(_) => "System",
        };
        format!("{} in {place}", self.version_label())
    }

    fn describe_file(&self) -> String {
        let file = self.path.file_name().unwrap_or_default().to_string_lossy();
        format!("{file} ({})", self.version_label())
    }

    fn version_label(&self) -> String {
        match &self.version {
            Some(version) => format!("version {version}"),
            None => "no version".to_string(),
        }
    }
}

/// Fonts say things like "Version 4.001;PS 004.001;hotconv 1.0.88".
fn short_version(version: &str) -> Option<String> {
    let version = version.split(';').next().unwrap_or_default().trim();
    let version = version.strip_prefix("Version").unwrap_or(version).trim();
    (!version.is_empty()).then(|| version.chars().take(24).collect())
}

fn read_copies(
    path: &Path,
    slug: Option<&str>,
    system: Option<(SystemFontOrigin, Removal)>,
) -> Vec<Copy> {
    // Files that are gone or damaged are reported elsewhere.
    let fonts = parse_font_file(path).unwrap_or_default().into_iter();
    fonts
        .filter(|font| slug.is_none_or(|slug| font.family_slug() == slug))
        .map(|font| Copy {
            path: path.to_path_buf(),
            build: FontBuild::of(&font),
            style: font.subfamily_name.clone(),
            version: font.version.as_deref().and_then(short_version),
            system,
        })
        .collect()
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    let size = |path: &Path| fs::metadata(path).map(|file| file.len()).ok();
    size(a).is_some() && size(a) == size(b) && fs::read(a).ok() == fs::read(b).ok()
}

/// Whether it is worth reading the files of a family again. The index knows too little to be
/// sure, but reading everything would take long.
fn may_have_doubles(files: &[IndexedFontFile]) -> bool {
    let variable = files.iter().filter(|file| file.is_variable).count();
    let mut seen = BTreeSet::new();
    let is_new = |file: &IndexedFontFile| {
        let style = file.subfamily.to_lowercase();
        seen.insert((style, file.weight, file.style.as_str(), file.is_variable))
    };
    (variable > 0 && variable < files.len()) || !files.iter().all(is_new)
}

/// Looks for fonts that exist more than once. Reads only the files that could be such fonts.
pub fn find_doubles(fonts: &AllFonts) -> Vec<Double> {
    let mut in_system: BTreeMap<String, Vec<&SystemFontEntry>> = BTreeMap::new();
    for entry in &fonts.system {
        let slug = slugify_family(&entry.family_name);
        in_system.entry(slug).or_default().push(entry);
    }

    let mut found = Vec::new();
    for (slug, name) in &fonts.families {
        let files = fonts.files.get(slug).map(Vec::as_slice).unwrap_or_default();
        let entries = in_system.remove(slug).unwrap_or_default();
        if entries.is_empty() && !may_have_doubles(files) {
            continue;
        }
        let library: Vec<Copy> = files
            .iter()
            .flat_map(|file| read_copies(&fonts.library.join(&file.rel_path), None, None))
            .collect();
        found.extend(in_library(slug, name, &library));
        found.extend(in_both(slug, name, &library, &read_system(slug, &entries)));
    }
    for (slug, entries) in &in_system {
        found.extend(only_in_system(slug, entries));
    }
    found.sort_by(|a, b| (a.kind, &a.slug).cmp(&(b.kind, &b.slug)));
    found
}

fn read_system(slug: &str, entries: &[&SystemFontEntry]) -> Vec<Copy> {
    // A collection has an entry for each of its fonts.
    let files: BTreeMap<&Path, _> = entries
        .iter()
        .map(|entry| (entry.path.as_path(), (entry.origin, entry.removal)))
        .collect();
    files
        .into_iter()
        .flat_map(|(path, system)| read_copies(path, Some(slug), Some(system)))
        .collect()
}

/// Lines about `styles`, but not too many.
fn shortened(styles: Vec<String>) -> Vec<String> {
    let more = styles.len().saturating_sub(MAX_STYLES);
    let mut lines: Vec<String> = styles.into_iter().take(MAX_STYLES).collect();
    if more > 0 {
        lines.push(format!("and {}", plural(more, "more style")));
    }
    lines
}

fn in_library(slug: &str, name: &str, copies: &[Copy]) -> Vec<Double> {
    let double = |kind, styles: Vec<String>| {
        (!styles.is_empty()).then(|| Double {
            slug: slug.to_string(),
            name: name.to_string(),
            kind,
            styles: shortened(styles),
            can_move: false,
        })
    };
    let mut listed = BTreeSet::new();
    let mut twice = Vec::new();
    for (idx, copy) in copies.iter().enumerate() {
        let same: Vec<&Copy> = copies[idx..]
            .iter()
            .filter(|other| other.build.is_same_style(&copy.build))
            .collect();
        let paths: BTreeSet<&Path> = same.iter().map(|copy| copy.path.as_path()).collect();
        if paths.len() < 2 || !listed.insert(copy.path.as_path()) {
            continue;
        }
        listed.extend(paths);
        let files: Vec<String> = same.iter().map(|copy| copy.describe_file()).collect();
        twice.push(format!("{}: {}", copy.style, files.join(", ")));
    }
    let both = copies.iter().filter(|copy| copy.build.is_variable());
    let both = both.filter_map(|variable| {
        let included = copies
            .iter()
            .filter(|copy| !copy.build.is_variable() && variable.build.covers(&copy.build));
        let count = included.count();
        let file = variable.path.file_name()?.to_string_lossy();
        (count > 0).then(|| format!("{file} includes {}", plural(count, "static file")))
    });
    let both = both.collect();
    [
        double(DoubleKind::TwiceInLibrary, twice),
        double(DoubleKind::BothFormats, both),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn in_both(slug: &str, name: &str, library: &[Copy], system: &[Copy]) -> Option<Double> {
    let mut styles = Vec::new();
    let mut are_same = true;
    let mut can_move = true;
    for own in library {
        let others = system.iter().filter(|other| {
            other.build.is_same_style(&own.build) || other.build.covers(&own.build)
        });
        for other in others {
            let is_same = is_same_file(&own.path, &other.path);
            are_same &= is_same;
            can_move &= other
                .system
                .is_some_and(|(_, removal)| removal != Removal::Never);
            styles.push(if is_same {
                format!("{}: {}", own.style, own.version_label())
            } else {
                format!("{}: {}, {}", own.style, own.describe(), other.describe())
            });
        }
    }
    (!styles.is_empty()).then(|| Double {
        slug: slug.to_string(),
        name: name.to_string(),
        kind: if are_same {
            DoubleKind::SameInSystem
        } else {
            DoubleKind::OtherVersionInSystem
        },
        styles: shortened(styles),
        can_move: are_same && can_move,
    })
}

fn only_in_system(slug: &str, entries: &[&SystemFontEntry]) -> Option<Double> {
    // What came with the system is none of the user's business.
    let is_users = |entry: &&SystemFontEntry| entry.origin == SystemFontOrigin::UserInstalled;
    let paths: BTreeSet<&Path> = entries.iter().map(|entry| entry.path.as_path()).collect();
    if paths.len() < 2 || !entries.iter().any(is_users) {
        return None;
    }
    let mut looks = BTreeSet::new();
    let is_new = |entry: &&SystemFontEntry| {
        let style = entry.subfamily_name.to_lowercase();
        looks.insert((style, entry.weight, entry.style.as_str(), entry.is_variable))
    };
    if entries.iter().all(is_new) {
        return None;
    }

    let copies = read_system(slug, entries);
    let mut listed: BTreeSet<&Path> = BTreeSet::new();
    let mut styles = Vec::new();
    for (idx, copy) in copies.iter().enumerate() {
        let same: Vec<&Copy> = copies[idx..]
            .iter()
            .filter(|other| other.build.is_same_style(&copy.build))
            .collect();
        let paths: BTreeSet<&Path> = same.iter().map(|copy| copy.path.as_path()).collect();
        let by_user = same.iter().any(|copy| {
            copy.system
                .is_some_and(|(origin, _)| origin == SystemFontOrigin::UserInstalled)
        });
        if paths.len() < 2 || !by_user || !listed.insert(copy.path.as_path()) {
            continue;
        }
        listed.extend(paths);
        let files: Vec<String> = same.iter().map(|copy| copy.describe_file()).collect();
        styles.push(format!("{}: {}", copy.style, files.join(", ")));
    }
    (!styles.is_empty()).then(|| Double {
        slug: slug.to_string(),
        name: entries[0].family_name.clone(),
        kind: DoubleKind::TwiceInSystem,
        styles: shortened(styles),
        can_move: false,
    })
}

impl AppState {
    pub(crate) fn look_for_doubles(&mut self, effects: &mut Vec<AppEffect>) {
        let Some(paths) = &self.paths else { return };
        let fonts = AllFonts {
            library: paths.library.clone(),
            families: self
                .local_families
                .iter()
                .map(|family| (family.slug.clone(), family.name.clone()))
                .collect(),
            files: self.local_files_by_family.clone(),
            system: self.system_fonts.clone(),
        };
        self.doubles.get_or_insert_default();
        effects.push(AppEffect::FindDoubles(Box::new(fonts)));
    }

    /// Looks again if the window is open, because fonts have been added or removed.
    pub(crate) fn refresh_doubles(&mut self, effects: &mut Vec<AppEffect>) {
        if self.doubles.is_some() {
            self.look_for_doubles(effects);
        }
    }

    pub(crate) fn show_double(
        &mut self,
        slug: String,
        is_in_library: bool,
        effects: &mut Vec<AppEffect>,
    ) {
        self.doubles = None;
        self.show_settings = false;
        self.close_drawer();
        if self.drawer.is_some() {
            // It has unsaved changes.
            return;
        }
        // Only fonts in the current list can be opened.
        self.search_query.clear();
        self.filters.clear();
        self.select_view(
            if is_in_library {
                NavView::MyLibrary
            } else {
                NavView::System
            },
            effects,
        );
        self.open_drawer(slug, effects);
        if self.drawer.is_none() {
            let hidden = "This font is hidden because you only show commercial-safe fonts.";
            self.notify(ToastNotice::warning(hidden));
        }
    }
}

fn title(kind: DoubleKind) -> (&'static str, &'static str) {
    match kind {
        DoubleKind::OtherVersionInSystem => (
            "Different files in My Library and System",
            "While both are active, each app picks one of them. Uninstall the one you don't want: \
             here in My Library, or in the font settings of your system.",
        ),
        DoubleKind::SameInSystem => (
            "Same files in My Library and System",
            "The files in the system are not needed. “Move to My Library…” puts them in the \
             Recycle Bin. What came with your system has to stay there.",
        ),
        DoubleKind::TwiceInLibrary => (
            "Same style more than once in My Library",
            "Open the font to choose which of its files are active.",
        ),
        DoubleKind::BothFormats => (
            "Variable and static in My Library",
            "The variable font already has these styles. Open the font to choose which of its \
             files are active.",
        ),
        DoubleKind::TwiceInSystem => (
            "Installed more than once in System",
            "Two installers may have brought the same font.",
        ),
    }
}

pub(crate) fn view_doubles<'a>(state: &'a AppState, doubles: &'a Doubles) -> Element<'a, Message> {
    let header = row![
        text("Duplicate Fonts").size(20).color(text_primary()),
        space::horizontal(),
        label_btn("✕", 14.0, text_muted(), 28.0)
            .padding([0, 9])
            .on_press(Message::CloseDoubles)
            .style(ghost_btn_style(false)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let note = |note: &'static str| text(note).size(12).color(text_muted());
    let is_scanning = state.system_fonts_status == LoadStatus::Loading;
    let list: Element<'_, Message> = match &doubles.found {
        None => note("Comparing your fonts…").into(),
        Some(_) if is_scanning => note("Reading the fonts of your system…").into(),
        Some(found) if found.is_empty() => {
            note("Every font is there only once. Nothing to do.").into()
        }
        Some(found) => {
            let groups = found.chunk_by(|a, b| a.kind == b.kind).map(|group| {
                let (label, hint) = title(group[0].kind);
                column![
                    caption(label, 10.0),
                    note(hint),
                    column(group.iter().map(view_double)).spacing(12)
                ]
                .spacing(8)
                .into()
            });
            column(groups).spacing(24).into()
        }
    };
    let list = container(list)
        .width(Length::Fill)
        .padding(Padding::ZERO.right(14));
    let content = column![header, section_divider(), slim_scrollable(list)]
        .spacing(16)
        .width(Length::Fill);
    let panel = container(content)
        .max_width(720)
        .max_height(600)
        .padding(24)
        .style(|_| dialog_style(None));
    modal(
        opaque(mouse_area(panel).on_press(Message::Noop)),
        Message::CloseDoubles,
    )
}

fn view_double(double: &Double) -> Element<'_, Message> {
    let styles = double.styles.iter();
    let styles = styles.map(|line| text(line).size(11).color(text_muted()).into());
    let show = Message::ShowDouble {
        slug: double.slug.clone(),
        is_in_library: double.kind != DoubleKind::TwiceInSystem,
    };
    let move_btn = double.can_move.then(|| {
        let font = (double.slug.clone(), double.name.clone());
        tip(
            small_btn("Move to My Library…", Message::MoveDouble(font), false),
            "Keep the files in My Library and remove the ones in the system",
        )
    });
    row![
        column![
            text(&double.name).size(13).color(text_primary()),
            column(styles).spacing(2)
        ]
        .spacing(4)
        .width(Length::Fill)
    ]
    .push(move_btn)
    .push(small_btn("Show", show, false))
    .spacing(8)
    .into()
}

#[cfg(test)]
mod tests {
    use super::short_version;

    #[test]
    fn versions_are_shown_without_the_tools_that_made_them() {
        let short = |text| short_version(text).unwrap_or_default();
        assert_eq!(short("Version 4.001;PS 004.001;hotconv 1.0.88"), "4.001");
        assert_eq!(short("3.19"), "3.19");
        assert_eq!(short("Version "), "");
    }
}
