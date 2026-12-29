# Yafa Rules for Agents

## Checks: as few as possible
- **While working:** run only the tests of what you changed, e.g. `cargo test -p yafa-gui --test selection_tests`.
- **Once, before you commit code:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`. Don't repeat a check that passed unless code changed since. Changes to text files only need none.
- **Leave to GitHub:** Linux, and the full set of UI snapshots. Both run on every push. If a run fails, fix it.
- **Release builds** only when the user wants to try the app or for a release, with `scripts/build-release.ps1` on Windows. They take the longest.
- **New tests** only for fixed bugs and for logic that could lose data or fail unnoticed. Not for wording, layout or simple getters.
- **Online sources:** use mock answers. If one live check is worth it, don't wait for rate limits; say what is untested. Never query fontsquirrel.com, its `robots.txt` bans AI crawlers.

## Look at visual changes
- After changes to layout, styling or widgets, draw only the affected group and look at 1–3 pictures in `target/ui-snapshots/`. Add the smallest window (900×600) if space is tight. Skip this for wording and logic.
  `cargo test -p yafa-gui --test ui_snapshots -- --ignored snapshots_of_the_settings`
  Find the group by searching the test file for the message or PNG name.
- Never open app windows or move the mouse on the user's desktop. They are working there.

## Never lose user data
- Never run tests or experiments on the real `YafaFonts/` folder, `yafa` settings or cache. Use a copy.
- `YafaFonts/` is the only source of truth. Everything in the cache must be safe to delete.
- Remove or replace a user's font files only with `yafa_os::move_to_trash`. Delete an imported file only once all its fonts are verifiably in the library.
- Never overwrite an unreadable `yafa.toml`. Save changes as edits (`YafaState::apply_edit` through `LibraryAccess`), because sync tools may change the file at the same time.
- Automatic changes must respect `FamilyManifest::details_edited`.
- Open links only with `yafa_os::open_web_url`. Catalog data is untrusted.

## Code
- `apply_message` and everything in `yafa-gui/src/state/` stays free of file, network and OS access. Return an `AppEffect` and run it in `runtime.rs`.
- Platform code belongs in `yafa-os`.
- No slow work in `main` or `YafaApp::boot`. Read `startup.rs` before you touch window settings or graphics.
- Users read **Yafa** and **System**. Crates, paths, registry markers and the `application_id` stay lowercase `yafa`; renaming them breaks existing installations.
- iced 0.14: `.center_x(Length::Fill)` and `.center_y(Length::Fill)` silently replace a fixed width or height set before.
- iced 0.14: parts that come and go need a fixed place or a key (`VirtualColumn`, the root `stack!`). Otherwise lists jump back to the top.

## Git
- Commit and push finished work to `main` without asking. Ask before releases and tags.
- Don't commit reports, plans or scratch files.

## This file
- Add a rule only if breaking it does real harm that the compiler, tests and code comments don't catch. Remove rules that no longer meet this.
