# Yafa

Font manager for Windows and Linux, in Rust with iced 0.14. Crates: `yafa-core` (library folder,
settings, index, import), `yafa-sources` (online sources, downloads), `yafa-render` (text),
`yafa-os` (everything that differs between systems), `yafa-gui` (the app).
Plans, and reasons behind finished work: `PLAN.local.md`, if present. Read the parts your task touches.

## Fonts and settings can't be replaced
- Never run tests or experiments on the real `YafaFonts/` folder, `yafa` settings or cache. Use a copy.
- `YafaFonts/` is the only source of truth. Everything in the cache must be safe to delete.
- Remove or replace a user's font files only with `yafa_os::move_to_trash`. Delete an imported file
  only once all its fonts are verifiably in the library.
- Never overwrite an unreadable `yafa.toml`. Save changes as edits (`YafaState::apply_edit` through
  `LibraryAccess`), because sync tools may change the file at the same time.
- Automatic changes must respect `FamilyManifest::details_edited`.

## Privacy and foreign data
- Open links only with `yafa_os::open_web_url`. Catalog data is untrusted.
- The log never contains personal information: no paths, font names, texts or system messages.
  `log_file.rs` only accepts numbers and words from the source code. Keep it that way.
- Never query fontsquirrel.com: its `robots.txt` bans AI crawlers.

## Code
- `apply_message` and everything in `yafa-gui/src/state/` stays free of file, network and OS access.
  Return an `AppEffect` and run it in `runtime.rs`.
- Platform code belongs in `yafa-os`.
- No slow work in `main` or `YafaApp::boot`. Read `startup.rs` before you touch window settings or
  graphics: mistakes there bring back a flash or a start that takes two seconds longer.
- Users read **Yafa** and **System**. Crates, paths, registry markers and the `application_id` stay
  lowercase `yafa`; renaming them breaks existing installations.
- iced 0.14: `.center_x(Length::Fill)` and `.center_y(Length::Fill)` silently replace a fixed width
  or height set before.
- iced 0.14: parts that come and go need a fixed place or a key (`VirtualColumn`, the root `stack!`).
  Otherwise lists jump back to the top.

## Checks
- While working: only the tests of what you changed, e.g. `cargo test -p yafa-gui --test selection_tests`.
- Once, when everything asked for is done: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`. Repeat only what
  failed.
- Docs or text files only: no checks.
- Layout, styling or widgets changed: draw only the affected group and look at 1–3 pictures in
  `target/ui-snapshots/`, plus the smallest window (900×600) if space is tight. Not for wording or logic.
  `cargo test -p yafa-gui --test ui_snapshots -- --ignored snapshots_of_the_settings`
  Find the group by searching the test file for the message or PNG name.
- Leave Linux and the full set of pictures to GitHub, which checks both on every push. If a run
  fails, fix it.
- No release build unless the user asks: it takes the longest, and they build the app themselves.
- Bug fixes, and logic that could lose data or fail unnoticed, get a test. Nothing else needs one.
- Online sources: use mock answers. If one live check is worth it, don't wait for rate limits.
- Never open windows, take focus, or use the clipboard, Recycle Bin or administrator prompt on the
  user's desktop: it interrupts their work.
- Say what wasn't tested.

## Plan and workspace
- Keep `PLAN.local.md` current when work finishes: remove completed plans, update the order, add
  non-obvious reasons to the reference, and list what wasn't tried in the running app.
  Stale plans cause duplicate or conflicting work across sessions.
- It is the only file for notes. Delete temporary scripts, test outputs and stray notes before
  finishing, and never commit `*.local.md`.

## Commits
- Commit and push finished work to `main` without asking, one topic per commit. No branches: one
  person works here. Other sessions may be working too, so leave out changes you didn't make.
- Ask before releases and tags. A tag `v1.2.3` publishes that version to everyone.

## Changing this file
Every agent reads it every time. A rule needs a reason and must prevent a mistake that happened, real
harm that compiler and tests don't catch, or save measurable time. Delete those that don't.
