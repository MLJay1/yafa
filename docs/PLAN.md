# yafa (Yet Another Font App) — Architecture & Milestone Plan

## 1. Product Vision & Core Workflow

**yafa** is a fast, local-first, cross-platform (**Windows & Linux**) font manager and installer written in pure Rust, tailored for designers.

**Primary 10-second Designer Loop:**
1. Open `yafa` (instant startup from local SQLite index).
2. Type a project headline into the live preview bar and filter by vibe/style tags (`serif`, `friendly`, `sci-fi`, `modern`, `editorial`, `variable`, etc.).
3. Scroll live-rendered previews across local *and* uninstalled online fonts; open the slide-over drawer to test **Variable Axis sliders** (`wght`, `wdth`, `opsz`, `slnt`).
4. Click **Install** (1 click) — `yafa` downloads, unpacks, cleans junk, preserves the license, files fonts into a strict local folder, and activates them in the OS.
5. Return to your design app and use the font immediately.

---

## 2. Architecture Overview

```mermaid
flowchart TD
    GUI["yafa-gui (iced)"] --> Core["yafa-core"]
    GUI --> Render["yafa-render (skrifa + rustybuzz + swash)"]

    Core --> Sources["yafa-sources (Client-Side Providers)"]
    Core --> OS["yafa-os (Windows & Linux Activation)"]
    Core --> FS["YafaFonts/ (Strict Source of Truth)"]
    Core --> Cache["OS Cache Dir (SQLite FTS5 + Preview LRU)"]

    Sources --> Cache
    Render --> FS
    Render --> Cache
```

### Cargo Workspace Layout
| Crate | Responsibility |
| :--- | :--- |
| **`yafa-core`** | Domain models, `yafa.toml` & `family.toml` persistence, SQLite FTS5 catalog/local index, startup & live-watcher reconciliation, zip/archive unpacker & deduplicator. Decoupled from UI so a CLI companion can be added cleanly later. |
| **`yafa-render`** | Framework-agnostic off-thread font specimen renderer (`skrifa` + `rustybuzz` + `swash`/`zeno`), variable axis interpolation, bounded in-memory LRU texture cache. |
| **`yafa-sources`** | `FontProvider` trait, clean client-side providers (Google Fonts, Fontshare, Font Squirrel, indie foundries), ETag/TTL sync, cross-source deduplication, lazy online preview subset fetcher + bounded disk LRU cache. |
| **`yafa-os`** | OS font activation/deactivation & read-only system font discovery for Windows and Linux. |
| **`yafa-gui`** | Pure-Rust `iced` desktop application (3-zone designer UI, virtualized specimen list, slide-over drawer with variable axis sliders, first-run folder onboarding). |

---

## 3. Storage & Local-First Data Model

### Strict User Folder (`YafaFonts/` — Source of Truth)
Chosen/confirmed on first launch (defaults to `~/YafaFonts`; pointer stored in OS config: `%APPDATA%\yafa\config.toml` or `~/.config/yafa/config.toml`). Completely portable and safe to sync via Syncthing, Dropbox, OneDrive, or Git.

```text
YafaFonts/
├── inbox/                      # Drop .zip / .ttf / .otf here anytime; auto-ingested
├── library/
│   └── <family-slug>/          # e.g., clash-display/, inter/, syne/
│       ├── family.toml         # Source origin, license, URL, normalized tags
│       ├── LICENSE.txt         # Preserved license file(s)
│       └── *.ttf / *.otf       # Clean desktop font files only
└── yafa.toml                   # Declarative state: collections, tags, favorites, active fonts, prefs
```

> **Cross-Machine Declarative Sync:** `yafa.toml` stores both organizational metadata (collections, favorites, custom tags) *and* the desired **Active** font/weight list. When `YafaFonts/` is synced between Windows and Linux, launching `yafa` automatically reconciles OS-active fonts to match `yafa.toml`.

### Disposable Cache (OS Cache Directory)
Stored in `%LOCALAPPDATA%\yafa\` (Windows) / `~/.cache/yafa/` (Linux). Can be deleted and rebuilt at any time without data loss:
- **`cache.db` (SQLite + FTS5):** Fast local file index (`path`, `size`, `mtime`, `sha256`, parsed OpenType metadata), cached online provider catalogs, unified tag index, and deduplicated family view.
- **`preview-cache/`:** Bounded LRU disk cache (default 200 MB) storing ~15–50 KB preview font subsets fetched lazily as online cards scroll into view.

---

## 4. Smart Reconciliation & Format Rules

Runs automatically on startup (fast `(path, size, mtime)` diff against SQLite) and continuously via a debounced `notify` file watcher:

- **Auto-Ingest (`inbox/` & loose files in `library/`):**
  - Unpacks `.zip` archives, discards OS junk (`__MACOSX`, `.DS_Store`, `Thumbs.db`), preserves `LICENSE*` / `OFL*` files.
  - Parses OpenType `name` tables (`skrifa` — preferring Typographic Family ID 16/17 with fallback to ID 1/2) to determine canonical `<family-slug>`.
  - **Smart Dual-Format Deduplication:** When an archive includes both `.otf` and `.ttf` for the exact same style, keeps the preferred desktop format (**`.ttf` for variable**, **`.otf` for static**) and skips redundant copies.
  - **Webfont Drops (`.woff` / `.woff2`):** Ignored on import with a clear non-blocking notice (auto-decompression reserved for v1.1).
  - **Hash Deduplication & Collisions:** Exact SHA-256 duplicates are skipped silently; genuine family-slug name collisions prompt the user before overwriting.
- **Deletions & Moves:** Missing files are removed from SQLite, dead OS links/registry entries are cleaned up automatically, and a non-intrusive summary toast reports reconciled changes.

---

## 5. OS Font Activation & System Fonts

Fonts have two local states (**In Library** vs. **Active**). **System fonts** are scanned read-only and never modified.

| Platform | Activation (`Active`) | Deactivation (`In Library`) | System Fonts (Read-Only) |
| :--- | :--- | :--- | :--- |
| **Linux** | Symlink active files into `~/.local/share/fonts/yafa/<family-slug>/` + debounced `fc-cache` | Remove symlinks + debounced `fc-cache` | Discover via `fontconfig` / `/usr/share/fonts` & `~/.local/share/fonts` (excluding `yafa/`) |
| **Windows** | Copy active files to `%LOCALAPPDATA%\Microsoft\Windows\Fonts\yafa\`, register in `HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts`, call `AddFontResourceW` + broadcast `WM_FONTCHANGE` | Call `RemoveFontResourceW`, remove `HKCU` entry, broadcast `WM_FONTCHANGE`, delete copy (if locked by an open app, record in `pending_cleanup` for next launch) | Discover via `C:\Windows\Fonts` + `HKLM` / `HKCU` registry (excluding `yafa\`) |

> **Note:** Copying active files into Windows' per-user Fonts folder (rather than registering paths directly inside `YafaFonts/library/`) keeps your `YafaFonts/` folder 100% unlocked for editing, moving, or syncing even while fonts are actively used by design apps.

---

## 6. Online Catalog, Vibe Tagging & Deduplication

### Client-Side Provider Architecture
Each source implements an async `FontProvider` trait cached locally in SQLite with a **7-day TTL**, conditional `ETag` / `If-Modified-Since` headers, and a manual **Refresh Catalog** button — zero dependency on any central backend or single repo (~5 small HTTP requests per week).

**Milestone 1 Sources:**
1. **Google Fonts (`google/fonts` metadata + `tags/all/families.csv`):** ~1,750+ families with static & variable `.ttf` downloads + official weighted expressive mood tags (`Friendly`, `Futuristic`, `Modern`, `Playful`, `Elegant`, `Vintage`, `Technical`, etc.).
2. **Fontshare (Public JSON API):** ~100+ studio-grade, commercial-free designer families (*Satoshi, Clash Display, General Sans, Cabinet Grotesk…*).
3. **Font Squirrel (Public JSON API):** ~1,000+ curated commercial-free fonts with classifications and direct desktop `.zip` downloads.
4. **Indie Open Foundries (Clean JSON / GitHub):** Curated high-craft foundries such as **Velvetyne Type Foundry**, **The League of Moveable Type**, and **Uncut.wtf**.
5. **Opt-in / Secondary (Phase 2+):** Font Library (`fontlibrary.org`), Nerd Fonts (GitHub Releases).

### Deduplication & Licensing
- **Cross-Source Merging:** Normalize canonical family slug + verify designer/foundry similarity (preventing false merges of unrelated fonts sharing a generic name). Merge duplicates into a single catalog entry ranked by priority: `Original Foundry > Google Fonts (Variable TTF) > Fontshare > Font Squirrel > Secondary`, with alternative sources selectable in the detail drawer.
- **Local-to-Online Matching:** Cross-reference normalized family names + OpenType metadata so online cards immediately display **`Active`** or **`In Library`** badges.
- **Commercial Safety Defaults:** Clear license badges (`OFL`, `Apache`, `ITF Free`, `Personal Only`) on every card. Online browsing defaults to **Commercial-use safe** with a 1-click toolbar toggle to include personal/unknown licenses.
- **Format Preference:** User setting in `yafa.toml`; defaults to **Variable font preferred** when a source offers both variable and static builds.

---

## 7. Designer UI Layout (`iced`)

- **First-Run Onboarding:** Single-step folder picker confirming `YafaFonts/` location (defaults to `~/YafaFonts`), immediately loading any existing library or starting initial catalog sync.
- **Left Sidebar:** Views (`Browse Online`, `My Library`, `Active`, `System`), `Favorites`, `Collections`, and quick tag filters.
- **Top Sticky Toolbar:**
  - Instant search box (auto-focused on launch).
  - Vibe & category tag chips (`Serif`, `Sans`, `Display`, `Mono`, `Friendly`, `Sci-Fi`, `Modern`, `Variable`, etc.) + `Commercial-safe` toggle.
  - **Live Custom Sample Text** input + font size slider + light/dark specimen canvas toggle.
- **Main Virtualized Specimen List:**
  - Smooth GPU-rendered preview strips from `yafa-render` (including lazy-loaded previews for uninstalled online fonts).
  - Family name, style/variable count, license badge, and **1-click Install / Activate** toggle (operates at family level by default).
- **Slide-Over Detail Drawer:**
  - **Interactive Variable Axis Sliders** (`wght`, `wdth`, `opsz`, `slnt`, plus any custom axes exposed by `skrifa`) updating the live specimen in real time.
  - Expandable style list with **per-weight Active toggles**.
  - Collection assignment, custom user tags, source selector, full license viewer, and **Reveal in Folder** button.

---

## 8. Implementation Roadmap

### Milestone 1 (MVP)
1. **Phase 1 — Workspace, Core & Reconciliation (`yafa-core`):**
   - Cargo workspace setup, `yafa.toml` / `family.toml` config models, SQLite FTS5 schema.
   - OpenType metadata parser (`skrifa`), zip unpacker with format dedupe & junk stripping, startup reconciliation engine, unit tests.
2. **Phase 2 — OS Integration & Online Providers (`yafa-os`, `yafa-sources`):**
   - Linux (`~/.local/share/fonts/yafa` + debounced `fc-cache`) and Windows (`%LOCALAPPDATA%\Microsoft\Windows\Fonts\yafa` + HKCU + `AddFontResourceW` / `WM_FONTCHANGE` + deferred locked-file cleanup).
   - Read-only system font discovery on both OSes.
   - Direct client-side providers for Google Fonts (+ expressive tags), Fontshare, Font Squirrel, and initial indie foundries + cross-source deduplicator + integration tests.
3. **Phase 3 — Off-Thread Renderer & Designer GUI (`yafa-render`, `yafa-gui`):**
   - Off-thread specimen shaping/rasterization (`skrifa` + `rustybuzz` + `swash`/`zeno`), variable axis interpolation, in-memory LRU texture cache + bounded 200 MB online preview disk cache.
   - `iced` 3-zone UI: first-run folder picker, live custom preview toolbar, vibe tag filtering, virtualized card list, 1-click install/activate, collections, slide-over detail drawer with **Variable Axis Sliders** & per-weight toggles.
4. **Phase 4 — Live Watcher, Edge Cases & Packaging:**
   - `notify` live file watcher + collision dialog + reconciliation toast.
   - Cross-platform verification on Windows (file-locking, live app reload) and Linux (`fc-cache` behavior).
   - Packaging targets (Windows portable `.zip` / installer; Linux binary / AppImage / Flatpak).

### Milestone 1.1 (Post-MVP Enhancements)
- **`yafa-cli` companion:** `search`, `install`, `activate`, `deactivate`, `sync`, `refresh`, `status` powered directly by `yafa-core`.
- Side-by-side font comparison & Heading/Body pairing view.
- Full glyph/character map & Unicode language coverage inspector (`€`, Cyrillic, umlauts, CJK).
- OpenType feature playground toggles (`liga`, `dlig`, `smcp`, `tnum`).
- Optional `.woff` / `.woff2` auto-decompression on import.
- Additional indie foundries, Nerd Fonts toggle, and optional community provider plugins.

---

## 9. Testing & Verification Strategy (Lean & Low-Overhead)

Designed to catch real rendering and OS bugs while keeping test runs fast and low-overhead (no heavy harnesses or dozens of screenshots to inspect).

### Compact Fixture Set (`tests/fixtures/`)
Keep the test suite tiny (~5–6 open-licensed fonts + 2 synthetic edge cases):
1. **Static `.ttf`** (TrueType curves + kerning pairs like `AV`, `To`).
2. **Static `.otf`** (CFF cubic curves).
3. **Variable `.ttf`** (multi-axis `wght` / `wdth` interpolation).
4. **Ligature `.ttf`** (coding ligatures `->`, `!==` + Unicode diacritics).
5. **Edge-case font** (Variable CFF2 `.otf` or multi-face `.ttc`).
6. **Synthetic adversarial fixtures** (generated in tests: messy `.zip` with `__MACOSX`, dual `.otf`/`.ttf`, `.woff2`, `LICENSE.txt`; plus a truncated/corrupt `.ttf`).

### Fast Automated Tests (`cargo test`, runs in seconds)
- **`yafa-render` (Mathematical Invariants + Hash Regression):**
  - Assert variable weight ink density increases monotonically (`ink(wght=100) < ink(400) < ink(900)`).
  - Assert kerning narrows advance width (`w("AV") < w("A") + w("V")`) and ligatures merge into a single glyph ID.
  - Assert no glyph clipping at texture edges and no `.notdef` (glyph ID 0) for known supported characters.
  - Lock fast pixel-buffer checksums / snapshots to catch unintended regressions after updates.
- **`yafa-core`:** `TempDir` integration tests for archive unpacking, dual-format dedupe, reconciliation (adds/deletes/collisions), `yafa.toml` round-trips, and SQLite FTS5 search.
- **`yafa-sources`:** Small static JSON fixtures (mocked HTTP) for catalog parsing, ETag `304` handling, cross-source deduplication, and license filtering—plus one opt-in `#[ignore]` live smoke test.
- **`yafa-os`:** Platform-native tests run locally / in CI matrix:
  - **Windows:** Isolated `HKCU` + `AddFontResourceW` + verify DirectWrite sees the font + simulate an open file handle lock to verify `library/` stays unlocked and `pending_cleanup` clears it.
  - **Linux:** Temp `XDG_DATA_HOME` symlinks + `fc-cache` + verify `fc-list` / `fc-match` reflects activation state.
- **`yafa-gui`:** Pure unit tests on `iced` `Message -> update()` state transitions (no window required).

### Reference Oracle Spot-Check (Single Contact Sheet)
- To verify true rendering fidelity without churning through dozens of images, a single opt-in verification test (`--ignored`) renders **one composite contact-sheet PNG** showing all fixture fonts (including variable weights & ligatures) rendered by `yafa-render` directly next to a reference render (headless browser/Skia or OS reference) + a simple SSIM score per row.
- Run once when `yafa-render` is built and whenever rendering dependencies (`skrifa` / `rustybuzz` / `swash`) are upgraded.

