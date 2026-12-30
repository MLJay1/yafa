//! New versions of installed fonts: looking for them, and getting them.

use std::collections::HashMap;

use yafa_core::{FamilySummary, FormatPreference};
use yafa_sources::{
    AppVersion, FontSourceOffer, InstalledVersion, MergedCatalogFamily, UpdateStatus,
};

use super::overview::offers_of;
use super::{AppEffect, AppState, LoadStatus, ToastNotice};
use crate::installs::InstallJob;
use crate::library::{Rebuild, UpdateCheck};
use crate::linking::online_slug;

impl AppState {
    pub(super) fn app_version_checked(
        &mut self,
        is_asked: bool,
        result: Result<AppVersion, String>,
    ) {
        if is_asked {
            self.is_checking_app = false;
        }
        match result {
            Ok(version) => {
                let own = AppVersion::parse(env!("CARGO_PKG_VERSION"));
                self.new_app_version = (Some(version) > own).then_some(version);
                if is_asked && self.new_app_version.is_none() {
                    self.notify(ToastNotice::info("You have the newest version of Yafa."));
                }
            }
            Err(problem) if is_asked => {
                self.report_failure(format!("Could not look for a new version: {problem}."));
            }
            // Without a connection, the next start tries again.
            Err(_) => {}
        }
    }

    /// The new version of Yafa, unless the user has closed the notice about it.
    pub(crate) fn announced_app_version(&self) -> Option<AppVersion> {
        let dismissed = self.app_updates.dismissed.as_deref();
        self.new_app_version
            .filter(|version| dismissed != Some(version.to_string().as_str()))
    }

    /// What helps with a bug report, without anything about the user.
    pub(super) fn app_details(&self) -> String {
        format!(
            "Yafa {}, {} {}, {} theme, {} fonts in the library, {} in the system",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.appearance.design.label(),
            self.local_families.len(),
            self.system_family_counts().0,
        )
    }

    /// Where an installed font can be updated from, and in which format.
    fn update_offer<'a>(
        &self,
        family: &FamilySummary,
        online: &'a MergedCatalogFamily,
    ) -> Option<(FormatPreference, &'a FontSourceOffer)> {
        let source = family.source.as_deref()?;
        let offer = offers_of(online)
            .find(|offer| offer.provider.as_str() == source && offer.download_url.is_some())?;
        let files = self.local_files_by_family.get(&family.slug)?;
        if files.iter().any(|file| file.is_variable) {
            let format = FormatPreference::VariablePreferred;
            return offer.is_variable.then_some((format, offer));
        }
        Some((FormatPreference::StaticPreferred, offer))
    }

    fn find_update_offer(&self, slug: &str) -> Option<(FormatPreference, &FontSourceOffer)> {
        let family = self.local_families.iter().find(|f| f.slug == slug)?;
        let online = online_slug(family);
        let online = self.online_families.iter().find(|f| f.slug == online)?;
        self.update_offer(family, online)
    }

    /// What to ask the source of a font about. Its version is in `family.toml`.
    fn installed_version(&self, slug: &str, offer: &FontSourceOffer) -> InstalledVersion {
        let files = self.local_files_by_family.get(slug);
        InstalledVersion {
            slug: slug.to_string(),
            offer: offer.clone(),
            version: None,
            installed_at: files.and_then(|files| files.iter().map(|f| f.mtime_secs).max()),
        }
    }

    /// Looks for new versions of all fonts, once after the start.
    pub(super) fn check_all_for_updates(&mut self, effects: &mut Vec<AppEffect>) {
        if self.has_checked_updates
            || !self.yafa_state.preferences.check_font_updates
            || self.is_syncing_catalog
            || self.catalog_status != LoadStatus::Done
            || self.save_block_reason().is_some()
        {
            return;
        }
        self.has_checked_updates = true;
        let online: HashMap<&str, &MergedCatalogFamily> = self
            .online_families
            .iter()
            .map(|family| (family.slug.as_str(), family))
            .collect();
        let fonts: Vec<InstalledVersion> = self
            .local_families
            .iter()
            .filter_map(|family| {
                let (_, offer) = self.update_offer(family, online.get(online_slug(family))?)?;
                self.is_provider_enabled(offer.provider.as_str())
                    .then(|| self.installed_version(&family.slug, offer))
            })
            .collect();
        if !fonts.is_empty() {
            effects.push(AppEffect::CheckAllForUpdates(fonts));
        }
    }

    pub(crate) fn drawer_slug(&self) -> Option<&str> {
        self.drawer.as_ref().map(|drawer| drawer.slug.as_str())
    }

    /// Whether the source of the font in the overview can be asked for a new version.
    pub(crate) fn can_check_for_update(&self) -> bool {
        self.drawer.as_ref().is_some_and(|drawer| {
            drawer.is_installed
                && !self.has_update(&drawer.slug)
                && self.find_update_offer(&drawer.slug).is_some()
        })
    }

    pub(super) fn check_for_update(&mut self, effects: &mut Vec<AppEffect>) {
        if self.checking_update.is_none()
            && let Some(drawer) = &self.drawer
            && let Some((_, offer)) = self.find_update_offer(&drawer.slug)
        {
            let font = self.installed_version(&drawer.slug, offer);
            self.checking_update = Some(font.slug.clone());
            effects.push(AppEffect::CheckForUpdate(font));
        }
    }

    pub(super) fn update_checked(
        &mut self,
        slug: &str,
        result: Result<UpdateCheck, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        // Otherwise another library has been opened since.
        if self.checking_update.as_deref() != Some(slug) {
            return;
        }
        self.checking_update = None;
        let name = self.family_name(slug);
        let status = match result {
            Ok(check) => {
                if let Some(snapshot) = check.snapshot {
                    self.library_reloaded(snapshot, effects);
                }
                check.status
            }
            Err(problem) => UpdateStatus::Failed(problem),
        };
        self.notify(match status {
            UpdateStatus::Available(_) => {
                ToastNotice::info(format!("There is a new version of '{name}'."))
            }
            UpdateStatus::UpToDate(_) => ToastNotice::info(format!("'{name}' is up to date.")),
            UpdateStatus::CannotTell(_) => ToastNotice::info(format!(
                "The source of '{name}' doesn't say how old its files are. Yafa will notice the \
                 next version."
            )),
            UpdateStatus::Failed(reason) => ToastNotice::warning(format!(
                "Could not look for a new version of '{name}': {reason}."
            )),
        });
    }

    /// Whether there is a new version, which isn't being installed yet.
    pub(crate) fn has_update(&self, slug: &str) -> bool {
        self.font_updates.contains_key(slug)
            && self.catalog_status == LoadStatus::Done
            && !self.install_job(slug).is_some_and(InstallJob::is_running)
    }

    /// Installed fonts with a new version.
    pub fn outdated_fonts(&self) -> Vec<&FamilySummary> {
        if self.font_updates.is_empty() {
            return Vec::new();
        }
        let families = self.local_families.iter();
        families.filter(|f| self.has_update(&f.slug)).collect()
    }

    pub(super) fn update_fonts(&mut self, slugs: Vec<String>, effects: &mut Vec<AppEffect>) {
        let mut is_offered = false;
        for slug in slugs {
            if !self.has_update(&slug) {
                continue;
            }
            let found = self.find_update_offer(&slug);
            if let Some((format, offer)) = found.map(|(format, offer)| (format, offer.clone())) {
                is_offered = true;
                let name = self.family_name(&slug);
                let update = Some(Rebuild::Update(format));
                effects.extend(self.start_install(slug, name, offer, update));
            }
        }
        if !is_offered {
            self.notify(ToastNotice::warning(
                "The source doesn't offer this font any more.",
            ));
        }
    }
}
