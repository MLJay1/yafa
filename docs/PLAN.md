# yafa (Yet Another Font App) — Architecture, Status & Roadmap

> **Document Purpose:** Living source of truth for `yafa`'s architecture, implemented behavior, design conventions, and remaining roadmap so any contributor or new session can orient immediately.

---

## 1. Product Vision & Core Workflow

**yafa** is a fast, local-first, cross-platform (**Windows & Linux**) font manager and installer written in pure Rust, tailored for designers.

**Primary 10-second Designer Loop:**
1. Open `yafa` (instant startup from local SQLite index).
2. Filter across local *and* uninstalled online fonts using fuzzy / exact / `"quoted phrase"` search, data-driven vibe/category tag chips (`sans-serif`, `serif`, `friendly`, `editorial`, `modern`, `vintage`, `sci-fi`, `coding`, `variable`, etc.), and 1–3 column dynamically-sized specimen cards.
3. Click any card's **specimen body** for **inline live preview** (Fontshare-style: custom per-card text, style switcher, variable `Weight` slider, `Apply to All`, `Reset`) — or click the **font name / top headline bar** to open the **floating Font Overview modal** with variable axes, live OpenType feature toggles, family styles, and character-set/glyph inspection.
4. Click **Install** (1 click) — `yafa` downloads, unpacks, cleans junk, preserves license files, files fonts into a strict portable folder, and activates them in the OS.
5. Return to your design app and use the font immediately.

---

## 2. Current Implementation Status

| Phase | Scope | Status |
| :--- | :--- | :--- |
| **Phase 1 (`yafa-core`)** | Workspace setup, `yafa.toml` / `family.toml` / `config.toml` models, SQLite WAL + FTS5 index, `skrifa` OpenType metadata parser, archive unpacker with dual-format dedupe & junk stripping, startup reconciliation engine. | **Complete & Committed (`dcde866`)** |
| **Phase 2 (`yafa-os`, `yafa-sources`)** | Windows (`%LOCALAPPDATA%\Microsoft\Windows\Fonts\yafa` + HKCU + `AddFontResourceW` / `WM_FONTCHANGE` + deferred locked-file cleanup) & Linux (`~/.local/share/fonts/yafa` symlinks + debounced `fc-cache`) activation, read-only system font discovery, 6 client-side online providers, cross-source deduplicator, bounded atomic preview disk cache. | **Complete** |
| **Phase 3 (`yafa-render`, `yafa-gui`)** | Off-thread `rustybuzz` + `skrifa` + `zeno` renderer with variable axes, OpenType `Feature` shaping, unicase fallback, font/glyph inspection, LRU caches; Fontshare-styled 2-pane `iced` desktop UI with inline card live preview, floating Font Overview & Settings modals, fuzzy/exact/quoted search, dynamic tag bar, and bounded concurrency. | **Complete** |
| **Phase 4 (Everyday Workflow & Live Watcher)** | Handle-free debounced live inbox/library watcher, interactive collision/update dialog (`Update` / `Keep both` / `Skip`), window drag-and-drop import, Recycle Bin / Trash uninstall with confirmation, 1-click collection activation, collection rename + safe delete with Undo, Reveal-in-Folder file selection, warm-cream sliders, aligned toggle switches, keyboard navigation, and remembered window geometry. | **Complete** |
| **Phase 5 (Extras, CI & Packaging)** | Paragraph preview with tracking & line-height, live character coverage & Cyrillic/Greek detection, Side-by-Side / Heading+Body comparison modal, collection `.zip` bundle export, opt-in `.woff2` import conversion, library folder switching, preview cache management & provider sync timestamps in Settings, GitHub Actions CI, and Windows/Linux release packaging scripts. | **Complete** |
| **Milestones 1–6** | See [MILESTONES.md](MILESTONES.md): import picker and copy actions, filter panel and tagging, waterfall, named instances and glyph browser, details editor with notes, format switch, preview colors and styles in Compare, a right-click menu, switches for whole collections and undo, tooltips everywhere, and keyboard shortcuts that can be changed. Also six themes, a contrast slider, a choice of app icons, a layout per view, a choice of the view that opens first, and settings with a page per topic. | **Complete** |
| **Final check** | Multi-selection with batch actions, text editing inside the preview (can be turned off), style dropdown, preview alignment, and the fixes listed in section 15 of the improvement report. Afterwards: previews in display resolution, line breaks for all scripts, a watcher that sees changes inside font folders, and `state.rs` split by area (section 16). | **Complete** |

**Automated Test Coverage (Current):** `264` offline workspace tests (`yafa-core`: 66, `yafa-sources`: 23 + 3 ignored live tests, `yafa-render`: 15 + 1 ignored contact-sheet test, `yafa-gui`: 136 + 20 ignored snapshot runs with 124 scenes and the 5 pictures of the README, `yafa-os`: 24), zero Clippy warnings (`-D warnings`).

---

## 3. Architecture Overview

```mermaid
flowchart TD
    GUI["yafa-gui (iced 0.14)"] --> Core["yafa-core (SQLite WAL + FTS5)"]
    GUI --> Render["yafa-render (rustybuzz + skrifa + zeno)"]
    GUI --> Sources["yafa-sources (6 Client-Side Providers)"]
    GUI --> OS["yafa-os (Windows & Linux Activation)"]

    Core --> FS["YafaFonts/ (Strict Source of Truth)"]
    Core --> Cache["OS Cache Dir (cache.db + preview-cache/)"]
    Sources --> Cache
    Render --> FS
    Render --> Cache
```

### Cargo Workspace Layout
| Crate | Responsibility |
| :--- | :--- |
| **`yafa-core`** | Domain models, `yafa.toml` / `family.toml` / `config.toml` persistence, SQLite WAL + FTS5 catalog & local index (`busy_timeout = 5000`), startup reconciliation, zip/archive unpacker with dual-format deduplication & junk stripping. Decoupled from UI so a CLI companion can share it cleanly. |
| **`yafa-render`** | Framework-agnostic off-thread specimen renderer (`rustybuzz` shaping + `skrifa` outlines/metrics/cmap/GSUB/GPOS/fvar + `zeno` alpha rasterization), variable axis interpolation, OpenType feature overrides (`Feature`), unicase fallback for all-caps fonts, `FontInspection` (glyph count, axes, features, charset groups), bounded in-memory RGBA & font-byte LRU caches. |
| **`yafa-sources`** | `FontProvider` trait, 6 client-side providers (Google Fonts, Fontshare, Fontsource Open, Nerd Fonts, Font Squirrel, Indie Open Foundries), ETag/TTL sync, cross-source deduplication, canonical tag taxonomy, streaming installer with progress (Google Fonts `/download/list`, Fontsource detail JSON, `.zip`, `.tar.xz`, single fonts, WOFF2 conversion), atomic validated LRU disk preview cache (`PreviewCache`), `reqwest` (`native-tls`) client with `10s` connect / `30s` idle timeouts, size limits & pooling. |
| **`yafa-os`** | OS font activation/deactivation & read-only system font discovery for Windows and Linux. |
| **`yafa-gui`** | Pure-Rust `iced` desktop app: first-run onboarding, 2-pane Fontshare-styled UI, virtualized 1–3 column specimen grid, inline card live preview, floating Font Overview & Settings modals, compiled zero-alloc fuzzy/exact/quoted search, bounded concurrent preview pipeline (`Semaphore` + stale-epoch cancellation + corrupt-cache self-healing). |

---

## 4. Storage & Local-First Data Model

### Strict User Folder (`YafaFonts/` — Source of Truth)
Chosen/confirmed on first launch (defaults to `~/YafaFonts`; pointer stored in OS config: `%APPDATA%\yafa\config.toml` or `~/.config/yafa/config.toml`). Completely portable and safe to sync via Syncthing, Dropbox, OneDrive, or Git.

```text
YafaFonts/
├── inbox/                      # Drop .zip / .ttf / .otf here anytime; auto-ingested
│   └── _skipped/               # Items yafa could not fully import (never deleted)
├── library/
│   └── <family-slug>/          # e.g., clash-display/, inter/, syne/
│       ├── family.toml         # Source origin, direct source_url, license, normalized tags, notes
│       ├── LICENSE.txt         # Preserved license file(s)
│       └── *.ttf / *.otf       # Clean desktop font files only
└── yafa.toml                   # Declarative state: collections, tags, favorites, active fonts, disabled providers, prefs
```

> **Cross-Machine Declarative Sync:** `yafa.toml` stores organizational metadata (collections, favorites, custom tags, provider toggles, preferences) *and* the desired **Active** font/weight list. Launching `yafa` reconciles OS-active fonts to match `yafa.toml`. Entries whose files are missing are kept and re-activated when the files return.

> **Library on hold:** If `yafa.toml` is unreadable, or a previously used library is missing or empty, `yafa` saves nothing and leaves OS fonts untouched until the user picks "Check again", "Restore backup" or "Start fresh". `yafa.toml` is always written atomically.

> **Edits are differences:** The app never writes its whole in-memory state. Each edit is recorded as before/after (`edits.rs`) and repeated on top of the current file (`YafaState::apply_edit`), so edits survive reloads and installs, and external changes to `yafa.toml` survive edits. One task at a time works with the library (`LibraryAccess`).

### Disposable Cache (OS Cache Directory)
Stored in `%LOCALAPPDATA%\yafa\` (Windows) / `~/.cache/yafa/` (Linux). Can be deleted without losing library data (only the `yafa.toml` backups are not rebuilt):
- **`cache.db` (SQLite WAL + FTS5):** Fast local file index (`path`, `size`, `mtime`, `sha256`, parsed OpenType metadata), cached online provider catalogs, unified tag index, sync state (`ETag`/`Last-Modified`), and `pending_cleanup` queue. Also remembers size and time of each `family.toml` and system font file, so unchanged ones are not read again. Schema version 8; updating from 2 or 3 clears only the online catalog, updating from later versions clears nothing.
- **`preview-cache/`:** Bounded LRU disk cache (default 200 MB, cache keys versioned `v3:{url}`) storing full Latin `.ttf`/`.otf` preview binaries fetched lazily as cards scroll into view. Validates desktop font magic bytes before writing, writes atomically via temp file + rename, and self-heals by evicting any corrupted entry if parsing fails.
- **`state-backups/`:** The last 20 distinct versions of `yafa.toml` per library folder.

---

## 5. Smart Reconciliation & Format Rules

Runs automatically on startup (fast `(path, size, mtime)` diff of fonts and `family.toml` against SQLite, written in one transaction) and again whenever the watcher finds that files in `inbox/`, `library/` or `yafa.toml` have changed:

- **Auto-Ingest (`inbox/` & loose files in `library/`):**
  - Unpacks `.zip` archives with Zip-Slip path checking and 64 MiB per-entry cap, discards OS junk (`__MACOSX`, `.DS_Store`, `Thumbs.db`, `._*`), preserves `LICENSE*` / `OFL*` / `COPYING*` / `FFL` / `EULA` files.
  - **Never deletes unimported data:** A source is removed only if everything in it is verifiably in the library; otherwise it moves to `inbox/_skipped/` with a visible reason. Errors are isolated per file.
  - Parses OpenType `name` tables (`skrifa` — preferring Typographic Family ID 16/17 with fallback to ID 1/2) to determine canonical `<family-slug>`.
  - **Smart Dual-Format Deduplication:** Keeps **`.ttf` for variable** and **`.otf` for static** when an archive contains both formats for the same style.
  - **One Install, One Family:** Everything from one online download is filed under the family that was installed. The format preference applies in both directions, and web builds inside archives are left out.
  - **Webfont Drops (`.woff` / `.woff2`):** `.woff2` files are converted if that is switched on in Settings (off by default). All others move to `inbox/_skipped/` with a non-blocking notice.
  - **Hash Deduplication & Collisions:** Exact SHA-256 duplicates are skipped silently if the existing copy is still on disk; filename collisions with differing hashes respect `CollisionPolicy` (`Prompt` / `Skip` / `Overwrite`).
- **Deletions & Moves:** Missing files are pruned from SQLite/FTS5 and dead OS links/registry entries are cleaned up automatically.

---

## 6. OS Font Activation & System Fonts

Fonts have two local states (**In Library** vs. **Active**). **System fonts** are scanned read-only and never modified; only new or changed files are parsed (`scan_system_fonts`).

| Platform | Activation (`Active`) | Deactivation (`In Library`) | System Fonts (Read-Only) |
| :--- | :--- | :--- | :--- |
| **Linux** | Symlink active files into `~/.local/share/fonts/yafa/<family-slug>/` + debounced `fc-cache` | Remove symlinks + debounced `fc-cache` | Discover via `fontconfig` / `/usr/share/fonts` & `~/.local/share/fonts` (excluding `yafa/`) |
| **Windows** | Copy active files to `%LOCALAPPDATA%\Microsoft\Windows\Fonts\yafa\`, register in `HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts`, call `AddFontResourceW` + broadcast `WM_FONTCHANGE` | Call `RemoveFontResourceW`, remove `HKCU` entry, broadcast `WM_FONTCHANGE`, delete copy (if locked by an open app, record in `pending_cleanup` for next launch) | Discover via `C:\Windows\Fonts` + `HKLM` / `HKCU` registry (excluding `yafa\`) |

> **Note:** Copying active files into Windows' per-user Fonts folder (rather than registering paths inside `YafaFonts/library/`) keeps `YafaFonts/` 100% unlocked for editing, moving, or syncing even while fonts are open in design apps. Each sync compares file contents and replaces outdated copies; a font the OS rejects does not stop the others.

---

## 7. Online Catalog, Providers & Tagging

### Client-Side Provider Architecture
Each source implements an async `FontProvider` trait cached locally in SQLite with a **7-day TTL**, conditional `ETag` / `If-Modified-Since` headers, concurrent fetching on sync, automatic refresh of outdated sources at startup, failures kept per provider (shown with reason and **Retry**), individual enable/disable toggles in Settings (with explicit tag-support badges), and a manual **Refresh** button.

**Implemented Providers (6 total):**
1. **Google Fonts (`google_fonts` — Full tags):** `fonts.google.com/metadata/fonts` + 4-column quoted `tags/all/families.csv` (35k+ weighted expressive/theme tags, filtering out `/Quality/*` rubric rows and weights `< 50`). Uses `/download/list?family=...` JSON manifest for desktop `.ttf`/license installs and full Latin CSS2 `.ttf` endpoints for previews (including per-style URLs and a `Variable` style that loads the real variable file).
2. **Fontshare (`fontshare` — Full tags):** Paginated `api.fontshare.com/v2/fonts?limit=100` (~100 studio-grade commercial-free families with `publisher`, `font_tags`, `views`, `inserted_at`, and direct per-style static & variable `.ttf` preview URLs).
3. **Fontsource Open (`fontsource` — Curated tags):** `api.fontsource.org/v1/fonts` filtered to `type == "other"` (~840 curated non-Google open-source fonts such as *0xProto, Adwaita Sans/Mono, Geist, Maple Mono, Monaspace, Commit Mono, Mona Sans*) with jsDelivr previews and multi-weight installs from `/v1/fonts/{id}`. Fonts offered only as WOFF2 are converted; scripts missing from the download are listed in the overview.
4. **Nerd Fonts (`nerd_fonts` — Curated tags):** `ryanoasis/nerd-fonts` `fonts.json` (72 icon-patched coding/terminal fonts) with direct unpatched `.ttf` previews and official GitHub release `.tar.xz` downloads. Installs the standard build; Mono and Propo are optional (Settings).
5. **Indie Open Foundries (`indie_foundries` — Curated tags):** Embedded/remote manifest for Velvetyne Type Foundry, The League of Moveable Type, and Uncut.wtf.
6. **Font Squirrel (`font_squirrel` — Category only):** `fontsquirrel.com/api/fontlist/all` (~1,000+ commercial-free fonts; clearly marked as category-only in Settings).

### Deduplication, Canonical Tags & Licensing
- **Cross-Source Merging:** Merges families of the same name across providers into one card. A second font of the same name within one provider gets its own slug (`name-2`). Priority order: `Indie Foundries > Google Fonts (Variable) > Fontshare > Google Fonts (Static) > Fontsource Open > Nerd Fonts > Font Squirrel > Other`. Alternative sources remain selectable in the Font Overview modal.
- **Data-Driven Tag Bar:** Canonicalizes provider tags into high-signal taxonomy (`sans-serif`, `serif`, `display`, `monospace`, `handwriting`, `variable`, `modern`, `editorial`, `friendly`, `vintage`, `sci-fi`, `coding`, `artistic`, `geometric`, `grotesque`, `slab`) and displays only tags populated in the active view with real match counts (no dead 0-font chips).
- **Commercial Safety Defaults:** Online browsing defaults to **Commercial-safe** (`OFL`, `Apache`, `MIT`, `ITF Free`, `CC0`, `Open Source`, `Commercial Free`) with a 1-click toolbar toggle to include personal/unknown licenses. Ambiguous licenses always stay `Unknown`. The filter never hides local fonts; those show a license badge instead.

---

## 8. Designer UI & Interaction Architecture (`iced`)

- **Design Language:** Fontshare-inspired matte obsidian (`#0E0E0E`), subtle hairline dividers (`#262626`), warm-cream accents (`#FAF8DF`), and dark/light specimen canvas toggle (`#0E0E0E` / `#F6F4EA`).
- **2-Pane Main Workspace** (Left Sidebar + Center Grid — **no right side pane**) wrapped in a permanent root `stack!` so opening/closing modals never alters the `scrollable` widget tree or resets scroll position:
  - **Left Sidebar (`232px`):** Views (`Browse Online`, `My Library`, `Active`, `System`), `Favorites`, `Collections` list + creator, status banner, and layout-stable `Settings` & `Refresh`/`Syncing…` buttons.
  - **Top Controls (2 rows):**
    - Row 1: Instant search (`Fuzzy` / `Exact` fixed-width toggle, supports `"quoted exact phrases"` and multi-token name+foundry+tag queries like `nova serif`), `Commercial-safe` toggle, and Specimen Size slider (`14px`–`140px`).
    - Row 2: Global `Your Text` live preview input, `Names` / `Headline` / `Pangram` presets, `List` / `1 col` / `2 col` / `3 col` switcher (remembered per view), Dark/Light canvas toggle, preview colors, and `Reset`.
  - **First View:** `open_start_view` opens the view chosen in Settings (`start_view` in `config.toml`, default My Library). While the library is empty, My Library gives way to Browse Online.
  - **Staged Start:** The indexed library is shown first (read-only until the folder has been checked); catalog and system fonts load in the background with "Loading…" labels.
  - **Search:** `cards.rs` builds the cards of a view once with prepared search terms; typing, tags and sorting only refilter them.
  - **Modals & Scrollbars:** Build modals with `modal_panel` (keeps content inside the outline) and scrolling areas with `slim_scrollable`.
  - **Meta Bar:** Result count, horizontal data-driven tag chips with counts, Sort modes (`Popular`, `New`, `Old`, `A–Z`, `Styles`, `Random ↻`), and scroll-to-top `↑`.
  - **Virtualized Grid Cards:** Card height adapts smoothly to specimen font size (`14px` packs tightly; `140px` gives generous showcase space). Stale-while-revalidate caching prevents flashing on resize/typing.
    - **Click specimen body → Inline Card Live Preview:** Highlighted cream hairline border, style dropdown, variable `Weight` slider, live per-card text input, `Apply to All`, `Reset`, `View Family`, and `✕`.
    - **Click font name / top headline bar → Floating Font Overview Modal:** Centered `860px` scrollable modal over an `opaque` dimmed backdrop (blocks all background input). Shows live playground, variable axes, live OpenType feature/alternate glyph toggles, family styles (with per-weight activation for installed fonts), rendered character-set/glyph showcase, source link, collections, custom tags, license viewer, and **conditional `Reveal in Folder`** (only shown when locally installed).
  - **Floating Settings Modal:** Centered modal (up to `820 × 640px`) over an `opaque` backdrop, with the pages on the left (`SettingsPage`) and the settings of the open page on the right: Appearance, Views & Previews, Installing, Font Sources, Library & Storage, Keyboard Shortcuts. It reopens on the page that was open last. A new setting belongs on one of these pages.
  - **Notices above the grid:** Library problems and notes, sources that could not be refreshed, and running or failed installs (progress, `Cancel`, `Retry`, `Dismiss`).
  - **Failed previews** show "Preview unavailable" and are retried only on refresh or click.
- **Keyboard Shortcuts:** `?` or `F1` shows all of them. They can be changed under Settings → Keyboard Shortcuts, and appear in the tooltips. `Esc` closes whatever is on top.
- **Layout Stability Guarantee:** All dynamic-label buttons use `Wrapping::None` and fixed dimensions so state transitions never wrap lines or shift adjacent UI elements.

---

## 9. Performance & Resource Safeguards

- **Preview Concurrency & Cancellation:** Bounded to `12` concurrent background preview fetch/render tasks (`tokio::sync::Semaphore`); queued tasks check an `AtomicU64` render epoch and abort immediately if superseded by scroll/resize/typing.
- **Memory & GPU Texture Bounds:** `AppState.specimens` and `YafaApp.card_handles` are LRU-capped at `256` entries and 96 MB; `FontRenderer` uses bounded LRU caches for both RGBA bitmaps (64 MB default) and raw font bytes (96 faces) with poison-safe mutex recovery.
- **Zero-Allocation Hot Search Path:** `CompiledQuery` tokenizes once per keystroke, matches prepared `SearchTerms`, and uses a stack-allocated 3-row rolling Damerau-Levenshtein buffer for terms under 32 chars.
- **Network & DB Safety:** `ReqwestHttpClient` enforces `10s` connect / `30s` idle timeouts, 64 MB for lists and previews and 1 GB for downloads; at most 3 installs run at once; `CacheDb` runs in `WAL` mode with `busy_timeout = 5000`; catalog sync runs HTTP fetches in parallel and commits SQLite inside a single `spawn_blocking` session.

---

## 10. Feature Milestones & Roadmap

The approved post-v1.0 designer feature roadmap was split into six milestones in **[docs/MILESTONES.md](./MILESTONES.md)**. All of them are complete:
1. **M1:** In-App Import Picker, System-to-Library Copy & Overview-Only Copy Actions
2. **M2:** Categorized Filter & Tag Popover, Provider/Status/Script Filters & Batch/Custom Tagging
3. **M3:** Overview Specimen Power Tools (Waterfall Mode, Interactive Glyph Browser & Named `fvar` Instances)
4. **M4:** Local Metadata/Notes Editor, Static↔Variable Format Switch, Custom Preview Colors (WCAG Contrast) & Compare Style/Weight/Tracking Controls
5. **M5:** Right-Click Context Menu, `Deactivate All`, Sidebar Collection Active Toggles & `Ctrl+Z` Undo Stack
6. **M6:** App-Wide Hover Tooltips (with live Shortcuts & Settings Explainers), `?` Shortcuts Overlay & Shortcut Rebinding Menu

### Future Ideas (Post-Milestones)
- **`yafa-cli` companion:** `search`, `install`, `activate`, `deactivate`, `sync`, `refresh`, `status` powered directly by `yafa-core`.
- **Expanded Indie Foundries & Community Manifests:** Open Foundry, Collletttivo, additional Velvetyne & LOMT releases, and user-supplied JSON provider manifests.
- **Native Installers / AppImage / Flatpak:** Wrap the portable archives built by `scripts/package-windows.ps1` and `scripts/package-linux.sh` into MSI/Inno Setup / Velopack and AppImage/Flatpak bundles.

---

## 11. Build, Test & Environment Notes

- **Windows MSVC Toolchain:** On machines where `link.exe` is not on the default `PATH`, invoke Cargo via Visual Studio Build Tools (`vcvars64.bat`):
  ```powershell
  cmd /c """C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"" && cargo test --workspace"
  ```
- **TLS Backend:** `reqwest` intentionally uses `default-features = false, features = ["native-tls", ...]` so builds never require CMake/NASM (`aws-lc-rs`).
- **Testing Tiers:**
  - **Fast offline suite (`cargo test --workspace`):** Covers `yafa-core`, `yafa-sources` (mocked HTTP), `yafa-render` (mathematical invariants: monotonic variable ink, kerning advance, ligature shaping, OpenType feature toggles, unicase fallback, LRU eviction), and `yafa-gui` (pure reducer state transitions, plus installs from a local test server).
  - **Windows HKCU activation tests (`cargo test -p yafa-os`):** Uses throwaway `HKCU\SOFTWARE\yafa-test-*` keys and temp folders, never the real font registry (must run outside restricted sandboxes).
  - **Pictures of the README (`docs/images`):** `pictures_for_the_readme` in `ui_snapshots.rs` draws them as `readme_*.png`. After a visible change of the interface, look at them and copy them over without the prefix.
  - **Opt-in live smoke & visual contact-sheet tests (`-- --ignored`):** Live provider/installer smoke checks in `yafa-sources` and composite specimen PNG contact-sheet generator in `yafa-render`.
