//! Fonts that exist more than once: in several files of the library, or also in the system.
//! Each comes with a way to keep only one, which the user is asked about first.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use iced::widget::{column, container, mouse_area, opaque, row, space};
use iced::{Alignment, Element, Length, Padding};
use yafa_core::{ActiveSelection, FontBuild, IndexedFontFile, parse_font_file, slugify_family};
use yafa_os::{Removal, SystemFontEntry, SystemFontOrigin};

use crate::installs::plural;
use crate::lettering::text;
use crate::selection::ConfirmAction;
use crate::state::{AppEffect, AppState, LoadStatus, Message, NavView, ToastNotice};
use crate::theme::{
    bg_base, dialog_style, ghost_btn_style, text_muted, text_primary, tile_style, warn_amber,
};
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

/// How to keep only one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fix {
    /// The files in the system go to the Recycle Bin. The library gets what it doesn't have yet.
    KeepLibrary,
    /// These files in the library are deactivated.
    TurnOff(Vec<String>),
    /// Only the user can decide.
    ByHand,
}

/// A font of which there is more than one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Double {
    pub slug: String,
    pub name: String,
    pub kind: DoubleKind,
    /// One line for each style, and then how many more there are.
    pub styles: Vec<String>,
    pub fix: Fix,
}

/// Everything there is to compare.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AllFonts {
    /// The folder that the paths of the files start in.
    pub library: PathBuf,
    /// Slugs with names.
    pub families: Vec<(String, String)>,
    /// Only active ones. The others are in nobody's way.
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
pub(crate) struct Copy {
    pub(crate) path: PathBuf,
    /// Whether it is the only font in its file.
    is_alone: bool,
    build: FontBuild,
    style: String,
    version: Option<String>,
    /// For files outside of the library.
    system: Option<(SystemFontOrigin, Removal)>,
}

impl Copy {
    /// The only font in `path`.
    pub(crate) fn alone_in(path: &Path) -> Option<Self> {
        let mut fonts = read_copies(path, None, None);
        fonts.pop().filter(|font| font.is_alone)
    }

    /// Whether nothing is lost if this font is used instead of `other`.
    pub(crate) fn replaces(&self, other: &Self) -> bool {
        (self.is_other_format_of(other) || self.build.is_same_style(&other.build))
            && self.compare_version(other).is_ge()
    }

    /// Whether `other` is the same style in a version that is not newer.
    pub(crate) fn is_as_new_as(&self, other: &Self) -> bool {
        self.build.is_same_style(&other.build) && self.compare_version(other).is_ge()
    }

    /// Whether this is a variable font that includes `other`.
    fn is_other_format_of(&self, other: &Self) -> bool {
        self.build.is_variable() && !other.build.is_variable() && self.build.covers(&other.build)
    }

    /// Equal if one of them doesn't say.
    pub(crate) fn compare_version(&self, other: &Self) -> Ordering {
        match (&self.version, &other.version) {
            (Some(own), Some(other)) => version_key(own).cmp(&version_key(other)),
            _ => Ordering::Equal,
        }
    }

    /// Whether the user may move the file to the Recycle Bin.
    fn can_be_removed(&self) -> bool {
        let removal = self.system.map(|(_, removal)| removal);
        removal.is_some_and(|removal| removal != Removal::Never)
    }

    /// Fonts without a version come first.
    pub(crate) fn version_key(&self) -> Vec<u64> {
        self.version.as_deref().map(version_key).unwrap_or_default()
    }

    fn file_name(&self) -> String {
        let name = self.path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    fn describe(&self) -> String {
        let place = match self.system {
            None => "My Library",
            Some(_) => "System",
        };
        format!("{} in {place}", self.version_label())
    }

    fn describe_file(&self) -> String {
        format!("{} ({})", self.file_name(), self.version_label())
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

/// For putting versions in order. Fonts count like decimals, so 2.1 is newer than 2.015. If there
/// are three numbers, each counts alone.
fn version_key(version: &str) -> Vec<u64> {
    let is_number = |c: &char| c.is_ascii_digit() || *c == '.';
    let number: String = version.chars().take_while(is_number).collect();
    let parts: Vec<&str> = number.split('.').collect();
    let value = |digits: &str| digits.parse().unwrap_or(0);
    match parts[..] {
        [major, decimals] => {
            let decimals: String = decimals.chars().chain("000000".chars()).take(6).collect();
            vec![value(major), value(&decimals)]
        }
        [major] => vec![value(major), 0],
        _ => parts.into_iter().map(value).collect(),
    }
}

pub(crate) fn read_copies(
    path: &Path,
    slug: Option<&str>,
    system: Option<(SystemFontOrigin, Removal)>,
) -> Vec<Copy> {
    // Files that are gone or damaged are reported elsewhere.
    let fonts = parse_font_file(path).unwrap_or_default();
    let is_alone = fonts.len() == 1;
    fonts
        .into_iter()
        .filter(|font| slug.is_none_or(|slug| font.family_slug() == slug))
        .map(|font| Copy {
            path: path.to_path_buf(),
            is_alone,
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
    let double = |kind, styles: Vec<String>, unneeded: BTreeSet<String>| {
        (!styles.is_empty()).then(|| Double {
            slug: slug.to_string(),
            name: name.to_string(),
            kind,
            styles: shortened(styles),
            fix: if unneeded.is_empty() {
                Fix::ByHand
            } else {
                Fix::TurnOff(unneeded.into_iter().collect())
            },
        })
    };
    let mut listed = BTreeSet::new();
    let mut twice = Vec::new();
    let mut older = BTreeSet::new();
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

        // A file with several fonts can't be turned off for one of them, so it is the one to keep.
        let mut kept = same[0];
        for other in &same[1..] {
            let order = kept.is_alone.cmp(&other.is_alone).reverse();
            if order.then(kept.compare_version(other)).is_lt() {
                kept = other;
            }
        }
        let is_unneeded = |copy: &&&Copy| copy.is_alone && copy.path != kept.path;
        older.extend(same.iter().filter(is_unneeded).map(|copy| copy.file_name()));
    }
    let mut included_files = BTreeSet::new();
    let both = copies.iter().filter(|copy| copy.build.is_variable());
    let both = both.filter_map(|variable| {
        let included = copies
            .iter()
            .filter(|copy| variable.is_other_format_of(copy));
        let mut count = 0;
        for copy in included {
            count += 1;
            if copy.is_alone {
                included_files.insert(copy.file_name());
            }
        }
        let file = variable.path.file_name()?.to_string_lossy();
        (count > 0).then(|| format!("{file} includes {}", plural(count, "static file")))
    });
    let both = both.collect();
    [
        double(DoubleKind::TwiceInLibrary, twice, older),
        double(DoubleKind::BothFormats, both, included_files),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn in_both(slug: &str, name: &str, library: &[Copy], system: &[Copy]) -> Option<Double> {
    let mut styles = Vec::new();
    // Each with whether they are the same file.
    let mut pairs: Vec<(&Copy, &Copy, bool)> = Vec::new();
    for own in library {
        let others = system.iter().filter(|other| {
            other.build.is_same_style(&own.build) || other.build.covers(&own.build)
        });
        for other in others {
            let is_same = is_same_file(&own.path, &other.path);
            pairs.push((own, other, is_same));
            styles.push(if is_same {
                format!("{}: {} in both", own.style, own.version_label())
            } else {
                format!("{}: {}, {}", own.style, own.describe(), other.describe())
            });
        }
    }
    let are_same = pairs.iter().all(|(_, _, is_same)| *is_same);
    let can_remove_all = pairs.iter().all(|(_, other, _)| {
        // A replaced file goes away as a whole, with all fonts in it.
        let is_replaced = pairs.iter().any(|(own, replaced, is_same)| {
            replaced.path == other.path && (*is_same || other.is_alone && own.replaces(other))
        });
        is_replaced && other.can_be_removed()
    });
    let can_turn_off_all = pairs.iter().all(|(own, _, _)| {
        pairs.iter().any(|(turned_off, other, is_same)| {
            let has_all_of_it =
                own.build.is_same_style(&other.build) || other.is_other_format_of(own);
            turned_off.path == own.path && (*is_same || own.is_alone && has_all_of_it)
        })
    });
    let fix = if can_remove_all {
        Fix::KeepLibrary
    } else if can_turn_off_all {
        let files: BTreeSet<String> = pairs.iter().map(|(own, _, _)| own.file_name()).collect();
        Fix::TurnOff(files.into_iter().collect())
    } else {
        Fix::ByHand
    };
    (!styles.is_empty()).then(|| Double {
        slug: slug.to_string(),
        name: name.to_string(),
        kind: if are_same {
            DoubleKind::SameInSystem
        } else {
            DoubleKind::OtherVersionInSystem
        },
        styles: shortened(styles),
        fix,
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
    let mut can_move = true;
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
        can_move &= same
            .iter()
            .all(|copy| copy.is_alone && copy.can_be_removed());
        let files: Vec<String> = same.iter().map(|copy| copy.describe_file()).collect();
        styles.push(format!("{}: {}", copy.style, files.join(", ")));
    }
    (!styles.is_empty()).then(|| Double {
        slug: slug.to_string(),
        name: entries[0].family_name.clone(),
        kind: DoubleKind::TwiceInSystem,
        styles: shortened(styles),
        fix: if can_move {
            Fix::KeepLibrary
        } else {
            Fix::ByHand
        },
    })
}

/// Whether other apps get this file from the library.
fn is_file_active(state: &AppState, slug: &str, file: &str) -> bool {
    match state.yafa_state.active.get(slug) {
        Some(ActiveSelection::Mode(_)) => true,
        Some(ActiveSelection::Files(files)) => files.contains(file),
        None => false,
    }
}

impl AppState {
    pub(crate) fn look_for_doubles(&mut self, effects: &mut Vec<AppEffect>) {
        let Some(paths) = &self.paths else { return };
        let mut files = self.local_files_by_family.clone();
        for (slug, files) in &mut files {
            files.retain(|file| is_file_active(self, slug, &file.filename));
        }
        let fonts = AllFonts {
            library: paths.library.clone(),
            families: self
                .local_families
                .iter()
                .map(|family| (family.slug.clone(), family.name.clone()))
                .collect(),
            files,
            system: self.system_fonts.clone(),
        };
        effects.push(AppEffect::FindDoubles(Box::new(fonts)));
    }

    /// Looks again if they are shown somewhere, because fonts have been added, removed or
    /// (de)activated.
    pub(crate) fn refresh_doubles(&mut self, effects: &mut Vec<AppEffect>) {
        if self.doubles.is_some() || self.double_in_overview().is_some() {
            self.look_for_doubles(effects);
        }
    }

    pub(crate) fn doubles_found(&mut self, found: Vec<Double>) {
        if let Some(shown) = &mut self.shown_double {
            let is_same =
                |double: &&Double| (&double.slug, double.kind) == (&shown.slug, shown.kind);
            self.shown_double = found.iter().find(is_same).cloned();
        }
        if let Some(doubles) = &mut self.doubles {
            doubles.found = Some(found);
        }
    }

    /// What there is to say about the font in the overview.
    pub(crate) fn double_in_overview(&self) -> Option<&Double> {
        let slug = &self.drawer.as_ref()?.slug;
        self.shown_double
            .as_ref()
            .filter(|double| double.slug == *slug)
    }

    pub(crate) fn ask_to_resolve(&mut self, double: Double) {
        let is_shared = |font: &SystemFontEntry| {
            font.removal == Removal::NeedsAdmin && slugify_family(&font.family_name) == double.slug
        };
        let needs_admin = double.fix == Fix::KeepLibrary && self.system_fonts.iter().any(is_shared);
        if double.fix != Fix::ByHand {
            self.confirm = Some(ConfirmAction::Resolve {
                double: Box::new(double),
                needs_admin,
            });
        }
    }

    pub(crate) fn resolve_double(&mut self, double: Double, effects: &mut Vec<AppEffect>) {
        let Double {
            slug,
            name,
            fix,
            kind,
            ..
        } = double;
        match fix {
            Fix::KeepLibrary => self.move_system_fonts(vec![(slug, name)], true, effects),
            Fix::TurnOff(files) => {
                let is_other = |double: &Double| (&double.slug, double.kind) != (&slug, kind);
                if let Some(found) = self.doubles.as_mut().and_then(|d| d.found.as_mut()) {
                    found.retain(is_other);
                }
                self.shown_double.take_if(|double| !is_other(double));
                self.turn_off_files(&slug, &name, &files, effects);
            }
            Fix::ByHand => {}
        }
    }

    fn turn_off_files(
        &mut self,
        slug: &str,
        name: &str,
        files: &[String],
        effects: &mut Vec<AppEffect>,
    ) {
        let all = self.local_files_by_family.get(slug);
        let all = all.into_iter().flatten().map(|file| file.filename.clone());
        let active: BTreeSet<String> = all
            .filter(|file| is_file_active(self, slug, file))
            .collect();
        let left: BTreeSet<String> = active
            .iter()
            .filter(|file| !files.contains(file))
            .cloned()
            .collect();
        let count = active.len() - left.len();
        if count == 0 {
            return;
        }
        if left.is_empty() {
            self.yafa_state.active.remove(slug);
        } else {
            let left = ActiveSelection::Files(left);
            self.yafa_state.active.insert(slug.to_string(), left);
        }
        self.refresh_local_statuses();
        self.update_cards(effects);
        self.notify_undoable(format!("Deactivated {} of {name}.", plural(count, "file")));
        effects.push(AppEffect::SaveAndSyncActive);
    }

    pub(crate) fn show_double(&mut self, double: Double, effects: &mut Vec<AppEffect>) {
        let slug = double.slug.clone();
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
            if double.kind == DoubleKind::TwiceInSystem {
                NavView::System
            } else {
                NavView::MyLibrary
            },
            effects,
        );
        self.open_drawer(slug, effects);
        self.shown_double = Some(double);
        if self.drawer.is_none() {
            let hidden = "This font is hidden because you only show commercial-safe fonts.";
            self.notify(ToastNotice::warning(hidden));
        }
    }
}

/// What is wrong, and why.
fn title(kind: DoubleKind) -> (&'static str, &'static str) {
    match kind {
        DoubleKind::OtherVersionInSystem => (
            "Different versions in My Library and System",
            "Each app picks one of them, so texts can look different from app to app.",
        ),
        DoubleKind::SameInSystem => (
            "The same files in My Library and System",
            "One of them is enough.",
        ),
        DoubleKind::TwiceInLibrary => (
            "The same style in several files of My Library",
            "Only one file of each style is needed.",
        ),
        DoubleKind::BothFormats => (
            "Variable and static files of the same styles",
            "The variable font already has these styles, so apps list them twice.",
        ),
        DoubleKind::TwiceInSystem => (
            "Installed more than once in System",
            "Two installers may have brought the same font.",
        ),
    }
}

/// What the user is asked before a font is resolved: the question, what will happen, and the
/// button that does it.
pub(crate) fn question(double: &Double) -> (String, String, &'static str) {
    let name = &double.name;
    match &double.fix {
        Fix::KeepLibrary => {
            let (title, reason) = match double.kind {
                DoubleKind::TwiceInSystem => (
                    format!("Keep {name} only once?"),
                    "Yafa moves the newest version of each style to My Library and activates it.",
                ),
                DoubleKind::SameInSystem => (
                    format!("Keep {name} only in My Library?"),
                    "My Library has the same files as the system.",
                ),
                _ => (
                    format!("Keep {name} only in My Library?"),
                    "My Library has the same or a newer version of these styles.",
                ),
            };
            let detail = format!(
                "{reason} The files in the system go to the Recycle Bin. If there are styles that \
                 only the system has, they are moved to My Library first. Your apps keep the font."
            );
            (title, detail, "Move to Recycle Bin")
        }
        Fix::TurnOff(files) => {
            let (title, reason) = match double.kind {
                DoubleKind::BothFormats => (
                    format!("Use only the variable font of {name}?"),
                    "It already has the styles of the static files.",
                ),
                DoubleKind::TwiceInLibrary => (
                    format!("Use only one file for each style of {name}?"),
                    "The newest one stays active.",
                ),
                _ => (
                    format!("Use {name} from your system?"),
                    "Yafa can't remove the files in the system, or they are newer. Your apps will \
                     use those.",
                ),
            };
            const MAX_LISTED: usize = 6;
            let mut list = files[..files.len().min(MAX_LISTED)].join(", ");
            if files.len() > MAX_LISTED {
                list.push_str(&format!(" and {} more", files.len() - MAX_LISTED));
            }
            let detail = format!(
                "{reason}\n\nThese files in My Library will be deactivated: {list}.\n\nNothing is deleted, and you can \
                 undo this with Ctrl+Z."
            );
            (title, detail, "Deactivate")
        }
        Fix::ByHand => (
            format!("{name} is there more than once"),
            String::new(),
            "OK",
        ),
    }
}

/// Says in the overview what is wrong with the font, if the user comes from the list.
pub(crate) fn view_double_note<'a>(state: &'a AppState) -> Option<Element<'a, Message>> {
    let double = state.double_in_overview()?;
    let (label, hint) = title(double.kind);
    let lines = std::iter::once(hint).chain(double.styles.iter().map(String::as_str));
    let lines = lines.map(|line| text(line).size(11).color(text_muted()).into());
    let content = row![
        column![
            text(format!("Duplicate: {label}"))
                .size(12)
                .color(warn_amber()),
            column(lines).spacing(2)
        ]
        .spacing(4)
        .width(Length::Fill)
    ]
    .push(view_fix(state, double))
    .spacing(12)
    .align_y(Alignment::Center);
    let content = container(content).padding([10, 14]).width(Length::Fill);
    Some(
        content
            .style(|_| tile_style(bg_base(), warn_amber()))
            .into(),
    )
}

/// The button that resolves it, or why there is none.
fn view_fix<'a>(state: &AppState, double: &Double) -> Element<'a, Message> {
    let note = |note: &'static str| text(note).size(11).color(text_muted());
    if state.copying_system_fonts.contains(&double.slug) {
        note("Moving…").into()
    } else if double.fix == Fix::ByHand {
        let is_in_library = matches!(
            double.kind,
            DoubleKind::TwiceInLibrary | DoubleKind::BothFormats
        );
        note(if is_in_library {
            "Open the font and deactivate the files you don't need."
        } else {
            "Remove one of them by hand, in the font settings of your system."
        })
        .width(Length::Fixed(190.0))
        .into()
    } else {
        let resolve = Message::ResolveDouble(Box::new(double.clone()));
        small_btn("Resolve…", resolve, true)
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
            let intro = note(
                "Your other apps get these fonts more than once, so they may list a style twice or \
                 use the wrong version. “Resolve…” explains what it will do before anything \
                 changes. Files that aren't active are left out, because they do no harm.",
            );
            let groups = found.chunk_by(|a, b| a.kind == b.kind).map(|group| {
                let (label, hint) = title(group[0].kind);
                column![
                    caption(label, 10.0),
                    note(hint),
                    column(group.iter().map(|double| view_double(state, double))).spacing(12)
                ]
                .spacing(8)
                .into()
            });
            column![intro, column(groups).spacing(24)]
                .spacing(20)
                .into()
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

fn view_double<'a>(state: &AppState, double: &'a Double) -> Element<'a, Message> {
    let styles = double.styles.iter();
    let styles = styles.map(|line| text(line).size(11).color(text_muted()).into());
    let show = Message::ShowDouble(Box::new(double.clone()));
    row![
        column![
            text(&double.name).size(13).color(text_primary()),
            column(styles).spacing(2)
        ]
        .spacing(4)
        .width(Length::Fill),
        small_btn("Show", show, false),
        view_fix(state, double),
    ]
    .spacing(8)
    .into()
}

#[cfg(test)]
mod tests {
    use super::{short_version, version_key};

    #[test]
    fn versions_are_shown_without_the_tools_that_made_them() {
        let short = |text| short_version(text).unwrap_or_default();
        assert_eq!(short("Version 4.001;PS 004.001;hotconv 1.0.88"), "4.001");
        assert_eq!(short("3.19"), "3.19");
        assert_eq!(short("Version "), "");
    }

    #[test]
    fn newer_versions_are_recognized() {
        let is_newer = |a, b| version_key(a) > version_key(b);
        assert!(is_newer("2.1", "2.015"));
        assert!(is_newer("3.10.0", "3.9.1"));
        assert!(is_newer("2.304; ttfautohint", "2.3"));
        assert_eq!(version_key("1.000"), version_key("1"));
    }
}
