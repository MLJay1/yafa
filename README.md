<p align="center">
  <img src="assets/icon/yafa.png" width="96" height="96" alt="Yafa icon">
</p>

<h1 align="center">Yafa</h1>

<p align="center">
  Yet Another Font App: a fast font manager for designers, for Windows and Linux.<br>
  Browse free fonts from seven sources, try them with your own text, and install them with one click.
</p>

<p align="center">
  <a href="https://github.com/MLJay1/yafa/actions/workflows/ci.yml"><img src="https://github.com/MLJay1/yafa/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License: MIT OR Apache-2.0">
</p>

![The library in Yafa, with four fonts in two columns and collections on the left](docs/images/library.png)

> **Status:** Yafa is young (version 0.1.0). There are no ready-made downloads yet, so for now you [build it yourself](#build-and-run).

## Features

**Find fonts**
- Search the fonts on your computer and the online catalogs in one place: fuzzy, exact, or with a `"quoted phrase"`.
- Filter by source, classification, mood, script, install status and your own tags.
- Browse Online shows only fonts marked as free for commercial use, unless you switch that off.
- See your own text in every font, as a list or in one to three columns. Each view remembers its layout.

**Look closer**
- Preview a font as a headline, a paragraph, or a waterfall of sizes.
- Move the axes of variable fonts, pick their named instances, and switch OpenType features on and off.
- Browse all glyphs, and check whether a font has the characters you need.
- Compare fonts side by side, or as a pair of heading and body text, in your own colors with their contrast ratio.

**Keep order**
- Activate fonts only while you need them, one at a time or a whole collection at once. No administrator rights needed.
- Sort fonts into collections, and add favorites, tags and notes. Export a collection as a `.zip`.
- Import `.ttf`, `.otf` and `.zip` files with a dialog, by drag and drop, or by putting them into the inbox folder. `.woff2` files can be converted during import.
- Move fonts you installed without Yafa into the library. They stay available to your other apps, and the old files go to the Recycle Bin.
- See when a source has a new version of an installed font, and update it with one click. Your notes, tags and collections stay.
- Undo activations and changes to collections with `Ctrl+Z`.

**Make it yours**
- Three themes for the shapes (Editorial, Standard, and Fluent like Windows 11), each with any of twelve color palettes. Also a contrast slider and a choice of icons for the window.
- Choose the view Yafa starts with, and change almost any keyboard shortcut.

| Overview of a font | Heading and body text as a pair |
| :---: | :---: |
| ![The overview of Open Sans with its variable axes](docs/images/overview.png) | ![A heading in Open Sans above text in Lato, on a cream background](docs/images/compare.png) |
| **Filters and tags** | **The Paper palette, with the right-click menu** |
| ![The filter panel with sources, moods and scripts](docs/images/filters.png) | ![The library in the light Paper palette](docs/images/paper.png) |

## Font sources

| Source | What you find there |
| :--- | :--- |
| [Google Fonts](https://fonts.google.com) | The large catalog, with detailed tags |
| [Fontshare](https://www.fontshare.com) | Free fonts by the Indian Type Foundry |
| [Fontsource](https://fontsource.org) | Open-source fonts that are not on Google Fonts |
| [Nerd Fonts](https://www.nerdfonts.com) | Coding fonts with extra icons |
| Indie Open Foundries | Over 90 hand-picked fonts from [Velvetyne](https://velvetyne.fr), [Collletttivo](https://www.collletttivo.it), [The League of Moveable Type](https://www.theleagueofmoveabletype.com), GitHub projects and more |
| [Font Squirrel](https://www.fontsquirrel.com) | Fonts that are free for commercial use |
| [Font Library](https://fontlibrary.org) | Free fonts, published by the designers themselves |

A font offered by several sources appears once. Yafa suggests the source with the most complete files, and you can choose another. Each source can be switched off in the settings.

Yafa is not affiliated with these sources. The fonts belong to their authors and come with their own licenses. The commercial filter relies on what the sources say, so read a font's license before you use it in your work.

**Privacy:** Yafa needs no account and has no tracking. It connects only to the sources that are switched on and the servers that host their files, to load font lists, previews and downloads.

## Build and run

You need a recent stable version of [Rust](https://rustup.rs).

- **Windows** also needs the "Desktop development with C++" workload of the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).
- **Linux** also needs a few packages. On Debian and Ubuntu:

  ```sh
  sudo apt-get install libfontconfig1-dev libssl-dev pkg-config libxkbcommon-dev libwayland-dev libgtk-3-dev
  ```

Then:

```sh
git clone https://github.com/MLJay1/yafa.git
cd yafa
cargo run --release -p yafa-gui
```

The program is then at `target/release/yafa` (`yafa.exe` on Windows). You can move it anywhere.

To build an archive to pass on, with a checksum, run the script for your system. The result is in `dist`:

```sh
./scripts/package-linux.sh          # Linux
```

```powershell
.\scripts\package-windows.ps1       # Windows
```

macOS is not supported yet.

## Where your fonts are

On the first start you choose a folder for your fonts. The default is `YafaFonts` in your home folder:

```text
YafaFonts/
├── inbox/       Put font files or .zip archives here and Yafa files them for you
├── library/     One folder per font family, with its license
└── yafa.toml    Your collections, tags, favorites, active fonts and most settings
```

These are ordinary files that you can back up, or sync between computers. Files that can't be imported are never deleted; they go to `inbox/_skipped`.

| | Windows | Linux |
| :--- | :--- | :--- |
| Settings of this computer | `%APPDATA%\yafa` | `~/.config/yafa` |
| Cache, and backups of `yafa.toml` | `%LOCALAPPDATA%\yafa` | `~/.cache/yafa` |
| Active fonts | `%LOCALAPPDATA%\Microsoft\Windows\Fonts\yafa` | `~/.local/share/fonts/yafa` |

The fonts of your system are shown too, but Yafa never changes them.

## Keyboard shortcuts

| Keys | Action |
| :--- | :--- |
| `Ctrl+F` | Search fonts |
| Arrow keys, `Enter` | Choose a font and open it |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next or previous view, settings page or preview mode |
| `Space` | Activate or deactivate |
| `Ctrl+A` | Select all fonts |
| `Delete` | Uninstall selected fonts |
| `Ctrl+Z` | Undo the last change |
| `Ctrl+I` | Import fonts |
| `Ctrl+R` or `F5` | Refresh all font lists |
| `Ctrl+Shift+C` | Switch between list and columns |
| `Ctrl+Shift+L` | Light or dark previews |
| `Ctrl+Shift+M` | Open or close Compare |
| `Ctrl+,` | Open or close Settings |
| `?` or `F1` | Show all shortcuts |
| `Esc` | Close what is on top |

All of them can be changed under **Settings → Keyboard Shortcuts**, except `Esc`, `Ctrl+Tab` and the arrow keys.

## Development

Yafa is written in Rust, with [iced](https://iced.rs) for the interface.

| Crate | Purpose |
| :--- | :--- |
| `yafa-core` | Library folder, settings, search index, import |
| `yafa-sources` | Online sources, downloads, preview cache |
| `yafa-render` | Drawing text with any font, axis and feature |
| `yafa-os` | Activating fonts on Windows and Linux |
| `yafa-gui` | The desktop app |

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Renders headless UI snapshots into target/ui-snapshots without opening a window
cargo test -p yafa-gui --test ui_snapshots -- --ignored
```

Bug reports and pull requests are welcome.

## License

Yafa is available under the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), whichever you prefer. Contributions are accepted under the same terms.

## Credits

- App icon, redrawn for Yafa: <a href="https://www.flaticon.com/free-icons/letter-y" title="letter y icons">Letter y icons created by NajmunNahar - Flaticon</a>
- Fonts in the tests and pictures: JetBrains Mono, Lato, Open Sans and Source Sans 3, under the [SIL Open Font License](https://openfontlicense.org). Details are in [tests/fixtures](tests/fixtures/README.md).
