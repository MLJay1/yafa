//! Keeps track of what the user changed in `yafa.toml`.
//!
//! The file also changes for other reasons: an install finishes, a sync app brings a newer
//! version. Each edit is therefore stored as a difference, which can be repeated on top of
//! whatever the file contains by then.

use std::sync::Arc;

use yafa_core::YafaState;

#[derive(Debug, Clone)]
pub struct StateEdit {
    /// Counts up with every edit.
    pub revision: u64,
    pub before: Arc<YafaState>,
    pub after: Arc<YafaState>,
}

#[derive(Debug, Clone, Default)]
pub struct EditLog {
    /// The state after the newest edit.
    recorded: Arc<YafaState>,
    last_revision: u64,
    unsaved: Vec<StateEdit>,
}

impl EditLog {
    /// Notes everything that changed since the last call as one edit.
    pub fn record(&mut self, current: &YafaState) {
        if *self.recorded == *current {
            return;
        }
        let after = Arc::new(current.clone());
        self.last_revision += 1;
        self.unsaved.push(StateEdit {
            revision: self.last_revision,
            before: std::mem::replace(&mut self.recorded, Arc::clone(&after)),
            after,
        });
    }

    /// Edits that may not be on disk yet, oldest first.
    pub fn unsaved(&self) -> &[StateEdit] {
        &self.unsaved
    }

    pub fn has_unsaved(&self, current: &YafaState) -> bool {
        !self.unsaved.is_empty() || *self.recorded != *current
    }

    /// All edits up to `revision` are on disk.
    pub fn saved(&mut self, revision: u64) {
        self.unsaved.retain(|edit| edit.revision > revision);
    }

    /// Repeats the edits that `loaded` doesn't contain yet and returns the result.
    /// `revision` is the last edit that was on disk when `loaded` was read.
    pub fn rebase(&mut self, loaded: YafaState, revision: u64, current: &YafaState) -> YafaState {
        self.saved(revision);
        let mut state = loaded;
        for edit in &self.unsaved {
            state.apply_edit(&edit.before, &edit.after);
        }
        // Changes that are only saved along with the next edit, such as the sample text.
        let recorded = Arc::new(state.clone());
        state.apply_edit(&self.recorded, current);
        self.recorded = recorded;
        state
    }

    /// Forgets unsaved edits because the user chose another version of the file.
    pub fn discard(&mut self, current: &YafaState) {
        self.unsaved.clear();
        self.recorded = Arc::new(current.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_made_while_the_library_is_read_are_kept() {
        let mut log = EditLog::default();
        let mut current = YafaState::default();
        current.set_favorite("saved", true);
        log.record(&current);
        current.set_favorite("late", true);
        current.set_family_active("lato", true);
        log.record(&current);
        current.preferences.sample_text = Some("Typing".into());

        // Read after the first edit was saved, together with something newly installed.
        let mut loaded = YafaState::default();
        loaded.set_favorite("saved", true);
        loaded.set_family_active("installed", true);
        let current = log.rebase(loaded, 1, &current);
        assert!(current.favorites.contains("saved") && current.favorites.contains("late"));
        assert_eq!(current.active.len(), 2);
        assert_eq!(current.preferences.sample_text.as_deref(), Some("Typing"));

        assert_eq!(log.unsaved().len(), 1);
        log.record(&current);
        assert_eq!(log.unsaved().len(), 2, "the sample text is saved as well");
        log.saved(3);
        assert!(!log.has_unsaved(&current));
    }

    #[test]
    fn something_removed_elsewhere_does_not_come_back() {
        let mut log = EditLog::default();
        let mut current = YafaState::default();
        current.set_favorite("old", true);
        log.record(&current);
        log.saved(1);

        let current = log.rebase(YafaState::default(), 1, &current);
        assert!(current.favorites.is_empty());
        assert!(!log.has_unsaved(&current));
    }
}
