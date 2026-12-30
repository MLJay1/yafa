//! Decides what each message changes. This never touches files, the network or the screen:
//! whatever has to be done is returned as a list of effects.

use yafa_core::{Appearance, ViewLayouts};

use super::overview::has_only_readme;
use super::{
    AppEffect, AppState, CHECKING_LIBRARY, GLYPHS_PER_PAGE, LoadStatus, Message, Screen,
    ToastNotice, code_point,
};
use crate::activity::{Outcome, Work};
use crate::facets;
use crate::installs::{InstallJob, InstallStatus};
use crate::library::Recovery;
use crate::selection::{ConfirmAction, favorite_label};

/// Pure reducer: mutates `state` and returns side effects to execute asynchronously.
///
/// While the library is loading or needs attention, `yafa_state` does not reflect the file on
/// disk. Nothing may be written then, or the user's favorites and activations would be lost.
pub fn apply_message(state: &mut AppState, message: Message) -> Vec<AppEffect> {
    if let Message::KeyPressed(press) = message {
        return match state.message_for_key(&press) {
            Some(message) => apply_message(state, message),
            None => Vec::new(),
        };
    }
    if let Some(reason) = state.save_block_reason()
        && message.changes_library()
    {
        state.status_banner = Some(reason.to_string());
        return Vec::new();
    }
    let had_modal = state.has_modal_open();
    let was_asking = state.confirm.is_some();
    let mut effects = reduce(state, message);
    state.follow_shortcuts();
    if effects.contains(&AppEffect::SaveAndSyncActive) {
        state.refresh_doubles(&mut effects);
    }
    let is_new_question = !was_asking && state.confirm.is_some();
    if is_new_question {
        state.is_cancel_chosen = false;
    }
    // Enter has to reach the question, not a text field in the overview behind it.
    let has_own_field = effects.contains(&AppEffect::FocusLinkInput);
    if is_new_question || !had_modal && state.has_modal_open() && !has_own_field {
        effects.push(AppEffect::Unfocus);
    }
    if state.save_block_reason().is_some() {
        effects.retain(|effect| {
            !matches!(
                effect,
                AppEffect::SaveAndSyncActive
                    | AppEffect::SaveStateOnly
                    | AppEffect::InstallOffer { .. }
                    | AppEffect::UninstallFamilies(_)
                    | AppEffect::ImportDroppedPaths(_)
                    | AppEffect::ImportLinked { .. }
                    | AppEffect::CopySystemFamily { .. }
                    | AppEffect::MoveSystemFonts(_)
                    | AppEffect::SaveFamilyDetails { .. }
                    | AppEffect::FillMissingDetails(_)
                    | AppEffect::RediscoverDetails(_)
                    | AppEffect::LinkFont { .. }
                    | AppEffect::CheckAllForUpdates(_)
                    | AppEffect::CheckForUpdate(_)
                    | AppEffect::ResolveCollisions { .. }
            )
        });
    }
    if effects.iter().any(|effect| {
        matches!(
            effect,
            AppEffect::SaveAndSyncActive | AppEffect::SaveStateOnly
        )
    }) {
        let edit = state.edits.record(&state.yafa_state);
        if let (Some(label), Some(edit)) = (state.undoable.take(), edit) {
            let step = state.undo_stack.push(label.clone(), edit);
            if let Some(toast) = state.toast.as_mut().filter(|toast| toast.message == label) {
                toast.undo = Some(step);
            }
        }
    }
    state.undoable = None;
    effects
}

fn reduce(state: &mut AppState, message: Message) -> Vec<AppEffect> {
    let mut effects = Vec::new();

    match message {
        Message::OnboardingPathChanged(path) => state.onboarding_path_changed(path),
        Message::PickFolderPressed => {
            effects.push(AppEffect::PickFolderDialog);
        }
        Message::FolderPicked(Some(folder)) => state.folder_picked(folder),
        Message::FolderPicked(None) => {}
        Message::ConfirmOnboarding => state.confirm_onboarding(&mut effects),
        Message::SelectView(view) => state.select_view(view, &mut effects),
        Message::SetSystemOriginFilter(filter) => {
            state.set_system_origin_filter(filter, &mut effects)
        }
        Message::ToggleFavoritesOnly => state.toggle_favorites_only(&mut effects),
        Message::SelectCollection(col) => state.select_collection(col, &mut effects),
        Message::NewCollectionInputChanged(val) => {
            state.new_collection_input = val;
        }
        Message::CreateCollection => state.create_collection(&mut effects),
        Message::AskDeleteCollection(name) => {
            state.confirm = Some(ConfirmAction::DeleteCollection(name));
        }
        Message::StartRenameCollection(name) => {
            if state.yafa_state.collections.contains_key(&name) {
                state.renaming_collection = Some((name.clone(), name));
                effects.push(AppEffect::FocusRenameInput);
            }
        }
        Message::RenameCollectionInputChanged(val) => {
            if let Some((_, draft)) = &mut state.renaming_collection {
                *draft = val;
            }
        }
        Message::CancelRenameCollection => {
            state.renaming_collection = None;
        }
        Message::ConfirmRenameCollection => state.confirm_rename_collection(&mut effects),
        Message::SetCollectionActive { collection, active } => {
            state.set_collection_active(collection, active, &mut effects)
        }
        Message::SearchChanged(q) => state.search_changed(q, &mut effects),
        Message::ClearSearch => state.clear_search(&mut effects),
        Message::ToggleSearchExact => state.toggle_search_exact(&mut effects),
        Message::ToggleTag(tag) => state.toggle_tag(tag, &mut effects),
        Message::ToggleLicense(license) => {
            facets::toggle(&mut state.filters.licenses, license);
            state.filters_changed(&mut effects);
        }
        Message::ToggleScript(script) => {
            facets::toggle(&mut state.filters.scripts, script);
            state.filters_changed(&mut effects);
        }
        Message::ToggleSource(source) => {
            facets::toggle(&mut state.filters.sources, source);
            state.filters_changed(&mut effects);
        }
        Message::SetInstallFilter(filter) => {
            state.filters.install = filter;
            state.filters_changed(&mut effects);
        }
        Message::SetMatchAny(match_any) => {
            state.filters.match_any = match_any;
            state.filters_changed(&mut effects);
        }
        Message::ClearTags => {
            state.filters.tags.clear();
            state.filters_changed(&mut effects);
        }
        Message::ClearFilters => {
            state.filters.clear();
            state.filters_changed(&mut effects);
        }
        Message::ToggleFilterPanel => state.show_filters = !state.show_filters,
        Message::ToggleBatchTags => {
            if state.batch_tag_input.take().is_none() {
                state.batch_tag_input = Some(String::new());
                effects.push(AppEffect::FocusBatchTagInput);
            }
        }
        Message::BatchTagInputChanged(val) => {
            if let Some(input) = &mut state.batch_tag_input {
                *input = val;
            }
        }
        Message::ToggleCommercialSafe => state.toggle_commercial_safe(&mut effects),
        Message::SelectSamplePreset(preset) => state.select_sample_preset(preset, &mut effects),
        Message::SampleTextChanged(text) => state.sample_text_changed(text, &mut effects),
        Message::ClearSampleText => state.clear_sample_text(&mut effects),
        Message::FontSizeChanged(size) => state.font_size_changed(size, &mut effects),
        Message::ToggleCanvasTheme => state.toggle_canvas_theme(&mut effects),
        Message::ToggleColorPanel => state.toggle_color_panel(),
        Message::ChoosePreviewColors(colors) => state.choose_preview_colors(colors, &mut effects),
        Message::PreviewColorTyped(ink, input) => {
            state.preview_color_typed(ink, input, &mut effects)
        }
        Message::PreviewColorEntered(ink) => state.preview_color_entered(ink, &mut effects),
        Message::SetDesign(design) => {
            let appearance = Appearance {
                design,
                ..state.appearance
            };
            state.set_appearance(appearance, &mut effects);
        }
        Message::SetPalette(palette) => {
            let appearance = Appearance {
                palette,
                ..state.appearance
            };
            state.set_appearance(appearance, &mut effects);
        }
        Message::SetContrast(contrast) => {
            let appearance = Appearance {
                contrast: contrast.min(Appearance::MAX_CONTRAST),
                ..state.appearance
            };
            state.set_appearance(appearance, &mut effects);
        }
        Message::SetIcon(icon) => {
            let appearance = Appearance {
                icon,
                ..state.appearance
            };
            state.set_appearance(appearance, &mut effects);
        }
        Message::SetSortOrder(order) => state.set_sort_order(order, &mut effects),
        Message::SetLayout(layout) => state.set_layout(layout, &mut effects),
        Message::ToggleList => state.toggle_list(&mut effects),
        Message::SetDefaultLayout(default) => {
            let layouts = ViewLayouts {
                default,
                ..state.layouts.clone()
            };
            state.set_layouts(layouts, &mut effects);
        }
        Message::UseDefaultLayoutEverywhere => {
            let layouts = ViewLayouts {
                default: state.layouts.default,
                ..ViewLayouts::default()
            };
            state.set_layouts(layouts, &mut effects);
        }
        Message::SetStartView(view) => {
            if state.start_view != view {
                state.start_view = view;
                effects.push(AppEffect::SaveStartView(view));
            }
        }
        Message::ResetFilters => state.reset_filters(&mut effects),
        Message::ScrollToTop => {
            state.scroll_offset_y = 0.0;
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::ToggleSettings => {
            state.show_settings = !state.show_settings;
            state.shortcut_edit = None;
            if state.show_settings {
                effects.push(AppEffect::LoadDiagnostics);
            }
        }
        Message::ShowSettingsPage(page) => {
            state.settings_page = page;
            state.shortcut_edit = None;
        }
        Message::ToggleShortcuts => state.show_shortcuts = !state.show_shortcuts,
        Message::EditShortcuts => {
            state.edit_shortcuts();
            effects.push(AppEffect::LoadDiagnostics);
        }
        Message::EditShortcut(action) => state.edit_shortcut(action),
        Message::ShortcutTyped(combo) => state.shortcut_typed(combo, &mut effects),
        Message::CancelShortcutEdit => state.shortcut_edit = None,
        Message::ResolveShortcutConflict { swap } => {
            state.resolve_shortcut_conflict(swap, &mut effects)
        }
        Message::ResetShortcut(action) => state.reset_shortcut(action, &mut effects),
        Message::ResetAllShortcuts => state.reset_all_shortcuts(&mut effects),
        Message::ToggleActivateOnInstall => {
            state.yafa_state.preferences.activate_on_install =
                !state.yafa_state.preferences.activate_on_install;
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::SetFormatPreference(pref) => {
            if state.yafa_state.preferences.format_preference != pref {
                state.yafa_state.preferences.format_preference = pref;
                effects.push(AppEffect::SaveStateOnly);
            }
        }
        Message::ToggleNerdFontExtra(variant) => {
            state.toggle_nerd_font_extra(variant, &mut effects)
        }
        Message::ToggleProvider(provider_id) => state.toggle_provider(provider_id, &mut effects),
        Message::CardHoverEnter(id) => {
            state.hovered_card = Some(id);
        }
        Message::CardHoverExit(id) => {
            if state.hovered_card.as_deref() == Some(id.as_str()) {
                state.hovered_card = None;
            }
        }
        Message::RightPressed(at) => {
            state.pointer = at;
            state.context_menu = None;
        }
        Message::CardRightPressed(id) => state.open_context_menu(&id),
        Message::ShowMenuCollections => {
            if let Some(menu) = &mut state.context_menu {
                menu.shows_collections = true;
            }
        }
        Message::CloseContextMenu => state.context_menu = None,
        Message::MenuChosen(chosen) => {
            state.context_menu = None;
            return reduce(state, *chosen);
        }
        // Turned into another message in `apply_message`.
        Message::KeyPressed(_) => {}
        Message::EscapePressed => state.escape_pressed(),
        Message::FocusSearchShortcut => {
            if state.screen == Screen::Workspace && !state.has_modal_open() {
                effects.push(AppEffect::FocusSearchInput);
            }
        }
        Message::FocusMove { dx, dy } => state.focus_move(dx, dy, &mut effects),
        Message::FocusOpenSelected => state.focus_open_selected(&mut effects),
        Message::FocusToggleActive => state.focus_toggle_active(&mut effects),
        Message::DismissToast => {
            state.toast = None;
        }
        Message::ToastExpired(toast) => {
            if state.toast.as_ref() == Some(&toast) {
                state.toast = None;
            }
        }

        // --- Selecting several fonts ---
        Message::CardPressed(id) => state.press_card(&id),
        Message::CardDoubleClicked(id) => {
            // With Ctrl or Shift, two quick clicks are still two separate choices.
            if state.modifiers.is_empty() {
                state.open_drawer(id, &mut effects);
            }
        }
        Message::SelectAllCards => {
            if state.screen == Screen::Workspace && !state.has_modal_open() {
                state.select_all_cards();
            }
        }
        Message::ClearSelection => {
            state.active_preview = None;
            state.clear_selection();
        }
        Message::ModifiersChanged(modifiers) => state.modifiers = modifiers,
        Message::Batch(action) => effects.extend(state.run_batch(action)),
        Message::DeletePressed => state.delete_pressed(&mut effects),
        Message::TriggerUndo => state.trigger_undo(&mut effects),
        Message::UndoPressed => {
            if state.can_undo_here() {
                effects.push(AppEffect::UndoUnlessTyping);
            }
        }
        Message::UndoLast => state.undo_last(&mut effects),

        // --- Uninstall, drag-and-drop, live watcher & collision dialog ---
        Message::AskUninstallFamily { slug, name } => {
            state.ask_to_uninstall(vec![(slug, name)], &mut effects);
        }
        Message::AskDeactivateAll => state.ask_deactivate_all(&mut effects),
        Message::CancelConfirm => {
            state.confirm = None;
        }
        Message::AcceptConfirm => state.accept_confirm(&mut effects),
        Message::SwitchConfirmButton => state.is_cancel_chosen = !state.is_cancel_chosen,
        Message::ToggleConfirmUninstall => {
            let ask = &mut state.yafa_state.preferences.confirm_uninstall;
            *ask = !*ask;
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::FamiliesUninstalled(Ok((report, snapshot))) => {
            state.families_uninstalled(report, snapshot, &mut effects)
        }
        Message::FamiliesUninstalled(Err(err)) => {
            state.activity.end(&Work::Uninstall);
            state.report_failure(err);
        }
        Message::DragFileHovered(hovered) => {
            if state.screen == Screen::Workspace {
                state.drag_hovered = hovered;
            }
        }
        Message::FileDropped(path) => state.file_dropped(path, &mut effects),
        Message::ImportDropped => {
            let paths = std::mem::take(&mut state.dropped_paths);
            if !paths.is_empty() {
                state.start_import(paths, &mut effects);
            }
        }
        Message::ImportFilesPressed => effects.push(AppEffect::PickImportFilesDialog {
            allow_woff2: state.yafa_state.preferences.convert_woff2_on_import,
        }),
        Message::ImportFolderPressed => effects.push(AppEffect::PickImportFolderDialog),
        Message::OpenLinkImport => state.open_link_import(&mut effects),
        Message::CloseLinkImport => state.link_import = None,
        Message::LinkTyped(link) => state.link_typed(link),
        Message::FindLinkedFonts => state.find_linked_fonts(&mut effects),
        Message::LinkedFontsFound { link, result } => {
            state.linked_fonts_found(&link, result, &mut effects)
        }
        Message::DownloadLinked(fonts) => state.download_linked(*fonts, &mut effects),
        Message::LinkedProgress { id, progress } => state.linked_progress(id, progress),
        Message::CancelLinked(id) => state.cancel_linked(id, &mut effects),
        Message::LinkedDownloaded { fonts, result } => {
            state.linked_downloaded(*fonts, result, &mut effects)
        }
        Message::ImportPathsPicked(paths) => state.import_paths_picked(paths, &mut effects),
        Message::CopySystemFontToLibrary(slug) => {
            state.copy_system_font_to_library(slug, &mut effects)
        }
        Message::SystemFontCopied { slug, result } => {
            state.system_font_copied(&slug, result, &mut effects)
        }
        Message::SystemFontsMoved { slugs, result } => {
            state.system_fonts_moved(&slugs, result, &mut effects)
        }
        Message::SystemFontsMoving { slugs, progress } => {
            state
                .activity
                .set_progress(&Work::Move(slugs), progress.detail(), progress.fraction())
        }
        Message::FontsImported(result) => {
            state.activity.end(&Work::Import);
            match result {
                Ok(snapshot) => state.library_reloaded(snapshot, &mut effects),
                Err(problem) => state.report_failure(problem),
            }
        }
        Message::LibraryFilesChanged => state.library_files_changed(&mut effects),
        Message::ResolveCollision {
            policy,
            apply_to_all,
        } => state.on_resolve_collision(policy, apply_to_all, &mut effects),
        Message::DismissCollisions => state.dismiss_collisions(),
        Message::WindowResized { width, height } => {
            state.window_resized(width, height, &mut effects)
        }
        Message::WindowPlaced { maximized } => state.window_placed(maximized, &mut effects),
        Message::WindowOpened(_) | Message::FrameDrawn | Message::WindowIsLate => {}
        Message::ScaleFactorChanged(scale) => state.scale_factor_changed(scale, &mut effects),
        // Windows reports a far away position while the window is minimized.
        Message::WindowMoved { x, y } if x <= -8_000 || y <= -8_000 => {}
        Message::WindowMoved { x, y } => state.window_moved(x, y, &mut effects),

        // --- Fontshare-style inline live preview on card ---
        Message::ActivateCardPreview(card_id) => state.activate_card_preview(card_id, &mut effects),
        Message::CloseCardPreview => {
            state.active_preview = None;
        }
        Message::CardPreviewTextChanged(text) => {
            if let Some(preview) = &mut state.active_preview {
                preview.text = text;
            }
            effects.extend(state.active_preview_render_effect());
        }
        Message::CardPreviewWeightChanged(val) => {
            state.card_preview_weight_changed(val, &mut effects)
        }
        Message::CardPreviewSelectStyle(idx) => state.card_preview_select_style(idx, &mut effects),
        Message::CardPreviewApplyToAll => state.card_preview_apply_to_all(&mut effects),
        Message::CardPreviewReset => state.card_preview_reset(&mut effects),
        Message::CardPreviewRendered {
            card_id,
            font,
            rendered,
        } => state.card_preview_rendered(card_id, font, rendered),

        // --- Virtualization & render callbacks ---
        Message::ViewportScrolled {
            offset_y,
            viewport_height,
        } => state.viewport_scrolled(offset_y, viewport_height, &mut effects),
        Message::SpecimenRendered {
            card_id,
            epoch,
            bitmap,
        } => state.specimen_rendered(card_id, epoch, bitmap),
        Message::SpecimenRenderFailed {
            card_id,
            epoch,
            font,
        } => {
            if state.in_flight_renders.get(&card_id) == Some(&epoch) {
                state.in_flight_renders.remove(&card_id);
            }
            state.failed_previews.insert(font);
        }
        Message::SpecimenRenderSkipped { card_id, epoch } => {
            if state.in_flight_renders.get(&card_id) == Some(&epoch) {
                state.in_flight_renders.remove(&card_id);
            }
        }
        Message::PreviewFailed(font) => {
            state.failed_previews.insert(font);
        }
        Message::ShowPackage(url) => {
            if state.loading_packages.insert(url.clone()) {
                effects.push(AppEffect::LoadPackage(url));
            }
        }
        Message::PackageLoaded { url, result } => state.package_loaded(url, result, &mut effects),
        Message::DrawerSpecimenRendered { font, bitmap } => {
            state.drawer_specimen_rendered(font, bitmap)
        }
        Message::WaterfallRendered { font, lines } => state.waterfall_rendered(font, lines),
        Message::GlyphTilesRendered { font, tiles } => state.glyph_tiles_rendered(font, tiles),
        Message::FontInspected { font, inspection } => {
            state.font_inspected(font, inspection, &mut effects)
        }

        // --- Library & catalog actions ---
        Message::ToggleFavorite(slug) => {
            let currently_fav = state.yafa_state.favorites.contains(&slug);
            state.yafa_state.set_favorite(&slug, !currently_fav);
            let name = state.family_name(&slug);
            state.undoable = Some(favorite_label(&name, !currently_fav));
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::InstallOnlineFamily(slug) => state.install_online_family(slug, &mut effects),
        Message::RetryInstall(slug) => {
            if let Some(job) = state.install_job(&slug).cloned() {
                effects.extend(state.start_install(slug, job.name, job.offer, job.rebuild));
            }
        }
        Message::InstallProgress { slug, progress } => state.install_progress(slug, progress),
        Message::InstallSaving(slug) => {
            if let Some(job) = state.installs.iter_mut().find(|job| job.slug == slug) {
                job.status = InstallStatus::Saving;
            }
        }
        Message::CancelInstall(slug) => {
            if state.install_job(&slug).is_some_and(InstallJob::can_cancel) {
                effects.push(AppEffect::CancelInstall(slug));
            }
        }
        Message::CancelAllInstalls => {
            let running = state.installs.iter().filter(|job| job.can_cancel());
            effects.extend(running.map(|job| AppEffect::CancelInstall(job.slug.clone())));
        }
        Message::DismissInstall(slug) => {
            state
                .installs
                .retain(|job| job.slug != slug || job.is_running());
            state.refresh_selection_summary();
        }
        Message::InstallFinished { slug, end } => state.install_finished(slug, end),
        Message::ToggleFamilyActive(slug) => state.toggle_family_active(slug, &mut effects),
        Message::ToggleFileActive { slug, filename } => {
            state.toggle_file_active(slug, filename, &mut effects)
        }
        Message::RefreshCatalogPressed => state.refresh_catalog_pressed(&mut effects),
        Message::CatalogSynced(result) => {
            state.catalog_synced(result, &mut effects);
            state.fill_missing_details(&mut effects);
            state.check_all_for_updates(&mut effects);
        }
        Message::RetryFailedProviders => state.retry_failed_providers(&mut effects),
        Message::DismissProviderFailures => state.provider_failures.clear(),
        Message::StateSaved { revision, problem } => {
            state.edits.saved(revision);
            if let Some(problem) = problem
                .as_ref()
                .filter(|p| state.activation_problem.as_ref() != Some(p))
            {
                state.log(Outcome::Failed, problem.clone(), Vec::new());
            }
            if problem.is_some() || state.status_banner == state.activation_problem {
                state.status_banner = problem.clone();
            }
            state.activation_problem = problem;
        }
        Message::SyncFailed(err) => {
            state.is_checking_library = false;
            state.report_failure(err);
        }
        Message::CatalogLoaded(result) => state.catalog_loaded(result, &mut effects),
        Message::LicenseRead { slug, text } => {
            if let Some(drawer) = &mut state.drawer
                && drawer.slug == slug
                && drawer.is_installed
            {
                drawer.license_text = text;
                drawer.is_license_readme = has_only_readme(&state.local_families, &slug);
            }
        }
        // What is known from before is still the best there is.
        Message::SystemFontsScanFailed => {
            state.system_fonts_status = LoadStatus::Done;
            state.is_checking_system = false;
            state.finish_refresh();
        }
        Message::SystemFontsScanned(fonts) => state.system_fonts_scanned(fonts, &mut effects),
        Message::SystemFontsChanged => effects.push(AppEffect::ScanSystemFonts),
        Message::MoveFoundFonts => {
            if let Some(toast) = state.toast.take() {
                state.ask_to_move(toast.movable, 0);
            }
        }
        Message::LibraryIndexRead(snapshot) => {
            // Nothing can be saved before the library has been checked as well.
            if state.library_loading && state.is_current_library(&snapshot) {
                state.show_library(*snapshot, &mut effects);
            }
        }
        Message::LibraryReloaded(snapshot) => state.library_reloaded(snapshot, &mut effects),

        // --- Library problems & import notes ---
        Message::CheckLibraryAgain => {
            state.status_banner = Some(CHECKING_LIBRARY.to_string());
            effects.push(AppEffect::ReloadLibrary);
        }
        Message::RestoreStateBackup => {
            state.edits.discard(&state.yafa_state);
            state.undo_stack.clear();
            effects.push(AppEffect::RecoverLibrary(Recovery::RestoreBackup));
        }
        Message::AskStartFresh(ask) => state.confirm_start_fresh = ask,
        Message::StartFresh => {
            state.edits.discard(&state.yafa_state);
            state.undo_stack.clear();
            effects.push(AppEffect::RecoverLibrary(Recovery::StartFresh));
        }
        Message::AcceptEmptyLibrary => {
            effects.push(AppEffect::RecoverLibrary(Recovery::AcceptEmptyLibrary));
        }
        Message::ToggleIssueDetails => state.show_issue_details = !state.show_issue_details,
        Message::CopyIssues => effects.push(AppEffect::CopyToClipboard(state.notes_as_text())),
        Message::CopyToast => {
            if let Some(toast) = &state.toast {
                effects.push(AppEffect::CopyToClipboard(toast.message.clone()));
            }
        }
        Message::CopyActivity(id) => {
            effects.extend(state.activity.text_of(id).map(AppEffect::CopyToClipboard));
        }
        Message::ToggleActivity => state.show_activity = !state.show_activity,
        Message::ToggleActivityDetails(id) => state.activity.toggle(id),
        Message::ClearActivity => state.activity.clear(),
        Message::DismissIssues => {
            state.library_issues.clear();
            state.fonts_in_use.clear();
            state.missing_active.clear();
            state.show_issue_details = false;
        }
        Message::RetryMove => state.retry_move(&mut effects),
        Message::ForgetMissingFonts => {
            let entries = std::mem::take(&mut state.missing_active);
            state.yafa_state.forget_active_entries(&entries);
            state.refresh_local_statuses();
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveAndSyncActive);
        }

        // --- Floating Font Overview Modal ---
        Message::OpenDrawer(id_or_slug) => state.open_drawer(id_or_slug, &mut effects),
        Message::CloseDrawer => state.close_drawer(),
        Message::EditDetails => state.edit_details(),
        Message::CancelDetails => {
            if state.details_editor().is_some()
                && let Some(drawer) = &mut state.drawer
            {
                drawer.editor = None;
            }
        }
        Message::DetailsTyped(field, input) => {
            if let Some(editor) = state.details_editor() {
                *editor.field(field) = input;
            }
        }
        Message::NotesEdited(action) => {
            if let Some(editor) = state.details_editor() {
                editor.notes.perform(action);
            }
        }
        Message::SetDetailsLicense(license) => {
            if let Some(editor) = state.details_editor() {
                editor.license = license;
            }
        }
        Message::SaveDetails => state.save_details(&mut effects),
        Message::DetailsSaved { slug, result } => state.details_saved(&slug, result, &mut effects),
        Message::RediscoverDetails => state.rediscover_details(&mut effects),
        Message::DetailsRediscovered { slug, result } => {
            state.details_rediscovered(&slug, result, &mut effects)
        }
        Message::OpenLinkPicker => state.open_link_picker(),
        Message::CloseLinkPicker => state.linking = None,
        Message::LinkQueryTyped(query) => {
            if let Some(picker) = &mut state.linking {
                picker.query = query;
            }
        }
        Message::LinkFont(link) => state.link_font(link, &mut effects),
        Message::FontLinked {
            slug,
            source,
            result,
        } => state.font_linked(&slug, source, result, &mut effects),
        Message::FindDoubles => {
            state.doubles = Some(Default::default());
            state.look_for_doubles(&mut effects);
        }
        Message::DoublesFound(found) => state.doubles_found(found),
        Message::CloseDoubles => state.doubles = None,
        Message::ShowDouble(double) => state.show_double(*double, &mut effects),
        Message::ResolveDouble(double) => state.ask_to_resolve(*double),
        Message::CheckForUpdate => state.check_for_update(&mut effects),
        Message::UpdateChecked { slug, result } => {
            state.update_checked(&slug, result, &mut effects)
        }
        Message::UpdateFont(slug) => state.update_fonts(vec![slug], &mut effects),
        Message::UpdateAllFonts => {
            let slugs = state.font_updates.keys().cloned();
            let mut slugs: Vec<String> = slugs.collect();
            slugs.sort();
            state.update_fonts(slugs, &mut effects);
        }
        Message::DismissUpdates => state.updates_dismissed = true,
        Message::ToggleUpdateChecks => {
            let preferences = &mut state.yafa_state.preferences;
            preferences.check_font_updates = !preferences.check_font_updates;
            effects.push(AppEffect::SaveStateOnly);
            state.check_all_for_updates(&mut effects);
        }
        Message::CheckAppVersion => {
            if !state.is_checking_app {
                state.is_checking_app = true;
                effects.push(AppEffect::CheckAppVersion { is_asked: true });
            }
        }
        Message::AppVersionChecked { is_asked, result } => {
            state.app_version_checked(is_asked, result)
        }
        Message::DismissAppUpdate => {
            state.app_updates.dismissed = state.new_app_version.map(|v| v.to_string());
            effects.push(AppEffect::SaveAppUpdates(state.app_updates.clone()));
        }
        Message::ToggleAppUpdateChecks => {
            state.app_updates.check = !state.app_updates.check;
            effects.push(AppEffect::SaveAppUpdates(state.app_updates.clone()));
        }
        Message::ToggleWatchDownloads => {
            state.watch_downloads = !state.watch_downloads;
            state.downloads.clear();
            effects.push(AppEffect::SaveWatchDownloads(state.watch_downloads));
        }
        Message::FontsDownloaded(files) => state.fonts_downloaded(files),
        Message::ImportDownloads => {
            let files = std::mem::take(&mut state.downloads);
            state.import_paths_picked(files, &mut effects);
        }
        Message::DismissDownloads => state.downloads.clear(),
        Message::CopyAppDetails => {
            effects.push(AppEffect::CopyToClipboard(state.app_details()));
            state.notify(ToastNotice::info("Copied the version and your system."));
        }
        Message::AskRebuild(rebuild) => state.ask_rebuild(rebuild),
        Message::ModalTextChanged(text) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.modal_text = text;
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::ModalFontSizeChanged(size) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.modal_size_px = size.clamp(12.0, 120.0);
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::SetModalMode(mode) => state.set_modal_mode(mode, &mut effects),
        Message::ModalLetterSpacingChanged(em) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.letter_spacing_em = em.clamp(-0.08, 0.25);
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::ModalLineHeightChanged(lh) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.line_height = lh.clamp(1.0, 2.2);
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::ModalCoverageInputChanged(val) => {
            state.modal_coverage_input_changed(val, &mut effects)
        }
        Message::TextCoverageChecked {
            font,
            text,
            coverage,
        } => state.text_coverage_checked(font, text, coverage),
        Message::SelectModalStyle(idx) => state.select_modal_style(idx, &mut effects),
        Message::ToggleOpenTypeFeature(tag) => state.toggle_open_type_feature(tag, &mut effects),
        Message::SelectCharsetGroup(idx) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.show_glyphs(idx, 0);
            }
            effects.extend(state.drawer_glyph_render_effect());
        }
        Message::SetGlyphPage(page) => {
            if let Some(drawer) = &mut state.drawer
                && page * GLYPHS_PER_PAGE < drawer.glyph_count()
            {
                drawer.show_glyphs(drawer.selected_charset_idx, page);
            }
            effects.extend(state.drawer_glyph_render_effect());
        }
        Message::GlyphPointedAt(character) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.pointed_glyph = Some(character);
            }
        }
        Message::CopyGlyph(character) => {
            let code = code_point(character);
            effects.push(AppEffect::CopyToClipboard(character.to_string()));
            state.notify(ToastNotice::info(format!(
                "Copied \"{character}\" ({code})."
            )));
        }
        Message::AxisChanged { tag, value } => state.axis_changed(tag, value, &mut effects),
        Message::ResetAxes => state.reset_axes(&mut effects),
        Message::SelectNamedInstance(idx) => state.select_named_instance(idx, &mut effects),
        Message::ToggleCollectionMembership { collection, slug } => {
            state.toggle_collection_membership(collection, slug, &mut effects)
        }
        Message::CustomTagInputChanged(val) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.custom_tag_input = val;
            }
        }
        Message::AddCustomTag => state.add_custom_tag(&mut effects),
        Message::RemoveCustomTag { slug, tag } => {
            state.remove_custom_tag(&slug, &tag);
            let name = state.family_name(&slug);
            state.undoable = Some(format!("Removed the tag '{tag}' from {name}."));
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::SelectSourceOffer(idx) => state.select_source_offer(idx, &mut effects),
        Message::CopyFontInfo(kind) => state.copy_font_info(kind, &mut effects),
        Message::RevealInFolder(slug) => state.reveal_in_folder(slug, &mut effects),
        Message::RevealPath(path) => {
            effects.push(AppEffect::RevealFolder(path));
        }
        Message::OpenExternalUrl(url) => {
            if url.starts_with("http://") || url.starts_with("https://") {
                effects.push(AppEffect::OpenExternalUrl(url));
            }
        }

        // --- Side-by-side comparison / pairing ---
        Message::ToggleCompareFont(id_or_slug) => {
            state.toggle_compare_font(id_or_slug, &mut effects)
        }
        Message::OpenCompareModal => state.open_compare_modal(&mut effects),
        Message::CloseCompareModal => {
            state.show_compare = false;
        }
        Message::ClearCompareFonts => {
            state.compare_items.clear();
            state.show_compare = false;
        }
        Message::SetComparePairingMode(pairing) => {
            state.set_compare_pairing_mode(pairing, &mut effects)
        }
        Message::SwapCompareOrder => state.swap_compare_order(&mut effects),
        Message::CompareHeadingTextChanged(text) => {
            state.compare_heading_changed(text, &mut effects)
        }
        Message::CompareBodyTextChanged(text) => state.compare_body_changed(text, &mut effects),
        Message::ChangeCompared { card_id, change } => {
            state.change_compared(&card_id, change, &mut effects)
        }
        Message::CompareSpecimenRendered {
            card_id,
            font,
            bitmap,
        } => state.compare_specimen_rendered(card_id, font, bitmap),

        // --- Phase 5: Collection export, WOFF2 toggle, cache management & folder switching ---
        Message::ExportCollection(collection) => state.export_collection(collection, &mut effects),
        Message::FamiliesExported {
            title,
            path,
            result,
        } => state.families_exported(title, path, result),
        Message::ToggleEditPreviews => state.toggle_edit_previews(&mut effects),
        Message::SetPreviewAlignment(alignment) => {
            if state.yafa_state.preferences.preview_alignment != alignment {
                state.yafa_state.preferences.preview_alignment = alignment;
                effects.push(AppEffect::SaveStateOnly);
                effects.extend(state.drawer_render_effect());
                effects.extend(state.compare_render_effects());
            }
        }
        Message::ToggleConvertWoff2 => {
            state.yafa_state.preferences.convert_woff2_on_import =
                !state.yafa_state.preferences.convert_woff2_on_import;
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::SetPreviewCacheCapMb(cap_mb) => {
            state.set_preview_cache_cap_mb(cap_mb, &mut effects)
        }
        Message::ClearPreviewCache => {
            effects.push(AppEffect::ClearPreviewCache);
        }
        Message::PreviewCacheCleared(result) => state.preview_cache_cleared(result),
        Message::DiagnosticsLoaded {
            cache_stats,
            provider_sync_times,
        } => {
            state.preview_cache_stats = Some(cache_stats);
            state.provider_last_synced = provider_sync_times;
        }
        Message::PickNewLibraryFolder => {
            effects.push(AppEffect::PickNewLibraryFolderDialog);
        }
        Message::NewLibraryFolderPicked(Some(new_root)) => {
            state.new_library_folder_picked(new_root, &mut effects)
        }
        Message::NewLibraryFolderPicked(None) => {}
        Message::Noop => {}
    }

    effects
}
