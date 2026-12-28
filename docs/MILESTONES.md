# yafa — Feature Milestone Plan

> **How to use this document:** Each milestone below is a self-contained, single-session unit of work sized for one focused prompt. Milestones are ordered so shared infrastructure comes first and **Milestone 6 (Tooltips & Shortcut Rebinding)** runs last to cover every control and setting introduced in Milestones 1–5.
>
> **Mandatory rules for every milestone** (see [AGENTS.md](../AGENTS.md)):
> - Never open visible GUI windows or hijack desktop input during verification.
> - Follow the `iced 0.14` layout invariant: `.center_x(Length::Fill)` / `.center_y(Length::Fill)` overwrites prior `.width(Fixed)` / `.height(Fixed)`.
> - After any `crates/yafa-gui` change, add/update scenes in `crates/yafa-gui/tests/ui_snapshots.rs`, run headless snapshots (`cargo test -p yafa-gui --test ui_snapshots -- --ignored --nocapture`), and visually inspect every new/affected PNG.
> - Finish each milestone with `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, headless snapshot inspection, release build (`target/release/yafa.exe`, copied to `target/app/yafa.exe`), and a clean commit.

---

## Overview

| Milestone | Theme | Approved Features Covered | Primary Crates |
| :--- | :--- | :--- | :--- |
| **M1** | Import Picker, System Copy & Overview Copy Actions | #1, #2 | `yafa-gui`, `yafa-core` |
| **M2** | Categorized Filter & Tag Popover, Main-Bar Filters & Batch/Custom Tagging | #3, #4 | `yafa-core`, `yafa-sources`, `yafa-gui` |
| **M3** | Overview Specimen Power Tools (Waterfall, Glyph Browser, Named `fvar` Instances) | #5, #8, #11 | `yafa-render`, `yafa-gui` |
| **M4** | Local Metadata Editor, Format Switch, Custom Preview Colors & Compare Controls | #6, #9, #13 | `yafa-core`, `yafa-gui` |
| **M5** | Right-Click Context Menu & Quick Profile Workflows + `Ctrl+Z` Undo | #7, #10 | `yafa-gui` |
| **M6** | App-Wide Hover Tooltips, `?` Shortcuts Overlay & Shortcut Rebinding Menu | #12 + Shortcut Rebinding | `yafa-core`, `yafa-gui` |

---

## Milestone 1: Import Picker, System Copy & Overview Copy Actions

**Status: complete.** Decisions that later milestones should know about:
- File dialogs show either files or folders, so the sidebar has two buttons: `Import Fonts…` and `Folder…`.
- `AppEffect::CopyToClipboard(String)` holds only the text. The reducer shows the toast itself (`AppState::copy_font_info`), and the copied texts are built in `crates/yafa-gui/src/copy.rs`.
- Copies of system fonts are not activated, because apps would list the family twice.

**Goal:** Remove drag-and-drop friction for local imports, let designers adopt OS/System fonts into their portable library, and provide 1-click copy actions exclusively inside the Font Overview modal.

### Scope
1. **In-App "Import Fonts…" Picker (#1a):**
   - Add an `Import Fonts…` button in the left sidebar (near `Settings` / `Refresh`, or in the My Library / empty-library header) that opens `rfd::AsyncFileDialog` supporting font files (`.ttf`, `.otf`, `.ttc`, `.zip`, plus `.woff2` when conversion is enabled) and/or a folder picker (`Import Files…` / `Import Folder…` or combined menu).
   - Feed selected paths directly into the existing `AppEffect::ImportDroppedPaths(paths)` pipeline so collision dialogs, duplicate detection, and SQLite indexing work identically to drag-and-drop.
2. **"Copy to My Library" for System Fonts (#1b):**
   - In the Font Overview modal when `drawer.source_view == NavView::System`, show a `Copy to My Library` primary button (disabled / showing `In Library` badge if that slug already exists in `local_families`).
   - Collect all file paths belonging to that system font family (from `state.system_fonts` matching `slug`) and run a background `ingest_with_options` with `source_label: Some("system")` and `InstallFamily { slug, name }`, then reload the library and show a toast confirming the copy.
3. **One-Click Copy Actions — Overview Modal ONLY (#2):**
   - **Strict UX constraint:** Keep copy controls **strictly inside the Font Overview modal** — do **not** add copy buttons to grid cards or compact rows.
   - Add compact copy actions in the Overview modal header / details area using `iced::clipboard::write`:
     - **Copy Name** (copies exact family name, e.g. `Inter`).
     - **Copy CSS** (copies `font-family: '<Name>', <generic>;` plus an `@import` / `<link>` snippet when the font comes from Google Fonts, Fontshare, or Fontsource).
     - **Copy License / Attribution** (when license text or designer/foundry attribution is available).
   - Emit an `AppEffect::CopyToClipboard { text, feedback }` that runs `iced::clipboard::write(text)` and displays a concise info toast (e.g. `Copied "Inter" to clipboard.`).

### Key Files
- `crates/yafa-gui/src/state/{message.rs, overview.rs, library.rs, reducer.rs}`
- `crates/yafa-gui/src/runtime.rs` (`PickImportFilesDialog`, `CopySystemFamilyToLibrary`, `CopyToClipboard`)
- `crates/yafa-gui/src/sidebar.rs`, `crates/yafa-gui/src/overview.rs`
- `crates/yafa-gui/tests/{gui_state_tests.rs, ui_snapshots.rs}`

### Acceptance Criteria
- Picking `.ttf`/`.otf`/`.zip` files via `Import Fonts…` ingests them into `YafaFonts/library/` and triggers collision dialogs when conflicts occur.
- Copying a System font (including multi-weight families) places its files under `YafaFonts/library/<slug>/` without modifying OS font folders.
- Copy buttons appear **only** inside Overview (never on cards) and emit `AppEffect::CopyToClipboard` with accurate CSS snippets per provider.
- New snapshot(s) verify Overview modal copy bar + System font `Copy to My Library` button.

---

## Milestone 2: Categorized Filter & Tag Popover, Main-Bar Filters & Batch/Custom Tagging

**Status: complete.** Decisions that later milestones should know about:
- `crates/yafa-gui/src/facets.rs` holds the filters (`CardFilters`), what a view offers (`FilterOptions`) and the matching. `filter_panel.rs` draws the panel and the chips in the bar.
- Status, source, scripts and tags always narrow the list down together. `All (AND)` / `Any (OR)` decides within the chosen tags and within the chosen scripts. Sources are always "one of them".
- Scripts are a field of their own (`scripts`), not tags. The ids, names and letters that are looked for are in `crates/yafa-core/src/script.rs`. Chinese, Japanese and Korean are separate instead of one `cjk`.
- Fontsource files hold a single character set, so only that one counts as a script of the font.
- The cache database has schema version 7. Local fonts get their scripts at the next start, online lists are loaded again.
- Custom tags work for fonts that are not installed as well.

**Goal:** Add Provider, Install Status, and Script/Language filters plus Custom/Batch Tagging and AND/OR tag logic **without overcrowding the main workspace bar**.

### Scope
1. **Orderly Categorized Filter & Tag Dropdown/Popover (#3):**
   - **Strict UX constraint:** Do **not** dump 30+ flat tag chips, provider pills, and status toggles onto the main horizontal strip.
   - Keep the meta bar clean and compact:
     - Sticky result count on the left.
     - A **`Filters & Tags`** button (showing active filter count badge, e.g. `Filters (3) ▾`) that opens a structured floating/anchored popover panel (or modal drawer) organized into clear, scannable sections:
       1. **Install Status** (Online view): `All` · `Installed` · `Not Installed`
       2. **Provider / Source** (Online & cross-source views): enabled providers with live counts (`Google Fonts`, `Fontshare`, `Fontsource Open`, `Nerd Fonts`, `Indie Foundries`, `Font Squirrel`)
       3. **Classification**: `sans-serif`, `serif`, `slab`, `display`, `monospace`, `handwriting`, `variable`
       4. **Mood & Style**: `modern`, `editorial`, `friendly`, `vintage`, `sci-fi`, `coding`, `artistic`, `geometric`, `grotesque`, etc.
       5. **Script / Language**: `latin`, `latin-ext`, `cyrillic`, `greek`, `arabic`, `devanagari`, `cjk` (populated from provider subsets / local `cmap` metadata)
       6. **Custom Tags**: all user-defined custom tags from `yafa_state.custom_tags` with counts
     - Inline quick-chips next to the `Filters & Tags` button show **active filters** (each clickable to remove) plus a compact set of top 4–6 quick classification chips only when no filters are active (or a `Clear all` chip whenever filters are active).
   - Include a **`Match: All (AND) | Any (OR)`** toggle and a **`Clear Tags`** button right inside the popover header (#4).
2. **Script / Subset Indexing (#3b):**
   - Persist basic script/subset tags during provider parsing (`GoogleFontsProvider`, `FontsourceProvider`, etc.) and local `skrifa` `cmap` probing during indexing (`yafa-core/src/metadata.rs` — e.g. quick check for Cyrillic/Greek/Arabic/CJK/Devanagari ranges) so Script filtering works for both online and local fonts.
3. **Batch Tagging (#4):**
   - Add a `Tag…` control to the multi-select bottom action bar (`crates/yafa-gui/src/selection.rs`) allowing users to add an existing or new custom tag to all selected fonts at once (or remove a shared custom tag), saved via `SaveStateOnly`.

### Key Files
- `crates/yafa-core/src/{metadata.rs, model.rs}` (optional script tags on local fonts)
- `crates/yafa-sources/src/{model.rs, providers/*}` (expose normalized script/subset tags)
- `crates/yafa-gui/src/{cards.rs, toolbar.rs, selection.rs, view.rs}`
- `crates/yafa-gui/src/state/{mod.rs, model.rs, message.rs, filters.rs, reducer.rs}`
- `crates/yafa-gui/tests/{gui_state_tests.rs, selection_tests.rs, ui_snapshots.rs}`

### Acceptance Criteria
- Meta bar stays single-row, uncluttered, and layout-stable regardless of how many custom tags or providers exist.
- Opening `Filters & Tags` displays orderly categories with live counts; selecting Provider + Install Status + Script + Custom Tag filters accurately in both `AND` and `OR` modes.
- Selecting 2+ cards enables batch-adding/removing custom tags from the selection bar, immediately surfacing those custom tags in the `Custom Tags` section of the filter popover.
- Snapshots verify both the clean collapsed meta bar (with active filter pills) and the open categorized `Filters & Tags` popover.

---

## Milestone 3: Overview Specimen Power Tools (Waterfall, Glyph Browser & Named `fvar` Instances)

**Status: complete.** Decisions that later milestones should know about:
- `OverviewMode` replaces `paragraph_mode`. The waterfall is one picture per size (`WATERFALL_SIZES_PX`), and lines that are too long are cut off at the edge.
- The mode tabs and sliders stay in place when the mode changes. The preview box has a different height in each mode, so the sections below it move.
- The glyph browser shows 72 glyphs per page. Pointing at one shows its code point and glyph ID. Character names are left out, because they would need a Unicode name table.
- Added together with this milestone: **Settings → Appearance** with six themes and a contrast slider. Both are in `config.toml` (`AppConfig.appearance`), so they belong to the computer and not to the library.
- Colors are functions in `crates/yafa-gui/src/theme.rs` (`text_muted()`, `accent()`, …) that follow the theme. New views must use them instead of fixed colors, and new scenes should also be looked at in a light theme.
- The preview background follows the theme until it is switched with the `◐` button. Custom preview colors (M4) belong in `AppState::canvas_palette()` (around previews) and `canvas_colors()` (inside the rendered pictures).

**Goal:** Turn the Font Overview modal into a complete type-specimen workbench with Waterfall sizing, an interactive Unicode Glyph Browser, and 1-click Variable Font named instances.

### Scope
1. **Waterfall Multi-Size Specimen View (#8):**
   - Place cleanly inside the Overview modal as a **3rd mode tab** right beside the existing mode switcher:
     `Headline | Paragraph | Waterfall` (replace `paragraph_mode: bool` with `enum OverviewMode { Headline, Paragraph, Waterfall }`).
   - In `Waterfall` mode, render the Overview's sample text across a vertical stack of standard designer sizes (e.g., `12, 14, 18, 24, 32, 44, 60 px`), each labeled on the left with its pixel size, honoring the active style, variable axes, OpenType features, tracking, and preview alignment.
   - Render waterfall lines cleanly off-thread (either as one composite multi-size specimen in `yafa-render` or a small batched list of `RenderRequest`s under `drawer_slot` so slider drags stay debounced and leak-free).
2. **Variable Font Named Instances (`fvar` presets) (#11):**
   - In `crates/yafa-render/src/raster.rs` (`inspect_font_bytes`), read `sk_font.named_instances()` (`skrifa`) and return `pub named_instances: Vec<NamedInstanceInfo>` (`name: String`, `coordinates: Vec<(String, f32)>`) on `FontInspection`.
   - In `crates/yafa-gui/src/overview.rs`, when `!inspection.named_instances.is_empty()`, display a compact wrap-row (or dropdown if > 12) of clickable instance chips above the variable axis sliders. Clicking an instance sets all matching `drawer.axis_values` and triggers a single re-render; the active chip highlights when slider values match its coordinates.
3. **Interactive Glyph Browser (#5):**
   - Upgrade the Overview modal's `Character Set & Glyphs` section from a single flat image strip into an **Interactive Glyph Browser**:
     - Keep charset group tabs (`Uppercase`, `Lowercase`, `Numerals`, `Punctuation & Currency`, `Extended Latin`, `Cyrillic`, `Greek`, plus `All Mapped` paginated/windowed).
     - Render a clean scrollable grid of glyph tiles (each tile shows the glyph rendered in the inspected font + its `U+XXXX` Unicode codepoint label).
     - Clicking any glyph tile copies the character to the clipboard (reusing M1's `AppEffect::CopyToClipboard`) and shows a brief toast (`Copied "ﬁ" (U+FB01)`), plus an optional hover/selected detail readout showing character name/codepoint and glyph ID.
     - Keep rasterization fast and memory-bounded (render glyph tiles lazily per selected group/page, capped to e.g. 64–96 glyphs per page for huge CJK fonts).

### Key Files
- `crates/yafa-render/src/{types.rs, raster.rs, lib.rs}` (`NamedInstanceInfo`, optional waterfall helper or glyph-tile batch renderer)
- `crates/yafa-gui/src/overview.rs`, `crates/yafa-gui/src/runtime.rs`
- `crates/yafa-gui/src/state/{model.rs, message.rs, overview.rs, reducer.rs}`
- `crates/yafa-gui/tests/{gui_state_tests.rs, ui_snapshots.rs}` and `crates/yafa-render/tests/render_invariants.rs`

### Acceptance Criteria
- `Headline | Paragraph | Waterfall` switches cleanly without layout jumps; Waterfall updates live with variable axes, features, and tracking.
- Opening a variable font with `fvar` named instances (e.g. `OpenSans-VF.ttf`) displays named instance presets and clicking one snaps sliders to exact instance coordinates.
- Clicking a glyph in the Glyph Browser copies the character and displays its `U+XXXX` codepoint.
- Unit tests cover `fvar` named instance extraction; snapshots cover Waterfall mode, Named Instances, and the Interactive Glyph Browser.

---

## Milestone 4: Local Metadata Editor, Format Switch, Custom Preview Colors & Compare Controls

**Status: complete.** Decisions that later milestones should know about:
- `Edit Details` is a button at the top of the overview, and the fields open right below it. The overview does not close while there are unsaved changes; `Escape` says so.
- `family.toml` remembers that details were edited (`details_edited`). From then on, installs and reloads never fill in or replace them, not even fields that were emptied. The search finds notes.
- The buttons for the other format are next to `FAMILY STYLES`. `Rebuild::{Switch, Again}` is an install with `InstallOffer.rebuild` set; the file work is in `library::rebuild_family`. An old file only goes to the Recycle Bin if a new one covers its style (`yafa_core::FontBuild`), so a heavier weight or an italic that the new build lacks stays.
- Preview colors belong to the library (`preview_fg` / `preview_bg` in `yafa.toml`, as `#RRGGBB`). While they are in use, the `◐` button swaps the two. Everything drawn on a preview takes its colors from `AppState::canvas_palette()`.
- `Message::ChangeCompared { card_id, change }` is the only way to change a compared font. Compare renders text for the space it really has (`compare_text_width`) and never scales it, so equal sizes look equal.
- Added together with this milestone: **Settings → Appearance → App icon** with three icons (`AppConfig.appearance.icon`). It changes the window and the taskbar while yafa runs. The icon inside the program file is fixed. Since Milestone 5 the cream tile is the default everywhere, and the program is called `yafa` instead of `yafa-gui` (the crate keeps its name).

**Goal:** Let designers edit local font metadata/notes, switch installed online fonts between Static & Variable builds, test fonts on custom brand colors with WCAG contrast feedback, and fine-tune styles/weights inside the Compare modal.

### Scope
1. **Local Font Details & License Editor (+ Notes) (#9):**
   - Extend `FamilyManifest` (`crates/yafa-core/src/model.rs` — `family.toml`) and SQLite `local_families` (schema migration bump) with `pub notes: Option<String>` (with `#[serde(default)]` for full backwards compatibility).
   - Inside the Overview modal for installed local fonts, add an `Edit Details` toggle revealing clean inline fields for **Designer**, **Foundry**, **License** (dropdown of `LicenseKind`), **Source URL**, and **Notes**, with `Save` / `Cancel`.
   - Saving writes `family.toml` atomically, updates SQLite via a background task, and reloads the library cleanly.
2. **Re-download / Format Switch (`Static ↔ Variable`) for Installed Online Fonts (#13a):**
   - When viewing an installed font in Overview that also has an online catalog offer (matched by slug in `online_families`), show a `Switch to Variable` / `Switch to Static` (or `Re-download`) button if the online offer provides the alternate build.
   - Trigger the existing install pipeline with an explicit per-install `FormatPreference` override (and `CollisionPolicy::Overwrite` after optional confirmation) so users can swap builds in 1 click without uninstalling or losing favorites/collections/tags.
3. **Custom Preview Colors + WCAG Contrast Ratio (#13b):**
   - Persist optional `preview_fg: Option<[u8; 4]>` and `preview_bg: Option<[u8; 4]>` in `UserPreferences` (`yafa.toml`).
   - Add a compact color popover/controls (accessible from the canvas theme toggle area and/or Settings + Overview): curated brand/paper swatches + `#RRGGBB` hex inputs + `Reset to Theme` button.
   - Compute and display the live **WCAG 2.1 contrast ratio** (e.g. `14.2:1 · AAA` / `4.8:1 · AA` / `2.1:1 · Fail`) whenever custom colors are configured.
4. **Compare Modal Style, Weight & Tracking Controls (#6):**
   - Add per-item **style dropdown** (`PreviewStyleOption` list loaded when pinned), **variable `wght` slider** (when the selected style is variable), and **tracking (`letter_spacing_em`) slider** with reset buttons inside both Side-by-Side and Heading+Body views of `crates/yafa-gui/src/compare.rs`.
   - *(Note: true multi-line alignment inside Compare and Overview was already shipped in Round 2.)*

### Key Files
- `crates/yafa-core/src/{model.rs, db.rs, config.rs}` (`notes` in `FamilyManifest`, `preview_fg`/`preview_bg` in `UserPreferences`)
- `crates/yafa-gui/src/{overview.rs, compare.rs, settings.rs, runtime.rs}`
- `crates/yafa-gui/src/state/{model.rs, message.rs, overview.rs, compare.rs, settings.rs, reducer.rs}`
- `crates/yafa-gui/tests/{gui_state_tests.rs, ui_snapshots.rs}`

### Acceptance Criteria
- Editing local font metadata & notes persists across reloads into `family.toml` and immediately updates card foundry/designer/license badges.
- Switching an installed online font from Static to Variable (or vice versa) preserves its collections, favorites, custom tags, and active status.
- Custom preview colors apply cleanly across cards, Overview, and Compare with accurate WCAG 2.1 contrast math (unit-tested) and 1-click reset.
- Compare modal columns/pairs allow selecting distinct styles, variable weights, and tracking per font.

---

## Milestone 5: Right-Click Context Menu & Quick Profile Workflows + `Ctrl+Z` Undo

**Status: complete.** Decisions that later milestones should know about:
- `crates/yafa-gui/src/context_menu.rs` has the whole menu. `AppState::context_menu_entries()` lists the lines, so they can be tested without drawing. An entry sends `Message::MenuChosen(Box<Message>)`, which closes the menu and then handles the message inside.
- `RightPresses` is an invisible layer that reports where the right mouse button is pressed. Inside of the scrolling grid nobody knows the position in the window.
- A right click selects the font, unless it is one of several selected ones. The list of collections therefore always works on the selection (`BatchAction`).
- While the menu is open, `Message::is_grid_shortcut()` lists the keys that only close it. New shortcuts for the grid belong there.
- Undo doesn't need code for each action. `EditLog` stores the state before and after every edit, and `UndoStep` (`edits.rs`) applies the difference backwards, so later changes stay. An action can be undone if it sets `AppState::undoable` to a sentence like "Deactivated 5 fonts.", or calls `notify_undoable`, which also shows a toast with an `Undo` button. Tags, collection members and new collections are covered as well. Settings, installs and uninstalls are not.
- `iced` doesn't say whether a text field has used `Ctrl+Z`. `AppEffect::UndoUnlessTyping` asks for the focus first. Milestone 6 has to keep that when the shortcut can be changed.
- `Deactivate All` leaves active fonts alone whose files are missing right now. Those have their own note (`Forget them`).
- In the sidebar, the button to delete a collection appears under the mouse, because the switch needs its place.

**Goal:** Speed up everyday font management with native-feeling right-click menus, 1-click collection profile toggles in the sidebar, "Deactivate All", and real `Ctrl+Z` Undo.

### Scope
1. **Right-Click Context Menu on Cards & Compact Rows (#7):**
   - Use `mouse_area(...).on_right_press(...)` (capturing cursor coordinates via a tiny cursor-tracking wrapper or `Event::Mouse(CursorMoved)` last-known position) to open a crisp floating context menu positioned at the cursor (clamped inside window bounds so it never clips off-screen).
   - Menu items adapt cleanly to card type and selection state (if right-clicking inside a multi-selection, apply to the selection; otherwise focus that card):
     - `View Family`
     - `Activate` / `Deactivate` (local) or `Install` (online) or `Copy to My Library` (system)
     - `Favorite` / `Unfavorite`
     - `Add to Collection ▸` (or submenu/inline list)
     - `Add to Compare` / `Remove from Compare`
     - `Reveal in Folder` (installed local/system)
     - `Uninstall…` (installed local, red danger item)
   - Clicking outside, pressing `Esc`, or scrolling dismisses the menu.
2. **Quick Profile Workflows (#10):**
   - **"Deactivate All" in Active View:** Show a `Deactivate All` button (with confirmation dialog when > 1 font is active) in the Active view banner/header so designers can clear their active session cleanly before switching client projects.
   - **Sidebar Collection Active Indicator & Quick Toggle:** Show a subtle active-status dot (`●` green when all local members are active, half/amber when partially active, muted when none active) and a compact hover/inline quick-toggle switch right on each collection row in the sidebar to activate/deactivate the whole collection in 1 click without leaving the current view.
3. **Multi-Step `Ctrl+Z` Undo Stack (#10c):**
   - Expand `UndoAction` into a bounded undo stack (`Vec<UndoAction>`, e.g. max 20 entries) covering:
     - Family activate/deactivate toggle
     - Batch activate/deactivate
     - Collection activate/deactivate & "Deactivate All"
     - Collection delete / rename
     - Favorite / batch favorite toggle
   - Bind `Ctrl+Z` (when no text input is focused) to pop and revert the most recent `UndoAction`, save/sync state, and show a confirmation toast (`Undid: Deactivated 5 fonts.`).

### Key Files
- `crates/yafa-gui/src/{grid.rs, sidebar.rs, view.rs, selection.rs}`
- `crates/yafa-gui/src/state/{mod.rs, model.rs, message.rs, library.rs, filters.rs, reducer.rs}`
- `crates/yafa-gui/src/runtime.rs` (`Ctrl+Z` shortcut, cursor position tracking for context menu)
- `crates/yafa-gui/tests/{selection_tests.rs, gui_state_tests.rs, ui_snapshots.rs}`

### Acceptance Criteria
- Right-clicking any card or compact row opens a clamped context menu with appropriate actions for Local, Online, System, and multi-selected cards.
- Sidebar collections show live activation indicators and can be toggled on/off in 1 click.
- `Deactivate All` deactivates all active fonts after confirmation and is 100% reversible with `Ctrl+Z`.
- `Ctrl+Z` reverts recent activation/batch/collection actions reliably without interfering with text input undo while typing.

---

## Milestone 6: App-Wide Hover Tooltips, `?` Shortcuts Overlay & Shortcut Rebinding Menu

**Status: complete.** Decisions that later work should know about:
- **Shortcuts:** `crates/yafa-gui/src/shortcuts.rs` holds the actions, their defaults and the `ShortcutMap`. The runtime sends every key that no text field has used as `Message::KeyPressed`; `AppState::message_for_key` decides what it does. A new shortcut needs a `ShortcutAction` and an entry in `message_for_action`, which also says behind which dialogs it is blocked.
- The proposed single letters (`T`, `L`, `C`) are not used, because they are easy to press by accident. Users can still choose them. `Esc` and the arrow keys are fixed.
- An action can have several shortcuts (`"Ctrl+R or F5"`); a tooltip shows the first. In `yafa.toml` an empty text means that the action has none. What can't be read there is ignored.
- `Reset All Shortcuts to Defaults` asks first, because settings are not covered by Undo.
- **Settings has a page per topic** (`SettingsPage`), listed on the left. The overlay (`?` or `F1`) links to `Keyboard Shortcuts`.
- **Tooltips:** `tip` and `with_tooltip` in `crates/yafa-gui/src/tooltip.rs`, a widget of its own. The one of `iced` builds its text for everything on screen, and stays open while something is clicked or dragged. Pass `state.shortcut(ShortcutAction::…)` to show the current keys. In snapshots, `Lab::point_at` waits until a tooltip opens.
- Opening a dialog takes the focus away from text fields behind it (`AppEffect::Unfocus`), so that keys reach the dialog.

Also done with this milestone:
- **Every view remembers its layout** (`List`, `1`–`3 col`), with a default in the settings. All collections share one. `AppState::layout()` replaces `grid_columns` and `compact_list`. Layouts are stored per computer, in `config.toml`.
- **The view that opens first** can be chosen (`start_view`), also per computer.
- A maximized window is stored as such, together with its normal size. Before, it was opened as a normal window that was a bit larger than the screen.
- A second click on `Popular` shows the least popular fonts first. Fonts without a popularity always come last.

**Goal:** Make every button, filter, setting, and workflow self-documenting on hover — always surfacing the active keyboard shortcut inside the tooltip — backed by a `?` shortcuts reference and a full Shortcut Rebinding menu in Settings.

### Scope
1. **Centralized Shortcut Registry & Persistence (`yafa-core` + `yafa-gui`):**
   - Define `ShortcutAction` enum covering all keyboard-driven actions:
     - `FocusSearch` (default `Ctrl+F`)
     - `SelectAll` (default `Ctrl+A`)
     - `Undo` (default `Ctrl+Z`)
     - `OpenSettings` (default `Ctrl+,`)
     - `RefreshCatalog` (default `Ctrl+R` / `F5`)
     - `ToggleCanvasTheme` (default `Ctrl+Shift+L` or `T` when unfocused)
     - `ToggleCompactList` (default `Ctrl+Shift+C` or `L`)
     - `OpenCompare` (default `Ctrl+Shift+M` or `C`)
     - `ImportFonts` (default `Ctrl+I`)
     - `ShowShortcuts` (default `?` / `F1`)
     - `GridToggleActive` (default `Space`)
     - `GridOpenOverview` (default `Enter`)
     - `GridUninstall` (default `Delete`)
     - `ClearOrClose` (default `Escape` — fixed/non-conflicting or clearly labeled)
   - Persist custom overrides in `UserPreferences.shortcuts: BTreeMap<String, String>` inside `yafa.toml` (clean human-readable format like `"Ctrl+K"`, `"Alt+R"`, `"Space"`).
   - Route `runtime.rs` `KeyPressed` handling through the active `ShortcutMap` instead of hardcoded match arms (respecting `status == event::Status::Ignored` for non-modifier keys so typing in search/inputs is never hijacked).
2. **Concise Hover Tooltips Everywhere — Especially Settings (#12):**
   - Build a lightweight reusable helper in `crates/yafa-gui/src/widgets.rs`:
     ```rust
     pub(crate) fn with_tooltip<'a>(
         content: impl Into<Element<'a, Message>>,
         description: impl Into<String>,
         shortcut: Option<String>, // formatted live from state.shortcut_label(action)
         position: tooltip::Position,
     ) -> Element<'a, Message>
     ```
     styled cleanly to match yafa's matte obsidian theme (dark surface, cream hairline border, crisp 11px text, with shortcut badge rendered right beside/below the description, e.g. `Toggle dark or light specimen background  [Ctrl+Shift+L]`).
   - Apply concise, helpful hover tooltips across the entire app:
     - **Settings modal (priority — every single setting & provider toggle):** Activate on install, Format preference (Variable vs Static), Nerd Fonts extra builds (Mono / Propo), Inline preview editing, Preview text alignment, WOFF2 auto-conversion, Preview cache cap & Clear Cache, Library folder switch, and each online provider row.
     - **Toolbar & Meta Bar:** Fuzzy/Exact toggle, Commercial-safe toggle, Specimen size slider, Sample text presets (`Names`, `Headline`, `Pangram`), Grid column buttons (`1/2/3 col`, `Compact`), Dark/Light canvas toggle, `Reset All`, `Filters & Tags`, Sort modes, Compare tray button, Scroll-to-top `↑`.
     - **Sidebar:** Views (`Browse Online`, `My Library`, `Active`, `System`), `Favorites`, Collection active quick-toggle, Rename/Export/Delete buttons, `Import Fonts…`, `Settings`, `Refresh`.
     - **Cards, Overview & Compare:** Favorite `★`, Compare `⇄`, Active toggle, Style dropdown, `Headline | Paragraph | Waterfall`, Tracking/Size/Line-Height & reset `↺` buttons, OpenType feature chips, Copy buttons, `Reveal in Folder`, WCAG contrast badge.
3. **`?` Shortcuts Reference Overlay & Shortcut Rebinding Menu (#12 + Extra):**
   - Pressing `?` (when no text input is focused) or clicking a `Shortcuts` button in Settings opens a clean two-column **Keyboard Shortcuts** overlay grouped by category (`Navigation`, `Selection & Grid`, `Views & Tools`, `Editing`).
   - Inside **Settings → Keyboard Shortcuts** (and reachable directly via an `Edit Shortcuts` link in the `?` overlay):
     - List every `ShortcutAction` with its description and current keybinding pill.
     - Clicking a binding pill enters **"Press new shortcut… (Esc to cancel)"** capture mode; pressing any valid key combo binds it immediately and saves via `SaveStateOnly`.
     - **Conflict detection:** If the new combo is already bound to another action, warn clearly and offer `Swap` or `Replace` (never silently leave duplicate conflicting bindings).
     - Provide per-action `↺` Reset and a global `Reset All Shortcuts to Defaults` button.

### Key Files
- `crates/yafa-core/src/model.rs` (`shortcuts: BTreeMap<String, String>` on `UserPreferences` with `#[serde(default)]`)
- `crates/yafa-gui/src/shortcuts.rs` (new module: `ShortcutAction`, `KeyCombo` parse/format/match, defaults, conflict resolution)
- `crates/yafa-gui/src/widgets.rs` (`with_tooltip` helper + styled tooltip container)
- `crates/yafa-gui/src/{toolbar.rs, sidebar.rs, grid.rs, overview.rs, compare.rs, settings.rs, dialogs.rs, runtime.rs}`
- `crates/yafa-gui/tests/{gui_state_tests.rs, ui_snapshots.rs}`

### Acceptance Criteria
- Hovering over any major button, control, or **any Settings option** displays a concise explainer tooltip without clipping or shifting layout.
- Any action with a keyboard shortcut displays its **current** binding inside its hover tooltip — rebinding a shortcut immediately updates the tooltip text and active key handling.
- Rebinding a shortcut persists to `yafa.toml`, detects conflicts cleanly, and supports single-item + full reset to defaults.
- Snapshots verify a hovered tooltip (with embedded shortcut badge), the `?` Shortcuts overlay, and the Settings Shortcut Rebinding section.
