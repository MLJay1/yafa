//! Keeps track of what the user changed in `yafa.toml`.
//!
//! The file also changes for other reasons: an install finishes, a sync app brings a newer
//! version. Each edit is therefore stored as a difference, which can be repeated on top of
//! whatever the file contains by then.

use std::collections::VecDeque;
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
    pub fn record(&mut self, current: &YafaState) -> Option<&StateEdit> {
        if *self.recorded == *current {
            return None;
        }
        let after = Arc::new(current.clone());
        self.last_revision += 1;
        self.unsaved.push(StateEdit {
            revision: self.last_revision,
            before: std::mem::replace(&mut self.recorded, Arc::clone(&after)),
            after,
        });
        self.unsaved.last()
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

/// How many steps can be taken back.
const MAX_UNDO_STEPS: usize = 20;

/// Something the user did to fonts, collections or tags and can take back.
#[derive(Debug, Clone)]
pub struct UndoStep {
    pub id: u64,
    /// What was done, as a sentence.
    pub label: String,
    before: Arc<YafaState>,
    after: Arc<YafaState>,
}

impl UndoStep {
    /// Takes back only what this step changed. Whatever has happened since stays as it is.
    pub fn revert(&self, state: &mut YafaState, is_installed: impl Fn(&str) -> bool) {
        if let Some((old_name, new_name)) = self.renamed_collection() {
            // The collection can have other fonts by now.
            state.rename_collection(new_name, old_name);
            return;
        }
        let mut target = YafaState::clone(&self.before);
        // Settings that were saved along with this step have nothing to do with it.
        target.preferences = self.after.preferences.clone();
        // A font that was uninstalled in the meantime can't be active.
        for slug in self.before.active.keys().filter(|slug| !is_installed(slug)) {
            match self.after.active.get(slug) {
                Some(selection) => target.active.insert(slug.clone(), selection.clone()),
                None => target.active.remove(slug),
            };
        }
        state.apply_edit(&self.after, &target);
    }

    /// The old and the new name, if that is what this step changed.
    fn renamed_collection(&self) -> Option<(&str, &str)> {
        let (before, after) = (&self.before.collections, &self.after.collections);
        let (old, members) = before.iter().find(|(name, _)| !after.contains_key(*name))?;
        let (new, new_members) = after.iter().find(|(name, _)| !before.contains_key(*name))?;
        (members == new_members).then_some((old, new))
    }
}

/// The newest steps that can be taken back, oldest first.
#[derive(Debug, Clone, Default)]
pub struct UndoStack {
    steps: VecDeque<UndoStep>,
    last_id: u64,
}

impl UndoStack {
    pub fn push(&mut self, label: String, edit: &StateEdit) -> u64 {
        if self.steps.len() == MAX_UNDO_STEPS {
            self.steps.pop_front();
        }
        self.last_id += 1;
        self.steps.push_back(UndoStep {
            id: self.last_id,
            label,
            before: Arc::clone(&edit.before),
            after: Arc::clone(&edit.after),
        });
        self.last_id
    }

    /// The step that was done last.
    pub fn pop(&mut self) -> Option<UndoStep> {
        self.steps.pop_back()
    }

    /// A certain step, whatever has been done since.
    pub fn take(&mut self, id: u64) -> Option<UndoStep> {
        let place = self.steps.iter().position(|step| step.id == id)?;
        self.steps.remove(place)
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Does something and returns the step that takes it back.
    fn step(state: &mut YafaState, change: impl FnOnce(&mut YafaState)) -> UndoStep {
        let mut log = EditLog::default();
        log.discard(state);
        change(state);
        let mut stack = UndoStack::default();
        stack.push("Changed.".into(), log.record(state).unwrap());
        stack.pop().unwrap()
    }

    #[test]
    fn a_step_is_taken_back_without_touching_anything_else() {
        let mut state = YafaState::default();
        state.set_file_active("lato", "Lato-Bold.ttf", true);
        state.set_family_active("inter", true);
        state.add_to_collection("Kit", "lato");
        let active = state.active.clone();
        let step = step(&mut state, |state| {
            state.active.clear();
            state.preferences.sample_text = Some("Typed before".into());
        });

        // Something else happens afterwards.
        state.set_family_active("rubik", true);
        state.set_favorite("lato", true);
        state.add_to_collection("Kit", "rubik");
        step.revert(&mut state, |_| true);
        state.set_family_active("rubik", false);
        assert_eq!(state.active, active, "with single files as before");
        assert!(state.favorites.contains("lato"));
        assert_eq!(state.collections["Kit"].len(), 2);
        assert_eq!(
            state.preferences.sample_text.as_deref(),
            Some("Typed before")
        );
    }

    #[test]
    fn a_font_that_is_gone_does_not_become_active_again() {
        let mut state = YafaState::default();
        state.set_family_active("lato", true);
        state.set_family_active("inter", true);
        let step = step(&mut state, |state| state.active.clear());
        step.revert(&mut state, |slug| slug == "inter");
        assert_eq!(state.active.keys().collect::<Vec<_>>(), ["inter"]);
    }

    #[test]
    fn a_renamed_collection_keeps_fonts_that_were_added_since() {
        let mut state = YafaState::default();
        state.add_to_collection("Kit", "lato");
        let step = step(&mut state, |state| {
            state.rename_collection("Kit", "Client");
        });
        state.add_to_collection("Client", "inter");
        step.revert(&mut state, |_| true);
        assert_eq!(state.collections.keys().collect::<Vec<_>>(), ["Kit"]);
        assert_eq!(state.collections["Kit"].len(), 2);
    }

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
