# yafa: codebase analysis and improvement plan

Date: 2026-12-26. Base: commit `a79aa79` plus the uncommitted compact-list and snapshot work. No source code was changed for this report.

**Status: phases 1 to 5, a final check and the points left open by it are implemented (2026-12-27), see sections [10](#10-phase-1-what-changed), [11](#11-phase-2-what-changed), [12](#12-phase-3-what-changed), [13](#13-phase-4-what-changed), [14](#14-phase-5-what-changed), [15](#15-final-check-what-changed) and [16](#16-after-the-final-check-the-open-points).** Sections 1–9 describe the code before phase 1, so their line numbers no longer match.

## Summary

The architecture is sound: the crates are cleanly separated, the reducer is testable, clippy is clean, and rendering is fast. The problems are at the edges, where yafa meets real files, real sync folders and real provider data.

1. **yafa can lose user data.** The inbox deletes files it never imported, and one unreadable `yafa.toml` deactivates every font and discards favorites and collections.
2. **A crafted link can run a command on Windows.** The link can come from a font file's own metadata.
3. **Online sources are less reliable than they look.** Fontshare does not load at all, large Nerd Fonts will usually time out, and licenses are sometimes shown as safe when they are not.
4. **Failures are mostly silent.** Many of the bugs below went unnoticed because errors are swallowed or reduced to "1 provider failed".

I recommend fixing data safety first (phase 1), then providers (phase 2), before adding features.

### How each finding was checked

| Mark | Meaning |
|---|---|
| **Reproduced** | Triggered in an experiment using yafa's own crates and temporary folders |
| **Live data** | Checked against the real provider response or a copy of the local catalog database |
| **Code** | Found by reading the code; not triggered |

The `yafa-core`, `yafa-sources`, `yafa-render` and `yafa-gui` tests pass. The `yafa-os` tests were not run for this report because I assumed they write to the real Windows font registry. That was wrong: they use throwaway registry keys and temporary folders, and they have been run since. Nothing was run on Linux.

---

## 1. Critical: data loss, security, licensing

### 1.1 The inbox deletes files it did not import (Reproduced)
`yafa-core/src/reconcile.rs:346`

The source is deleted whenever there was no filename collision, even if nothing was imported. In the test, a `.woff2`, a PDF, a half-copied `.ttf` and a folder with notes were all deleted, with 0 files imported. Loose files in `library/` go through the same code.

**Fix:** delete only files that were imported or are verified duplicates. Move everything else to `inbox/_skipped/` and show the reason. Skip files that are still being written.

### 1.2 Re-adding a deleted font destroys it (Reproduced)
`reconcile.rs:46`, `yafa-sources/src/sync.rs:462`

Known hashes come from the database before the disk is scanned. If you delete a family folder and drop the same file into the inbox again, it counts as a duplicate and is deleted. The font is then in neither place. Online reinstalls use the same stale hash list.

**Fix:** scan the library first, and treat a file as a duplicate only if the existing copy is still on disk.

### 1.3 An unreadable `yafa.toml` wipes your setup (Reproduced)
`yafa-gui/src/runtime.rs:994`, `:458`

Any read or parse error silently becomes an empty state. With a sync-conflict marker in the file, active fonts went from 1 to 0, and favorites and collections were empty. The next save would write that empty state to disk.

**Fix:** treat only "file not found" as a new setup. On any other error, keep the file, stop saving and OS changes, and offer to restore a backup. Keep a few rotating backups.

### 1.4 A temporarily missing folder permanently drops activations (Reproduced)
`yafa-core/src/config.rs:243`

If a family is missing for one launch (cloud sync not finished, drive unplugged), its activation is removed from `yafa.toml` and stays removed when the folder returns. Because that file is synced, the loss spreads to other machines.

**Fix:** keep the entry and mark it "missing". Remove it only when the user uninstalls the font. If the whole library is missing or empty, make no changes at all.

### 1.5 Command injection through "Source ↗" (Reproduced)
`yafa-gui/src/runtime.rs:1094`

Links open through `cmd /c start`, and `&` in a URL starts a second command. A harmless test with the same argument layout did execute the second command. The only check is that the URL starts with `http`. The URL can come from a font's embedded license field (`config.rs:345`), so a downloaded font could carry one. Normal links containing `&` also break.

**Fix:** open links with `ShellExecuteW`, and parse and validate the URL first.

### 1.6 Restrictive licenses shown as commercial-safe (Reproduced, Live data)
`yafa-core/src/model.rs:168`

| License text | Result today |
|---|---|
| "Not licensed for commercial use." | Commercial-safe |
| "Free for non commercial use only" | Commercial-safe |
| "Commercial use is prohibited without a license" | Commercial-safe |

Unknown licenses from Google, Fontsource and Nerd Fonts are also relabelled as OFL (`google_fonts.rs:243`, `fontsource.rs:188`, `nerd_fonts.rs:134`). Google no longer sends a license field for any of its 1,961 families. Nerd Fonts entries such as CC-BY-SA, Ubuntu and Bitstream Vera are therefore mislabelled.

**Fix:** match known license IDs exactly, check negative phrases first, and keep "Unknown" as unknown. For Google, show "Open source (see license)" until the bundled license file has been read.

---

## 2. High: broken or misleading features

### Online sources

| # | Problem | Evidence | Fix |
|---|---|---|---|
| 2.1 | **Fontshare loads nothing.** The API no longer sends the `tag` field, so parsing the whole list fails (`fontshare.rs:191`). All 100 fonts are missing. | Reproduced | Accept both formats. Skip bad entries instead of failing the provider. |
| 2.2 | **Large downloads hit the 30-second limit** (`http.rs:46`). JetBrains Mono is 134 MB and Iosevka 403 MB, so they need about 36 and 107 Mbit/s sustained. No progress or cancel. | Live data | Use an idle timeout, stream to disk, add progress, cancel and a size limit. |
| 2.3 | **The catalog never refreshes itself.** The planned 7-day refresh only runs if the catalog is empty (`state.rs:2261`). | Code | Check age at startup and refresh in the background. |
| 2.4 | **Fontsource installs miss characters.** Only the default subset is downloaded (`sync.rs:290`); 776 of 843 non-Google families have more than one. | Live data | Prefer a complete desktop file; otherwise tell the user what is included. |
| 2.5 | **"Static" downloads the variable font too** (`sync.rs:392`). Dosis returned 7 static files plus the variable one. | Reproduced | Filter in both directions. |
| 2.6 | **The weight slider does nothing for online Google variable fonts.** The preview file is static. 567 families are affected. | Reproduced (Dosis) | Load the real variable file on demand, or hide the slider until installed. |
| 2.7 | **One download can create several families.** Hack Nerd Font became 3 families and 12 files; Clash Display became 2. All are activated. | Reproduced | Group them as one install and let the user choose variants. |
| 2.8 | **Two cards can share one ID.** 111 slugs appear twice, so an install or preview can use the wrong source (`state.rs:2082`). | Live data, effect from code | Use a unique card ID (provider + font ID) for previews and installs. |

### Library and activation

| # | Problem | Evidence | Fix |
|---|---|---|---|
| 2.9 | **One bad file blocks everything.** A corrupt zip or malformed `family.toml` aborts the whole import, silently, on every launch (`runtime.rs:1003`). | Reproduced | Handle errors per item and list them in the UI. |
| 2.10 | **One rejected font stops all later activations** on Windows (`windows.rs:155`). | Code | Continue and report per font. |
| 2.11 | **Your own fonts can be hidden.** "Commercial-safe" is on by default and also filters My Library (`state.rs:843`). It hides 1 of the 8 families in the current library while the sidebar still counts 8. | Reproduced | Apply it only to online fonts; show a license badge on local ones. |
| 2.12 | **Updated font files never reach Windows.** Only the filename is compared (`yafa-os/src/sync.rs:123`), so apps keep the old version. | Reproduced (mock OS layer) | Store and compare the content hash. |
| 2.13 | **Fonts can't be updated.** A newer file with the same name is a collision, no dialog exists, and the banner can still report an install. | Code | Add an Update / Keep both / Skip dialog. |
| 2.14 | **Edits to `family.toml` are ignored** until a font file changes, although it is documented as the source of truth. | Reproduced | Track its modification time too. |
| 2.15 | **Changes made during a reload are lost.** The reload replaces the state with an older snapshot (`state.rs:2204`). | Code | Merge changes, or send all state writes through one owner. |

---

## 3. Medium: previews and data quality

- **Failed previews look like real ones (Code).** The card shows the sample in the interface font (`view.rs:1170`) and retries on every scroll. Buda, for example, fails with HTTP 400 because it has no Regular weight (Reproduced). Show "Preview unavailable", remember the failure, and request a weight that exists.
- **Sizes are not comparable (Code).** Wide samples are shrunk to fit the card (`view.rs:1157`), so "52px" differs between fonts. Clip or wrap at the true size.
- **Old renders can replace new ones (Code).** Overview renders carry no sequence number (`state.rs:2013`), and slider drags start unlimited tasks. Number the requests and keep only the latest.
- **Slider steps are lost (Reproduced).** The cache key rounds to 0.1 (`yafa-render/src/types.rs:63`) but short axes move in 0.05 steps, so 0.05 and 0.10 show the same image.
- **Font collections show the wrong face (Live data, Code).** This machine has 74 faces in 16 `.ttc` files, and only the first face of each is rendered. Cambria Math shows as Cambria.
- **Displays above 100% scaling will look blurry (Code).** Samples are rendered without the scale factor.
- **"Popular" and "New" mix unrelated scales (Live data).** Fontsource update dates fill the top of "New". Rank within each provider, then combine.
- **The preview cache is full (Live data).** It holds 198 of 200 MB in 291 files, and entries never refresh. Include provider and version in the key, and prefer smaller files.
- **Linux (Code).** Two quick changes can skip the final `fc-cache` run (`linux.rs:233`), and links are not repaired if the library moves.
- **Files (Code).** Font writes are not atomic, zips have no total size limit, and non-Latin family names all become `unnamed-font`.

---

## 4. Performance

Measured in a release build with the real catalog (3,114 families) and 591 system faces.

| Operation | Time | Verdict |
|---|---|---|
| Load and merge catalog | 42 ms | Fine |
| Read system fonts (533 files, 491 MB) | 513 ms first, 198 ms repeated | Worth caching; a cold start is probably slower |
| Update results per keystroke | 12–22 ms on the UI thread | Causes dropped frames |
| Render a card at 52 px | 1.1 ms | Fine |
| Render a card at 140 px | 5.6 ms, 1 MB | Fine in the background |
| Sidebar and system counts per frame | under 0.1 ms | Not worth changing |

**Worth doing:**
1. **Load in stages.** Nothing appears until import, OS sync, catalog and system scan are all done. Show the library first, then the rest. This also fixes "Your library is empty" appearing while loading.
2. **Don't reload everything after each install.** Update only the affected family.
3. **Cache system font metadata** by path, size and modification time.
4. **Filter by index instead of copying about 3,000 cards per keystroke**, and prepare lowercase search text once.
5. **Batch database writes** during import into one transaction (Code; not measured).

---

## 5. Usability

**Fix soon**
- Deleting a collection takes one click on "×", with no confirmation or undo (`view.rs:315`).
- Messages appear in one small, truncated status line and never clear. Add a message area with details.
- Name the provider that failed, with the reason and a Retry button.
- Add a loading state that is separate from the empty state.
- The hover highlight can flicker or vanish when moving between cards (`view.rs:1226`, Code).

**Improve**
- "Active" and "Enabled" buttons show a state but trigger the opposite. Use switches.
- "Popular" means little for local and system fonts. Default to A–Z there.
- "Names", "Headline" and "Pangram" look like plain labels, not buttons.
- The font overview wraps features three per row and leaves about half the width empty.
- "Reveal in Folder" doesn't select the file.
- Add arrow keys, Enter, Space to activate, and visible focus.
- Remember window size and position.

---

## 6. Missing features

Most are already on the roadmap in `PLAN.md`. Suggested order by everyday value:

1. Uninstall a font (moves to the recycle bin)
2. Collision and update dialog
3. Drag and drop onto the window
4. Watch the inbox while the app is open
5. Activate a whole collection; select several fonts
6. Rename collections; change the library folder in Settings
7. Filter by language or by a text such as `äöüß€`
8. Paragraph preview with line height and letter spacing; side-by-side comparison
9. Export a collection with its licenses
10. WOFF/WOFF2 import and release packages

---

## 7. Architecture and tests

- **Duplicate logic.** `sync_provider`, `install_offer`, `filter_catalog` and the core full-text search exist, but the GUI uses its own versions in `runtime.rs`. Move install and sync into one shared service; a CLI would need it too.
- **Very large files.** `view.rs` (3,041 lines) and `state.rs` (2,546) should be split by screen. Do this alongside the changes that touch them, not as a separate rewrite.
- **Errors need structure.** Use one `Issue { severity, source, message, action }` type instead of `unwrap_or_default()` and dropped results.
- **Provider tests use outdated samples,** which is why the Fontshare failure went unnoticed. Save real responses as fixtures and run a scheduled live check.
- **Missing tests:** skipped inbox files, malformed state, missing library, updated files, partial OS failures.
- **No CI.** Add Windows and Linux builds with tests, clippy and UI snapshots.

---

## 8. Proposed order

| Phase | Content | Done when |
|---|---|---|
| **1. Safety** (done) | 1.1–1.6, 2.9–2.12 | Every reproduced case is a passing regression test |
| **2. Online sources** (done) | 2.1–2.8, preview failures, provider errors in the UI | All 6 providers load live; a 134 MB install works with progress |
| **3. Speed and correctness** (done) | Staged startup, search, render order, 2.14, 2.15 | Library visible before the system scan ends; search update under 8 ms |
| **4. Everyday workflow** (done) | Uninstall, 2.13, drag and drop, inbox watcher, collection activation, section 5, sliders | Each works end to end, with snapshots reviewed |
| **5. Extras** (done) | Rest of section 6, CI, packaging | Per feature |

CI can start with phase 1, since it protects everything after it.

## 9. Decisions

All four recommendations were accepted on 2026-12-26.

| Question | Decision |
|---|---|
| What happens to inbox files yafa can't import? | Move to `inbox/_skipped/`, never delete |
| How should fonts with unknown licenses appear online? | Hidden by "Commercial-safe", labelled "Unknown" |
| Which Nerd Font variants should install by default? | Only the standard one; Mono and Propo optional |
| What should uninstall do? | Move to the recycle bin after confirmation |

## 10. Phase 1: what changed

| # | Now |
|---|---|
| 1.1 | An inbox item is deleted only when everything in it is safely in the library. Anything else moves to `inbox/_skipped/`, and the app shows why. Files still being copied are left alone. |
| 1.2 | A file counts as a duplicate only if an identical copy is still on disk. |
| 1.3 | An unreadable `yafa.toml` puts the library on hold: nothing is saved and active fonts stay as they are. The app offers "Check again", "Restore backup" and "Start fresh". Up to 20 versions are kept in the cache folder. |
| 1.4 | Activations of missing fonts are kept and listed. A missing or suddenly empty library also goes on hold. |
| 1.5 | Links are parsed, limited to `http`/`https`, and opened without a command shell. |
| 1.6 | Restrictive wording always wins, license IDs are matched exactly, and unknown stays unknown. New kind "Open source" for Google Fonts and less common open licenses. |
| 2.9 | Errors are handled per file and listed in the app. |
| 2.10 | A rejected font no longer stops the others; failures are listed by name. |
| 2.11 | "Commercial-safe" applies to online fonts only. Local fonts show "License unknown" or "Personal use only". |
| 2.12 | Changed files replace the active copy. If an app has the old copy locked, yafa retries at the next sync. |

**Also fixed, not in the original findings:** clicking something that saves (such as a favorite) before the library had finished loading replaced `yafa.toml` with an empty one. Saving now waits for the library. `yafa.toml` and font files are also written atomically (part of section 3).

**Not covered:** the Linux code compiles with its tests but has not been run on Linux.

## 11. Phase 2: what changed

| # | Now |
|---|---|
| 2.1 | Fontshare loads again (100 fonts). In every provider, a bad entry is skipped instead of failing the whole list, and an empty list counts as an error. |
| 2.2 | Downloads stream to disk with progress and can be cancelled. The limit is 30 seconds without data instead of 30 seconds in total, and 1 GB per file. Up to three installs run at once. A 134 MB archive was downloaded live. |
| 2.3 | Sources older than 7 days are refreshed in the background at startup. |
| 2.4 | Fontsource files are still split by script. The overview names the scripts that are missing before you install. |
| 2.5 | "Static" and "Variable" install only the preferred kind if both are offered. |
| 2.6 | Google variable fonts have a "Variable" style that loads the real variable file. The weight slider appears only there. |
| 2.7 | One download becomes one family. Nerd Fonts install the standard build; Mono and Propo can be added in Settings. |
| 2.8 | The same font from several sources is one card with several sources. Different fonts of one source with the same name get their own ID. |
| Previews | A failed preview says "Preview unavailable" and is retried only on refresh or click. Families without a Regular weight get a preview. Results for a style that is no longer selected are ignored. |
| Errors | Browse Online and Settings name the source that failed and why, with "Retry". A failed install stays listed with its reason. |

**Found on the way:**

- Nerd Fonts also offers `.tar.xz` archives, which are far smaller: JetBrains Mono 7 MB instead of 134 MB, Iosevka 92 MB instead of 403 MB. yafa now uses those.
- About half of the Fontsource fonts sampled (63 of 121) offer only web fonts (WOFF2). yafa converts them to desktop fonts when installing.
- Several Indie Foundries links were broken and have been corrected.
- Some archives also contain web versions of each font, which were installed as duplicates. They are now left out.

**After updating:** the online catalog is downloaded again once, because its stored format changed. The library is not affected.

**Not covered:** the app was not started against the real library; the interface was checked with 15 off-screen screenshots, and installing with a local test server and live downloads into temporary folders.

## 12. Phase 3: what changed

Measured with a release build, 2,937 online families and 591 system font faces. Old and new ran directly after each other on the same computer.

| | Before | Now |
|---|---|---|
| Search, typical per keystroke | 12–21 ms | 0.3–2.5 ms |
| Search, slowest keystroke | 39 ms | 4 ms |
| Changing the sort order | 10 ms | 0.3 ms |
| System font scan, from the second start on | 210–260 ms | 25 ms |
| Library visible after the start (300 families) | about 300 ms, after everything had loaded | 6 ms |
| First import of 300 families | 6.0 s | 4.4 s |

| # | Now |
|---|---|
| Start | The library appears first, as it was indexed last time. Checking the folder, online fonts and system fonts follow in the background. Views that are still loading say so instead of claiming to be empty. |
| Search | Cards are built once per view. A keystroke only filters and sorts them. |
| Installs | An install reads the library once and no longer reloads online and system fonts. |
| 2.14 | Edits to `family.toml` are picked up at the next check. The sort order by date is not affected. |
| 2.15 | Edits are saved as differences and repeated on top of the current `yafa.toml`. Clicks during a reload or install are kept, and so are changes a sync app made to the file. |
| Previews | While a slider moves, only the newest waiting image is rendered, so an old one never replaces a newer one. Small slider steps are no longer rounded away. |
| Overview and Settings | The outline is no longer covered by the content. All scrollbars are slim and match the design. |

**Found on the way:**

- Saving replaced a `yafa.toml` that could not be read, for example during a sync conflict. It is now left alone and yafa says that nothing was saved.
- Installing a font again could replace a choice of single active files with the whole family on screen.

**After updating:** the local index gets two new tables; nothing has to be downloaded again. An older yafa version resets the index when it opens it. It is then rebuilt, the library itself is not affected.

**Not covered:** the new version was not started against the real library. The interface was checked with 17 off-screen screenshots. Most of the remaining time of a first import is spent writing each `family.toml` safely to disk.

## 13. Phase 4: what changed

| Area | Now |
|---|---|
| Uninstall | Local fonts have an `Uninstall` action in the Font Overview modal with confirmation. Confirming deactivates the family in the OS first, removes it from `yafa.toml` (active, favorites, collections, custom tags), and moves its folder to the Windows Recycle Bin (`SHFileOperationW`) or Linux Trash (`$XDG_DATA_HOME/Trash`). Uninstalling the last font in the library no longer trips the empty-library guard. |
| 2.13 Conflicts & updates | When an incoming font collides with a different version in `library/`, yafa opens a `Font Update / Conflict` modal offering **Update (Replace)**, **Keep both** (numbered copy such as `Font (2).ttf`), and **Skip**, plus **Apply to all** when multiple conflicts arrive together. |
| Drag and drop | Dropping `.ttf`, `.otf`, `.ttc`, `.zip`, or folders onto the app window displays a drop overlay and imports copies cleanly without ever modifying or deleting the user's original files. |
| Live inbox watcher | While open, yafa runs a lightweight, handle-free debounced watcher on `inbox/`, loose files in `library/`, and `yafa.toml` so dropped fonts auto-import and sync changes appear without locking folders. |
| Collections | Selecting a collection shows a management bar with **1-click Activate All / Deactivate All** for installed members, inline **Rename**, and 2-step **Delete** confirmation. Deleting a collection also shows a dismissible **Undo** toast that restores it and its members. |
| Reveal in Folder | Selects the actual font file in Windows Explorer (`/select,`) or via `org.freedesktop.FileManager1` on Linux (falling back to `xdg-open`). |
| Sliders, switches & controls | All sliders use the matte-obsidian and warm-cream palette instead of iced's default blue. Ambiguous `Active`/`Enabled` buttons are now aligned toggle switches. `Names`, `Headline`, and `Pangram` are styled as clear segmented buttons. OpenType features wrap across the full modal width. |
| Navigation & polish | Local and System views default to `A–Z` (Browse Online stays `Popular`). Hover exit events only clear the card that was actually exited, eliminating hover flicker. Arrow keys, `Enter`, and `Space` navigate and toggle fonts with a visible cream focus ring (ignored while typing in inputs). Window size and position are remembered in `config.toml`. |

**Not covered:** the Linux trash and `FileManager1` paths compile cleanly and have unit tests for their FreeDesktop format, but were not run on Linux. The Windows Recycle Bin path was unit-tested for path normalization, UTF-16 double-NUL encoding, and missing-path errors rather than polluting the real Recycle Bin. All 21 interface screens were visually verified via off-screen `tiny-skia` snapshots.

## 14. Phase 5: what changed

| Area | Now |
|---|---|
| Paragraph preview, tracking & line-height | `yafa-render` supports inter-cluster tracking (`letter_spacing_em`), `line_height`, explicit `\n` breaks, and greedy word-wrapping (`wrap_width_px`). The Font Overview modal toggles between `Headline` and `Paragraph` modes with live warm-cream sliders for Size, Tracking (`-0.08em` to `+0.25em`), and Line Height (`1.0×` to `2.2×`). |
| Character coverage & scripts | `yafa-render` exposes `check_text_coverage` and detects Cyrillic and Greek charset groups alongside Extended Latin. The Font Overview modal includes a live `"Check characters"` box (e.g. `äöüß€ Привет`) that reports `✓ All N supported` or lists exact missing characters from the font's `cmap` table. |
| Side-by-side comparison & pairing | Designers can pin up to 3 fonts via `⇄` on cards/rows or `⇄ Add to Compare` in the overview modal, then open `⇄ Compare (N)` from the meta bar to compare them **Side by Side** or stacked in **Heading + Body** pairing mode with independent size/line-height sliders and 1-click **Swap**. |
| Export collection bundle | Selecting a collection offers `Export .zip`, packaging all locally installed font files, preserved `LICENSE*` files, and a `README.txt` summary atomically into a `.zip` archive via `yafa_core::export_families_zip`. |
| Optional WOFF2 import | `Settings` includes an opt-in **Convert .woff2 webfonts on import** switch (`UserPreferences::convert_woff2_on_import`, off by default to preserve safety expectations) that decompresses `.woff2` files via `wuff` into desktop `.ttf`/`.otf` during inbox reconciliation and drag-and-drop imports. |
| Settings: folder switch, cache & sync diagnostics | Settings now includes **Change Folder…** (switches `library_path` cleanly while preserving window geometry), **Preview disk cache** usage readout + cap selector (`100 MB`–`1 GB`) + **Clear Cache** button, and per-provider **Synced X ago** timestamps. |
| CI & release packaging | Added `.github/workflows/ci.yml` (Windows & Linux `fmt`, `clippy`, `test`, plus headless UI snapshot artifact upload on Windows) and release packaging scripts (`scripts/package-windows.ps1`, `scripts/package-linux.sh`) with SHA-256 checksums. |

**Not covered:** GitHub Actions CI and `scripts/package-linux.sh` have not been executed on a Linux runner yet. All 25 interface screens were visually verified via off-screen `tiny-skia` snapshots, and `scripts/package-windows.ps1` was verified end to end on Windows.

## 15. Final check: what changed

**New:**

| Area | Now |
|---|---|
| Selecting cards | A click on a card highlights it. `Ctrl`+click adds or removes a card, `Shift`+click selects a range, `Ctrl+A` selects everything, `Esc` or a click beside the cards clears the selection. Arrow keys move it, with `Shift` they extend it. A double click opens the overview. |
| Acting on many fonts | With two or more cards selected, a bar at the bottom offers what makes sense for them: install, activate, deactivate, favorite, add to or remove from a collection, compare, export and uninstall. Uninstalling always asks first, installing more than 10 fonts does too. `Del` uninstalls and `Space` switches the selected fonts on or off. |
| Editing in previews | A click into a preview edits the text right there, in the font itself, with cursor, selection, clipboard and input methods. The extra text box is gone. Settings can turn this off, then the preview is part of the clickable card. |
| Styles | The style of a family is chosen from a dropdown instead of being stepped through. |
| Alignment | Sample text is left-aligned. Settings offers left, center and right. |
| Toggle switches | They have their full height again and line up with their label. The cards reserved too little space for them. |

**Fixed:**

| Problem | Now |
|---|---|
| Changing the library folder carried favorites and collections of the old library over to the new one | The new library starts with its own data. Switching is refused while fonts are being installed. |
| "Later" in the conflict dialog brought the same question back at once | Files in the inbox are left alone until the next refresh or start. |
| Failed uninstalls removed the font from favorites and collections anyway | Only fonts that reached the recycle bin are forgotten. The others stay as they were, and yafa says why. |
| Several dropped files started one import each | They are imported together. |
| A minimized window was reopened off-screen | Such positions are ignored, and a saved position is only used if it is on a screen. |
| Cream text, star and border were invisible on the light canvas | Card colors follow the canvas. |
| Replacing a font file kept showing the old one | The render caches notice a changed file. |
| The folder watcher ran on the interface side, also while yafa itself worked in the folder | It runs in the background, waits its turn, and never makes the interface wait for the disk. |
| Every card was rendered again after each reload | Only if fonts or the sample text changed. |
| Toasts stayed until dismissed | Messages go away after 6 seconds, those with "Undo" after 12. Warnings stay. |
| Side by side, compared fonts started at 42 and 20 px | They start at the same size. |

The view code was one file of 3,600 lines and is now split by area (`view`, `grid`, `overview`, `settings`, `dialogs`, `compare`, `selection`, `specimen_input`, `widgets`).

**Known gaps** (all closed in section 16): previews were rendered at 100 %, paragraphs only broke at spaces, files changed by hand inside a font folder were only noticed at the next refresh, and `state.rs` had 3,800 lines.

**Not covered:** the new version was not started against the real library, and nothing was moved to the real recycle bin. All 40 interface screenshots were looked at. Mouse and keyboard were tested with simulated events inside the app, without a window. Only `yafa-core` and `yafa-os` were checked for Linux, and only by the compiler. The CI workflow has not run yet.

## 16. After the final check: the open points

| Area | Now |
|---|---|
| Sharp previews | Previews are rendered with as many pixels as the display has, and again when the window moves to a display with another scaling. Because such images are larger, fewer of them are kept in memory (96 MB, but always enough for what is visible). |
| Line breaks | Lines end where the rules of the script allow it (UAX #14), so Chinese and Japanese text wraps correctly. A word that is longer than a line is divided. Each line is shaped once instead of once per word. |
| Changes in font folders | New, removed and overwritten files in the folder of an installed font are noticed while yafa is running, within about 9 seconds. The folders are looked into by turns, so a large library doesn't keep the disk busy. |
| `state.rs` | Split into `state/`: `model`, `message`, `reducer`, and one file per area (`filters`, `cards`, `overview`, `compare`, `library`, `render`, `settings`). None has more than 600 lines. |
| CI | Ran for the first time and passed on Windows and Linux, including the interface tests. The interface snapshots are now rendered on Linux as well. |

**Known gaps:**

- Thai, Lao, Khmer and Burmese are written without spaces, and their words can only be told apart with a dictionary. Such lines are filled and may end within a word.
- The Linux version has not been used on a real desktop yet.

**Not covered:** the new version was not started against the real library, and sharp rendering was tested with simulated display scaling, not in a window.

## 17. Overview controls and start

| Area | Now |
|---|---|
| Reset buttons | Track, line height and size in the overview each get a small reset button as soon as they differ from their first value. Headlines and paragraphs have a size of their own to go back to. |
| Styles beside the preview | The style is chosen from a dropdown right above the preview. Text, size and tracking stay as they are, so only the style differs. Installed fonts keep the list below, because their files are activated there. |
| Axis names | Google Fonts only names the tag of an axis. "wght (wght)" is now "Weight (wght)". |
| Console window | The release build no longer opens a console. If yafa can't start, a message box says why. |
| Tag bar | The tags are scrolled with an ordinary mouse wheel as well and fade out where more follow. The number of fonts stays in place on the left. All tags are shown: before, those after the twelfth were missing, even when they were selected. |
| Scroll position | Installing a font no longer moves the list back to the top. The same happened with every other note above the fonts. |
| Installs | Running and failed installs float in front of the lower edge of the list, like messages and the selection bar, so they no longer push the fonts down. The last row can be scrolled out from under them. |
