//! Everything that changes which fonts there are: installs, imports, uninstalls, online catalogs
//! and the library folder itself.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use yafa_core::{
    ActiveMode, ActiveSelection, CollisionPolicy, ExportReport, LibraryIssue, YafaState,
    slugify_family,
};
use yafa_os::{Removal, SystemFontEntry, SystemFontOrigin};
use yafa_sources::{
    DownloadProgress, FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind,
};

use super::{
    AppEffect, AppState, CHECKING_LIBRARY, CatalogSyncResult, LibrarySnapshot, LoadStatus, NavView,
    PendingCollision, REFRESHING, SWITCHING_LIBRARY, SamplePreset, Screen, SyncScope, ToastNotice,
    default_sort_for_view,
};
use crate::activity::{Outcome, Work, note_lines};
use crate::edits::UndoStep;
use crate::installs::{InstallEnd, InstallJob, InstallStatus, listed, plural};
use crate::library::{MoveReport, Rebuild, SystemFamily, UninstallReport};
use crate::selection::{ConfirmAction, active_label, name_or_count};
use crate::watcher::is_managed_drop_source;

impl AppState {
    /// How many lines the running and failed installs and other work with known progress take.
    /// Waiting installs share a line.
    pub(crate) fn install_lines(&self) -> usize {
        let is_waiting = |job: &&InstallJob| job.status == InstallStatus::Waiting;
        let waiting = self.installs.iter().filter(is_waiting).count();
        let others = self.activity.in_progress().count();
        self.installs.len() - waiting + waiting.min(1) + others
    }

    pub fn install_job(&self, slug: &str) -> Option<&InstallJob> {
        self.installs.iter().find(|job| job.slug == slug)
    }

    /// Whether `snapshot` is of the library that is open or being opened.
    pub(super) fn is_current_library(&self, snapshot: &LibrarySnapshot) -> bool {
        self.switching_to
            .as_ref()
            .or(self.paths.as_ref().map(|paths| &paths.root))
            .is_none_or(|root| *root == snapshot.paths.root)
    }

    /// Lets go of everything that belongs to the current library before another one is opened.
    pub(super) fn leave_library(&mut self) {
        self.yafa_state = YafaState::default();
        self.edits.discard(&self.yafa_state);
        self.undo_stack.clear();
        self.context_menu = None;
        self.drawer = None;
        self.color_panel = None;
        self.active_preview = None;
        self.compare_items.clear();
        self.show_compare = false;
        self.confirm = None;
        self.toast = None;
        self.selected_collection = None;
        self.renaming_collection = None;
        self.doubles = None;
        self.shown_double = None;
        self.link_import = None;
        // Their fonts were meant for this library.
        let is_link = |work: &Work| matches!(work, Work::Link(_));
        self.activity
            .running
            .retain(|running| !is_link(&running.work));
        self.favorites_only = false;
        self.clear_selection();
        self.pending_collisions.clear();
        self.snoozed_collisions.clear();
        self.library_problem = None;
        self.library_issues.clear();
        self.fonts_in_use.clear();
        self.missing_active.clear();
        self.local_families.clear();
        self.local_preview_files.clear();
        self.local_files_by_family.clear();
        self.activation_problem = None;
        self.sample_text.clear();
        self.sample_preset = SamplePreset::Names;
        self.specimens.clear();
        self.in_flight_renders.clear();
        self.failed_previews.clear();
        self.dropped_paths.clear();
        self.copying_system_fonts.clear();
        self.looked_up_details.clear();
        self.rediscovering = None;
        self.font_updates.clear();
        self.updates_dismissed = false;
        self.has_checked_updates = false;
        self.checking_update = None;
        self.is_checking_library = false;
        self.bump_render_epoch();
        self.library_loading = true;
        self.refresh_local_statuses();
        self.rebuild_filtered_cards();
    }

    /// Lists the install and starts it, unless it is running already.
    pub(crate) fn start_install(
        &mut self,
        slug: String,
        name: String,
        offer: FontSourceOffer,
        rebuild: Option<Rebuild>,
    ) -> Option<AppEffect> {
        if self.install_job(&slug).is_some_and(InstallJob::is_running) {
            return None;
        }
        self.installs.retain(|job| job.slug != slug);
        self.installs.push(InstallJob {
            slug: slug.clone(),
            name: name.clone(),
            offer: offer.clone(),
            rebuild,
            status: InstallStatus::Waiting,
        });
        self.refresh_selection_summary();
        Some(AppEffect::InstallOffer {
            slug,
            name,
            offer,
            rebuild,
            activate_on_install: self.yafa_state.preferences.activate_on_install,
        })
    }

    /// Takes over a newly read library, keeping edits it doesn't contain yet.
    pub(super) fn show_library(&mut self, snap: LibrarySnapshot, effects: &mut Vec<AppEffect>) {
        self.library_problem = snap.problem;
        self.backup_age = snap.backup_age;
        self.confirm_start_fresh = false;
        self.library_issues.retain(|issue| issue.is_event);
        if let Some(notice) = &snap.notice {
            let events: Vec<LibraryIssue> =
                snap.issues.iter().filter(|n| n.is_event).cloned().collect();
            self.log_notice(notice, &events);
        }
        self.add_issues(snap.issues);
        for collision in snap.collisions {
            if self.snoozed_collisions.contains(&collision.incoming_source) {
                continue;
            }
            let already = self.pending_collisions.iter().any(|existing| {
                existing.collision.incoming_source == collision.incoming_source
                    && existing.collision.target_path == collision.target_path
            });
            if !already {
                let settle_in_place =
                    is_managed_drop_source(&collision.incoming_source, &snap.paths);
                self.pending_collisions.push(PendingCollision {
                    collision,
                    settle_in_place,
                });
            }
        }
        self.missing_active = snap.missing_active;
        self.switching_to = None;
        self.paths = Some(snap.paths);
        let colors = self.canvas_colors();
        self.yafa_state = self
            .edits
            .rebase(snap.state, snap.saved_revision, &self.yafa_state);
        self.commercial_safe_only = self.yafa_state.preferences.commercial_safe_only;
        let mut changed_local_slugs = HashSet::new();
        let mut needs_render = self.local_files_by_family != snap.local_files_by_family;
        if needs_render {
            // Repaired or overwritten local fonts should be retried on the next render.
            for (slug, files) in &snap.local_files_by_family {
                if self.local_files_by_family.get(slug) != Some(files) {
                    changed_local_slugs.insert(slug.clone());
                    if let Some(paths) = &self.paths {
                        for file in files {
                            self.failed_previews.remove(&super::PreviewFont::local(
                                paths.library.join(&file.rel_path),
                            ));
                        }
                    }
                }
            }
        }
        match &self.yafa_state.preferences.sample_text {
            Some(sample) => {
                needs_render |= self.sample_text != *sample;
                self.sample_text = sample.clone();
                self.sample_preset = SamplePreset::Custom;
            }
            None if self.sample_preset == SamplePreset::Custom => {
                needs_render |= !self.sample_text.is_empty();
                self.sample_text.clear();
                self.sample_preset = SamplePreset::Names;
            }
            None => {}
        }
        self.local_families = snap.local_families;
        self.local_preview_files = snap.local_preview_files;
        self.local_files_by_family = snap.local_files_by_family;
        let is_known = |slug| self.font_updates.contains_key(slug);
        self.updates_dismissed &= snap.font_updates.keys().all(is_known);
        self.font_updates = snap.font_updates;
        self.refresh_compared_files(&changed_local_slugs, effects);
        self.refresh_edited_preview(&changed_local_slugs, effects);
        self.refresh_local_statuses();
        let drawer_files_changed = self
            .drawer
            .as_ref()
            .is_some_and(|d| changed_local_slugs.contains(&d.slug));
        self.refresh_drawer_files(drawer_files_changed, effects);
        if let Some(notice) = snap.notice {
            self.notify(ToastNotice::info(notice));
        } else if [SWITCHING_LIBRARY, CHECKING_LIBRARY]
            .map(Some)
            .contains(&self.status_banner.as_deref())
        {
            self.status_banner = None;
        }

        // With the library on screen, the rest can follow.
        if self.catalog_status == LoadStatus::NotStarted {
            self.catalog_status = LoadStatus::Loading;
            effects.push(AppEffect::LoadCatalog);
            if self.app_updates.check {
                effects.push(AppEffect::CheckAppVersion { is_asked: false });
            }
        }
        if self.system_fonts_status == LoadStatus::NotStarted {
            self.system_fonts_status = LoadStatus::Loading;
            effects.push(AppEffect::ScanSystemFonts);
        }
        self.pick_start_view();
        if needs_render {
            self.bump_render_epoch();
        }
        self.update_cards(effects);
        // The colors of previews can have been changed on another computer.
        if self.canvas_colors() != colors {
            effects.extend(self.render_everything_again());
        }
        self.fill_missing_details(effects);
        self.check_all_for_updates(effects);
    }

    fn add_issues(&mut self, issues: impl IntoIterator<Item = LibraryIssue>) {
        for issue in issues {
            if !self.library_issues.contains(&issue) {
                self.library_issues.push(issue);
            }
        }
    }

    /// Someone with an empty library starts with the online fonts, once there are any.
    pub(super) fn pick_start_view(&mut self) {
        if !self.choose_start_view || self.library_loading {
            return;
        }
        if !self.local_families.is_empty() {
            self.choose_start_view = false;
        } else if !self.online_families.is_empty() {
            self.choose_start_view = false;
            self.active_view = NavView::BrowseOnline;
            if !self.sort_order_custom {
                self.sort_order = default_sort_for_view(NavView::BrowseOnline);
            }
        }
    }

    pub(super) fn show_catalog(&mut self, families: Vec<MergedCatalogFamily>) {
        self.catalog_status = LoadStatus::Done;
        self.online_families = families;
        self.looked_up_details.clear();
        self.refresh_local_statuses();
        self.pick_start_view();
        self.rebuild_filtered_cards();
    }

    /// Font lists are renewed once per start if they are missing or older than a week.
    pub(super) fn sync_outdated_catalogs(&mut self) -> Option<AppEffect> {
        if self.is_syncing_catalog {
            return None;
        }
        self.is_syncing_catalog = true;
        self.has_tried_catalogs = true;
        Some(AppEffect::SyncCatalog(SyncScope::Outdated))
    }

    pub(crate) fn refresh_local_statuses(&mut self) {
        let local_slugs: HashSet<&str> = self
            .local_families
            .iter()
            .map(|f| f.slug.as_str())
            .collect();
        for online in &mut self.online_families {
            online.local_status = if !local_slugs.contains(online.slug.as_str()) {
                LocalStatus::NotInstalled
            } else if self.yafa_state.active.contains_key(&online.slug) {
                LocalStatus::Active
            } else {
                LocalStatus::InLibrary
            };
        }
    }

    pub(super) fn onboarding_path_changed(&mut self, path: String) {
        if let Screen::Onboarding {
            folder_input,
            error,
        } = &mut self.screen
        {
            *folder_input = path;
            *error = None;
        }
    }

    pub(super) fn folder_picked(&mut self, folder: PathBuf) {
        if let Screen::Onboarding {
            folder_input,
            error,
        } = &mut self.screen
        {
            *folder_input = folder.to_string_lossy().into_owned();
            *error = None;
        }
    }

    pub(super) fn confirm_onboarding(&mut self, effects: &mut Vec<AppEffect>) {
        if let Screen::Onboarding {
            folder_input,
            error,
        } = &mut self.screen
        {
            let trimmed = folder_input.trim();
            if trimmed.is_empty() {
                *error = Some("Please choose a valid library folder.".to_string());
            } else {
                let chosen = PathBuf::from(trimmed);
                self.screen = Screen::Workspace;
                self.library_loading = true;
                effects.push(AppEffect::BootstrapLibrary(chosen));
                effects.push(AppEffect::FocusSearchInput);
            }
        }
    }

    /// The button in a toast takes back what that toast is about.
    pub(super) fn trigger_undo(&mut self, effects: &mut Vec<AppEffect>) {
        let step = self.toast.take().and_then(|toast| toast.undo);
        if let Some(step) = step.and_then(|id| self.undo_stack.take(id)) {
            self.revert(&step, effects);
        }
    }

    /// Whether Ctrl+Z is about the library right now, and not about a dialog in front of it.
    pub(super) fn can_undo_here(&self) -> bool {
        let is_editing_details = self.drawer.as_ref().is_some_and(|d| d.editor.is_some());
        self.screen == Screen::Workspace
            && self.confirm.is_none()
            && self.pending_collisions.is_empty()
            && self.color_panel.is_none()
            && !self.show_settings
            && !self.show_shortcuts
            && !self.has_window_open()
            && !self.show_compare
            && !is_editing_details
    }

    pub(super) fn undo_last(&mut self, effects: &mut Vec<AppEffect>) {
        // Skips what has been taken back in another way already.
        while let Some(step) = self.undo_stack.pop() {
            if self.revert(&step, effects) {
                return;
            }
        }
        self.show_toast(ToastNotice::info("There is nothing to undo."));
    }

    /// Returns whether that changed anything.
    fn revert(&mut self, step: &UndoStep, effects: &mut Vec<AppEffect>) -> bool {
        let old = self.yafa_state.clone();
        let is_installed = |slug: &str| self.local_families.iter().any(|f| f.slug == slug);
        step.revert(&mut self.yafa_state, is_installed);
        if self.yafa_state == old {
            return false;
        }
        // The index has the tags as well until the library is read again.
        let no_tags = BTreeSet::new();
        for family in &mut self.local_families {
            if let Some(tags) = old.custom_tags.get(&family.slug) {
                let kept = self.yafa_state.custom_tags.get(&family.slug);
                for tag in tags.difference(kept.unwrap_or(&no_tags)) {
                    family.tags.remove(tag);
                }
            }
        }
        let collections = &self.yafa_state.collections;
        if let Some(name) = &self.selected_collection
            && !collections.contains_key(name)
        {
            // It got its old name back, or it had just been created.
            let old_name = collections
                .keys()
                .find(|name| !old.collections.contains_key(*name));
            self.selected_collection = old_name.cloned();
        }
        if let Some((name, _)) = &self.renaming_collection
            && !collections.contains_key(name)
        {
            self.renaming_collection = None;
        }
        effects.push(if self.yafa_state.active == old.active {
            AppEffect::SaveStateOnly
        } else {
            AppEffect::SaveAndSyncActive
        });
        self.refresh_local_statuses();
        self.update_cards(effects);
        self.notify(ToastNotice::info(format!("Undid: {}", step.label)));
        true
    }

    /// The name of a font that can be anywhere.
    pub(crate) fn family_name(&self, slug: &str) -> String {
        let local = self.local_families.iter().find(|f| f.slug == slug);
        let card = || self.cached_cards.iter().find(|card| card.slug == slug);
        let drawer = || self.drawer.as_ref().filter(|drawer| drawer.slug == slug);
        local
            .map(|family| &family.name)
            .or_else(|| card().map(|card| &card.name))
            .or_else(|| drawer().map(|drawer| &drawer.name))
            .map_or_else(|| slug.to_string(), String::clone)
    }

    /// Installed fonts that are active, with their names.
    fn active_fonts(&self) -> Vec<(String, String)> {
        self.local_families
            .iter()
            .filter(|family| self.yafa_state.active.contains_key(&family.slug))
            .map(|family| (family.slug.clone(), family.name.clone()))
            .collect()
    }

    pub(super) fn ask_deactivate_all(&mut self, effects: &mut Vec<AppEffect>) {
        let fonts = self.active_fonts();
        if fonts.len() > 1 {
            self.confirm = Some(ConfirmAction::Deactivate(fonts));
        } else {
            self.deactivate(&fonts, effects);
        }
    }

    fn deactivate(&mut self, fonts: &[(String, String)], effects: &mut Vec<AppEffect>) {
        let mut names = Vec::new();
        for (slug, name) in fonts {
            if self.yafa_state.active.remove(slug).is_some() {
                names.push(name.as_str());
            }
        }
        if !names.is_empty() {
            self.refresh_local_statuses();
            self.update_cards(effects);
            self.notify_undoable(format!("Deactivated {}.", name_or_count(&names)));
            effects.push(AppEffect::SaveAndSyncActive);
        }
    }

    /// Uninstalls fonts, given by slug and name. Asks before, unless the user has turned that off.
    pub(crate) fn ask_to_uninstall(
        &mut self,
        families: Vec<(String, String)>,
        effects: &mut Vec<AppEffect>,
    ) {
        if self.yafa_state.preferences.confirm_uninstall {
            self.confirm = Some(ConfirmAction::Uninstall(families));
        } else {
            self.uninstall(families, effects);
        }
    }

    fn uninstall(&mut self, families: Vec<(String, String)>, effects: &mut Vec<AppEffect>) {
        self.status_banner = Some(match &families[..] {
            [(_, name)] => format!("Moving '{name}' to Recycle Bin…"),
            _ => format!("Moving {} fonts to Recycle Bin…", families.len()),
        });
        let names: Vec<&str> = families.iter().map(|(_, name)| name.as_str()).collect();
        let title = format!("Uninstalling {}", name_or_count(&names));
        self.activity.start(Work::Uninstall, title);
        let slugs = families.into_iter().map(|(slug, _)| slug).collect();
        effects.push(AppEffect::UninstallFamilies(slugs));
    }

    pub(super) fn accept_confirm(&mut self, effects: &mut Vec<AppEffect>) {
        match self.confirm.take() {
            Some(ConfirmAction::Uninstall(families)) => self.uninstall(families, effects),
            Some(ConfirmAction::Deactivate(fonts)) => self.deactivate(&fonts, effects),
            Some(ConfirmAction::DeleteCollection(name)) => self.delete_collection(name, effects),
            Some(ConfirmAction::Resolve { double, .. }) => self.resolve_double(*double, effects),
            Some(ConfirmAction::MoveToLibrary { fonts, .. }) => {
                self.move_system_fonts(fonts, false, effects);
            }
            Some(ConfirmAction::Install(fonts)) => {
                for (slug, name, offer) in fonts {
                    effects.extend(self.start_install(slug, name, offer, None));
                }
            }
            Some(ConfirmAction::Rebuild {
                slug,
                name,
                rebuild,
                offer,
            }) => effects.extend(self.start_install(slug, name, *offer, Some(rebuild))),
            None => {}
        }
    }

    pub(super) fn families_uninstalled(
        &mut self,
        report: UninstallReport,
        snapshot: Box<LibrarySnapshot>,
        effects: &mut Vec<AppEffect>,
    ) {
        self.activity.end(&Work::Uninstall);
        if !self.is_current_library(&snapshot) {
            return;
        }
        let is_gone = |slug: &str| report.removed.contains_key(slug);
        if self.drawer.as_ref().is_some_and(|d| is_gone(&d.slug)) {
            self.drawer = None;
        }
        if self
            .active_preview
            .as_ref()
            .is_some_and(|p| is_gone(&p.slug))
        {
            self.active_preview = None;
        }
        self.compare_items.retain(|item| !is_gone(&item.slug));
        if self.compare_items.is_empty() {
            self.show_compare = false;
        }
        if snapshot.sequence >= self.library_sequence {
            self.library_sequence = snapshot.sequence;
            self.library_loading = false;
            self.show_library(*snapshot, effects);
            if self.edits.has_unsaved(&self.yafa_state) {
                effects.push(AppEffect::SaveAndSyncActive);
            }
        } else {
            self.add_issues(snapshot.issues.into_iter().filter(|issue| issue.is_event));
        }
        let failed = report.failed.iter();
        let details = failed.map(|(name, reason)| format!("{name}: {reason}"));
        self.notify_and_log(report.toast(), details.collect());
    }

    pub(super) fn start_import(&mut self, paths: Vec<PathBuf>, effects: &mut Vec<AppEffect>) {
        let title = match paths.len() {
            1 => "Importing fonts".to_string(),
            count => format!("Importing {count} files or folders"),
        };
        self.activity.start(Work::Import, title);
        effects.push(AppEffect::ImportDroppedPaths(paths));
    }

    /// The notes about the library, for the clipboard.
    pub(super) fn notes_as_text(&self) -> String {
        let mut lines = Vec::new();
        if !self.missing_active.is_empty() {
            let fonts = self.missing_active.join(", ");
            lines.push(format!("Active fonts not in the library: {fonts}"));
        }
        for font in &self.fonts_in_use {
            for file in &font.files {
                lines.push(format!("Still installed: {}", file.display()));
            }
        }
        lines.extend(note_lines(&self.library_issues));
        lines.join("\n")
    }

    pub(super) fn file_dropped(&mut self, path: PathBuf, effects: &mut Vec<AppEffect>) {
        self.drag_hovered = false;
        if self.screen == Screen::Workspace {
            self.status_banner = Some("Importing dropped font files…".to_string());
            if self.dropped_paths.is_empty() {
                effects.push(AppEffect::CollectDroppedFiles);
            }
            self.dropped_paths.push(path);
        }
    }

    pub(super) fn import_paths_picked(
        &mut self,
        paths: Vec<PathBuf>,
        effects: &mut Vec<AppEffect>,
    ) {
        if self.screen == Screen::Workspace && !paths.is_empty() {
            self.status_banner = Some("Importing fonts…".to_string());
            self.start_import(paths, effects);
        }
    }

    pub(super) fn fonts_downloaded(&mut self, files: Vec<PathBuf>) {
        // The last look may have been before the user has turned it off.
        if !self.watch_downloads {
            return;
        }
        for file in files {
            if !self.own_exports.contains(&file) && !self.downloads.contains(&file) {
                self.downloads.push(file);
            }
        }
    }

    pub(super) fn system_font_copied(
        &mut self,
        slug: &str,
        result: Result<Box<LibrarySnapshot>, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        self.copying_system_fonts.remove(slug);
        self.activity.end(&Work::Copy(slug.to_string()));
        match result {
            Ok(snapshot) => self.library_reloaded(snapshot, effects),
            Err(problem) => self.report_failure(problem),
        }
    }

    /// Takes over a new list of system fonts, and tells about those the user has just added.
    pub(super) fn system_fonts_scanned(
        &mut self,
        fonts: Vec<SystemFontEntry>,
        effects: &mut Vec<AppEffect>,
    ) {
        let known: HashSet<String> = self
            .system_fonts
            .iter()
            .map(|font| slugify_family(&font.family_name))
            .collect();
        // By slug, with whether it can be moved.
        let mut new: BTreeMap<String, (String, bool)> = BTreeMap::new();
        // Without a list from before, all of them would be new.
        if !known.is_empty() {
            for font in &fonts {
                let slug = slugify_family(&font.family_name);
                if font.origin == SystemFontOrigin::UserInstalled && !known.contains(&slug) {
                    new.entry(slug)
                        .or_insert_with(|| (font.family_name.clone(), false))
                        .1 |= font.removal != Removal::Never;
                }
            }
        }
        self.system_fonts_status = LoadStatus::Done;
        self.system_fonts = fonts;
        self.system_counts = self.count_system_families();
        self.rebuild_filtered_cards();
        effects.extend(self.schedule_visible_renders());
        self.is_checking_system = false;
        self.finish_refresh();
        self.refresh_doubles(effects);
        if new.is_empty() {
            return;
        }

        const MAX_LISTED: usize = 3;
        let names: Vec<&str> = new.values().map(|(name, _)| name.as_str()).collect();
        let message = match &names[..] {
            [name] => format!("{name} was installed on this computer."),
            [..] if names.len() <= MAX_LISTED => {
                format!("{} were installed on this computer.", listed(&names))
            }
            _ => format!("{} new fonts were installed on this computer.", names.len()),
        };
        let mut toast = ToastNotice::info(message);
        toast.movable = new
            .into_iter()
            .filter(|(_, (_, is_movable))| *is_movable)
            .map(|(slug, (name, _))| (slug, name))
            .collect();
        self.notify(toast);
    }

    /// Asks whether these system fonts shall be moved. `staying` others were selected as well.
    pub(crate) fn ask_to_move(&mut self, fonts: Vec<(String, String)>, staying: usize) {
        if fonts.is_empty() {
            return;
        }
        let needs_admin: HashSet<String> = self
            .system_fonts
            .iter()
            .filter(|font| font.removal == Removal::NeedsAdmin)
            .map(|font| slugify_family(&font.family_name))
            .collect();
        let for_everyone = fonts
            .iter()
            .filter(|(slug, _)| needs_admin.contains(slug))
            .count();
        self.confirm = Some(ConfirmAction::MoveToLibrary {
            fonts,
            for_everyone,
            staying,
        });
    }

    /// With `keep_newest`, files that the library has in the same or a newer version just go.
    pub(crate) fn move_system_fonts(
        &mut self,
        fonts: Vec<(String, String)>,
        keep_newest: bool,
        effects: &mut Vec<AppEffect>,
    ) {
        let mut files: HashMap<String, BTreeSet<PathBuf>> = HashMap::new();
        let movable = |font: &&SystemFontEntry| font.removal != Removal::Never;
        for entry in self.system_fonts.iter().filter(movable) {
            files
                .entry(slugify_family(&entry.family_name))
                .or_default()
                .insert(entry.path.clone());
        }
        let families: Vec<SystemFamily> = fonts
            .into_iter()
            .filter_map(|(slug, name)| {
                let files = files.remove(&slug)?.into_iter().collect();
                Some(SystemFamily {
                    slug,
                    name,
                    files,
                    keep_newest,
                })
            })
            .collect();
        self.start_moving(families, effects);
    }

    /// Whether the files that were in use are being tried again.
    pub(crate) fn is_retrying_move(&self) -> bool {
        let mut fonts = self.fonts_in_use.iter();
        fonts.any(|font| self.copying_system_fonts.contains(&font.slug))
    }

    pub(super) fn retry_move(&mut self, effects: &mut Vec<AppEffect>) {
        if !self.is_retrying_move() {
            self.start_moving(self.fonts_in_use.clone(), effects);
        }
    }

    fn start_moving(&mut self, families: Vec<SystemFamily>, effects: &mut Vec<AppEffect>) {
        if families.is_empty() {
            return;
        }
        let slugs: Vec<String> = families.iter().map(|family| family.slug.clone()).collect();
        self.copying_system_fonts.extend(slugs.iter().cloned());
        self.refresh_selection_summary();
        let names: Vec<&str> = families.iter().map(|f| f.name.as_str()).collect();
        let title = format!("Moving {} to My Library", name_or_count(&names));
        self.status_banner = Some(format!("{title}…"));
        let work = Work::Move(slugs);
        self.activity.start(work.clone(), title);
        self.activity
            .set_progress(&work, "Waiting".to_string(), 0.0);
        effects.push(AppEffect::MoveSystemFonts(families));
    }

    pub(super) fn system_fonts_moved(
        &mut self,
        slugs: &[String],
        result: Result<(MoveReport, Box<LibrarySnapshot>), String>,
        effects: &mut Vec<AppEffect>,
    ) {
        for slug in slugs {
            self.copying_system_fonts.remove(slug);
        }
        self.refresh_selection_summary();
        self.activity.end(&Work::Move(slugs.to_vec()));
        match result {
            Ok((report, snapshot)) => {
                if !self.is_current_library(&snapshot) {
                    return;
                }
                self.library_reloaded(snapshot, effects);
                let kept = report.kept.iter();
                let mut details: Vec<String> = kept
                    .map(|(file, reason)| format!("{file}: {reason}"))
                    .collect();
                details.extend(report.in_use.iter().map(|font| {
                    let files = plural(font.files.len(), "old file");
                    format!("{}: {files} could not be removed yet", font.name)
                }));
                self.notify_and_log(report.toast(), details);
                self.fonts_in_use.retain(|font| !slugs.contains(&font.slug));
                self.fonts_in_use.extend(report.in_use);
                effects.push(AppEffect::ScanSystemFonts);
            }
            Err(problem) => self.report_failure(problem),
        }
    }

    pub(super) fn library_files_changed(&mut self, effects: &mut Vec<AppEffect>) {
        if self.screen == Screen::Workspace
            && !self.library_loading
            && self.library_problem.is_none()
        {
            effects.push(AppEffect::ReloadLibrary);
        }
    }

    pub(super) fn on_resolve_collision(
        &mut self,
        policy: CollisionPolicy,
        apply_to_all: bool,
        effects: &mut Vec<AppEffect>,
    ) {
        if self.pending_collisions.is_empty() {
            return;
        }
        let items = if apply_to_all {
            std::mem::take(&mut self.pending_collisions)
        } else {
            let first = self.pending_collisions.remove(0);
            // Re-ingesting a source archive/file resolves every entry from the same source.
            let src = first.collision.incoming_source.clone();
            self.pending_collisions
                .retain(|other| other.collision.incoming_source != src);
            vec![first]
        };
        effects.push(AppEffect::ResolveCollisions { items, policy });
    }

    pub(super) fn dismiss_collisions(&mut self) {
        // Files in the inbox would be found again at once.
        self.snoozed_collisions.extend(
            self.pending_collisions
                .drain(..)
                .filter(|pending| pending.settle_in_place)
                .map(|pending| pending.collision.incoming_source),
        );
    }

    pub(super) fn install_online_family(&mut self, slug: String, effects: &mut Vec<AppEffect>) {
        let chosen = if let Some(drawer) = &self.drawer
            && drawer.slug == slug
            && let Some(offer) = drawer.selected_offer()
        {
            Some((drawer.name.clone(), offer.clone()))
        } else {
            self.cached_cards
                .iter()
                .find(|c| c.slug == slug)
                .and_then(|c| c.primary_offer.clone().map(|offer| (c.name.clone(), offer)))
        };
        if let Some((name, offer)) = chosen {
            effects.extend(self.start_install(slug, name, offer, None));
        }
    }

    pub(super) fn install_progress(&mut self, slug: String, progress: DownloadProgress) {
        // A late report must not undo a newer status.
        if let Some(job) = self.installs.iter_mut().find(|job| job.slug == slug)
            && job.can_cancel()
        {
            job.status = InstallStatus::Downloading(progress);
        }
    }

    pub(super) fn install_finished(&mut self, slug: String, end: InstallEnd) {
        match end {
            // The library with the new font arrived just before this message.
            InstallEnd::Done(outcome) => {
                let name = self
                    .install_job(&slug)
                    .map_or_else(|| slug.clone(), |job| job.name.clone());
                self.installs.retain(|job| job.slug != slug);
                let summary = outcome.summary(&name, &slug, |family| {
                    self.local_families
                        .iter()
                        .find(|f| f.slug == family)
                        .map_or_else(|| family.to_string(), |f| f.name.clone())
                });
                let is_complete = !outcome.needs_attention();
                self.log(
                    if is_complete {
                        Outcome::Completed
                    } else {
                        Outcome::Incomplete
                    },
                    summary.clone(),
                    Vec::new(),
                );
                if !is_complete {
                    self.notify(ToastNotice::warning(summary));
                } else if outcome.rebuilt.is_some() {
                    self.notify(ToastNotice::info(summary));
                } else {
                    self.status_banner = Some(summary);
                }
            }
            InstallEnd::Cancelled => {
                if let Some(job) = self.install_job(&slug) {
                    let title = format!("Installing {} was cancelled.", job.name);
                    self.log(Outcome::Cancelled, title, Vec::new());
                }
                self.installs.retain(|job| job.slug != slug);
            }
            InstallEnd::Failed(reason) => {
                if let Some(job) = self.installs.iter_mut().find(|job| job.slug == slug) {
                    job.status = InstallStatus::Failed(reason.clone());
                    let title = format!("{} was not {}.", job.name, job.verb());
                    self.log(Outcome::Failed, title, vec![reason]);
                }
            }
        }
        self.refresh_selection_summary();
    }

    pub(super) fn toggle_family_active(&mut self, slug: String, effects: &mut Vec<AppEffect>) {
        let is_active = self.yafa_state.active.contains_key(&slug);
        self.yafa_state.set_family_active(&slug, !is_active);
        self.undoable = Some(active_label(&self.family_name(&slug), !is_active));
        self.refresh_local_statuses();
        self.update_cards(effects);
        effects.push(AppEffect::SaveAndSyncActive);
    }

    pub(super) fn toggle_file_active(
        &mut self,
        slug: String,
        filename: String,
        effects: &mut Vec<AppEffect>,
    ) {
        let is_currently_active = match self.yafa_state.active.get(&slug) {
            Some(ActiveSelection::Mode(ActiveMode::All)) => true,
            Some(ActiveSelection::Files(set)) => set.contains(&filename),
            None => false,
        };

        if matches!(
            self.yafa_state.active.get(&slug),
            Some(ActiveSelection::Mode(ActiveMode::All))
        ) {
            let all_files: BTreeSet<String> = self
                .local_files_by_family
                .get(&slug)
                .map(|list| list.iter().map(|f| f.filename.clone()).collect())
                .unwrap_or_default();
            self.yafa_state
                .active
                .insert(slug.clone(), ActiveSelection::Files(all_files));
        }

        self.yafa_state
            .set_file_active(&slug, &filename, !is_currently_active);
        self.undoable = Some(active_label(&filename, !is_currently_active));
        self.refresh_local_statuses();
        self.update_cards(effects);
        effects.push(AppEffect::SaveAndSyncActive);
    }

    pub(super) fn refresh_catalog_pressed(&mut self, effects: &mut Vec<AppEffect>) {
        if self.is_syncing_catalog || self.library_loading || self.is_refreshing() {
            return;
        }
        self.failed_previews.clear();
        self.snoozed_collisions.clear();
        self.is_checking_library = true;
        self.is_checking_system = true;
        effects.push(AppEffect::ReloadLibrary);
        effects.push(AppEffect::ScanSystemFonts);
        self.status_banner = Some(if self.refreshes_catalog() {
            self.is_syncing_catalog = true;
            effects.push(AppEffect::SyncCatalog(SyncScope::All));
            "Refreshing library, system fonts & catalogs…".to_string()
        } else {
            REFRESHING.to_string()
        });
    }

    /// Whether Refresh also asks all online sources, which takes a while.
    pub(crate) fn refreshes_catalog(&self) -> bool {
        self.active_view == NavView::BrowseOnline
            && !self.favorites_only
            && self.selected_collection.is_none()
    }

    pub(crate) fn is_refreshing(&self) -> bool {
        self.is_checking_library || self.is_checking_system
    }

    /// Says that a refresh is done, unless there is something else to say by now.
    pub(super) fn finish_refresh(&mut self) {
        if !self.is_refreshing() && self.status_banner.as_deref() == Some(REFRESHING) {
            self.status_banner = Some("Your library and system fonts are up to date.".to_string());
        }
    }

    pub(super) fn catalog_synced(
        &mut self,
        result: Result<CatalogSyncResult, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        self.is_syncing_catalog = false;
        match result {
            Ok(outcome) => {
                self.provider_failures
                    .retain(|failure| !outcome.attempted.contains(&failure.provider_id));
                self.provider_failures.extend(outcome.failures);
                if outcome.attempted.is_empty() {
                    if self
                        .status_banner
                        .as_deref()
                        .is_some_and(|s| s.starts_with("Refreshing") || s.starts_with("Syncing"))
                    {
                        self.status_banner = Some(format!(
                            "{} online font families available.",
                            self.online_families.len()
                        ));
                    }
                    return;
                }
                let count = outcome.families.len();
                let failures = self.visible_provider_failures().map(|failure| {
                    let source = ProviderKind::from_id(&failure.provider_id);
                    format!("{}: {}", source.display_name(), failure.reason)
                });
                let failures: Vec<String> = failures.collect();
                self.failed_previews.clear();
                self.show_catalog(outcome.families);
                let failed = self.visible_provider_failures().count();
                self.status_banner = Some(match failed {
                    0 => format!("{count} online font families available."),
                    1 => "One online source could not be refreshed.".to_string(),
                    _ => format!("{failed} online sources could not be refreshed."),
                });
                let (result, title) = match failed {
                    0 => (
                        Outcome::Completed,
                        "Refreshed the online font lists.".to_string(),
                    ),
                    _ => (
                        Outcome::Incomplete,
                        self.status_banner.clone().unwrap_or_default(),
                    ),
                };
                self.log(result, title, failures);
                effects.extend(self.schedule_visible_renders());
                effects.push(AppEffect::LoadDiagnostics);
            }
            Err(err) => {
                let problem = format!("Catalog refresh failed: {err}");
                self.log(Outcome::Failed, problem.clone(), Vec::new());
                self.status_banner = Some(problem);
            }
        }
    }

    pub(super) fn retry_failed_providers(&mut self, effects: &mut Vec<AppEffect>) {
        let failed: BTreeSet<String> = self
            .visible_provider_failures()
            .map(|failure| failure.provider_id.clone())
            .collect();
        if !failed.is_empty() && !self.is_syncing_catalog {
            self.is_syncing_catalog = true;
            effects.push(AppEffect::SyncCatalog(SyncScope::Only(failed)));
        }
    }

    pub(super) fn catalog_loaded(
        &mut self,
        result: Result<Vec<MergedCatalogFamily>, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        // A refresh may have been faster.
        if self.catalog_status == LoadStatus::Loading {
            // If this fails, the refresh below fails as well and says why.
            self.show_catalog(result.unwrap_or_default());
            effects.extend(self.schedule_visible_renders());
            effects.extend(self.sync_outdated_catalogs());
        }
    }

    pub(crate) fn library_reloaded(
        &mut self,
        snapshot: Box<LibrarySnapshot>,
        effects: &mut Vec<AppEffect>,
    ) {
        if !self.is_current_library(&snapshot) {
            return;
        }
        // Tasks deliver their snapshots separately, so an old one can arrive last.
        if snapshot.sequence < self.library_sequence {
            self.add_issues(snapshot.issues.into_iter().filter(|issue| issue.is_event));
            return;
        }
        self.library_sequence = snapshot.sequence;
        self.library_loading = false;
        self.show_library(*snapshot, effects);
        self.is_checking_library = false;
        self.finish_refresh();
        self.refresh_doubles(effects);
        if self.catalog_status == LoadStatus::Done
            && self.online_families.is_empty()
            && !self.has_tried_catalogs
        {
            effects.extend(self.sync_outdated_catalogs());
        }
        if self.edits.has_unsaved(&self.yafa_state) {
            effects.push(AppEffect::SaveAndSyncActive);
        }
    }

    pub(super) fn export_collection(&mut self, collection: String, effects: &mut Vec<AppEffect>) {
        if let Some(families) = self.yafa_state.collections.get(&collection) {
            effects.push(AppEffect::ExportFamiliesDialog {
                default_filename: format!("{}-fonts.zip", slugify_family(&collection)),
                families: families.clone(),
                title: collection,
            });
        }
    }

    pub(super) fn families_exported(
        &mut self,
        title: String,
        path: PathBuf,
        result: Result<ExportReport, String>,
    ) {
        self.downloads.retain(|file| *file != path);
        self.own_exports.insert(path.clone());
        match result {
            Ok(report) => {
                let file_name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                let mut msg = format!(
                    "Exported '{title}' ({} {}, {}) to {file_name}.",
                    report.families_exported,
                    if report.families_exported == 1 {
                        "family"
                    } else {
                        "families"
                    },
                    plural(report.files_exported, "file"),
                );
                if !report.missing_families.is_empty() {
                    msg.push_str(&format!(
                        " Skipped {} not installed locally.",
                        report.missing_families.len()
                    ));
                }
                self.notify_and_log(ToastNotice::info(msg), Vec::new());
            }
            Err(err) => {
                self.report_failure(format!("Could not export '{title}': {err}"));
            }
        }
    }
}
