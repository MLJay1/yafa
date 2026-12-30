<p align="center">
  <img src="assets/icon/yafa.png" width="96" height="96" alt="Yafa icon">
</p>

<h1 align="center">Yafa</h1>

<p align="center">
  Yet another font app for Windows and Linux.<br>
  Find free fonts online, install them, and activate only the ones you need.
</p>

<p align="center">
  <a href="https://github.com/MLJay1/yafa/actions/workflows/ci.yml"><img src="https://github.com/MLJay1/yafa/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License: MIT OR Apache-2.0">
</p>

![The library in Yafa, with four fonts in two columns and collections on the left](docs/images/library.png)

## Features

**Find and install**
- Search seven online catalogs and your own fonts in one place, with typo-tolerant or exact search.
- Filter by source, classification, style, script, license and your own tags.
- Preview every font with your own text, as a list or in up to three columns.
- Install with one click, and update when the source has a new version. Fonts from elsewhere can be linked to a source.

**Inspect and compare**
- View a font as a headline, a paragraph, or in a range of sizes.
- Adjust variable axes, toggle OpenType features, and browse all glyphs.
- Check whether a font has the characters you need.
- Compare up to three fonts, or pair a heading with body text, in your own colors.

**Organize**
- Activate and deactivate single fonts or whole collections, without administrator rights.
- Use collections, favorites, tags and notes. Export a collection as a `.zip` file.
- Import `.ttf`, `.otf` and `.ttc` files, folders and `.zip` archives. `.woff2` files can be converted during import (off by default).
- Import fonts from a link to a GitHub project or a download.
- Get asked about importing when your browser has downloaded a font from any website (off by default).
- Move fonts that you installed without Yafa into the library. Only for fonts that are installed for everyone, Windows asks for administrator rights.
- Find fonts that your apps get more than once, from the library or also the system, and keep only one of each.

**Customize**
- Combine eight themes with twelve color palettes, light and dark.
- Change the keyboard shortcuts, the start view and the contrast.

| Font overview | Comparing fonts |
| :---: | :---: |
| ![The overview of Open Sans with its variable axes](docs/images/overview.png) | ![A heading in Open Sans above text in Lato, on a cream background](docs/images/compare.png) |
| **Filters and tags** | **Themes and palettes** |
| ![The filter panel with sources, styles and scripts](docs/images/filters.png) | ![The appearance settings with eight themes and twelve palettes](docs/images/themes.png) |

## Installation

All downloads are on the [releases page](https://github.com/MLJay1/yafa/releases). Each one has a `.sha256` file to check it with.

### Windows 10 and 11 (64-bit)

Download [`yafa.exe`](https://github.com/MLJay1/yafa/releases/latest/download/yafa.exe) and start it. It is a single file that you can keep anywhere. The `.zip` file contains the same program with the README and licenses.

The program is not signed. If Windows shows "Windows protected your PC", choose **More info**, then **Run anyway**.

### Linux (x86_64)

Unpack the `.tar.gz` file and start `yafa`. To add it to your applications menu, run this in the unpacked folder:

```sh
install -Dm755 yafa ~/.local/bin/yafa
install -Dm644 yafa.desktop ~/.local/share/applications/yafa.desktop
install -Dm644 yafa.png ~/.local/share/icons/hicolor/256x256/apps/yafa.png
install -Dm644 yafa.svg ~/.local/share/icons/hicolor/scalable/apps/yafa.svg
```

Yafa needs glibc 2.35 (Ubuntu 22.04, Debian 12, Fedora 36) or newer, OpenSSL 3 and fontconfig, which most desktop systems have. File dialogs use the desktop portal or `zenity`.

macOS is not supported.

## Font sources

| Source | Content |
| :--- | :--- |
| [Google Fonts](https://fonts.google.com) | The full catalog, with detailed tags |
| [Fontshare](https://www.fontshare.com) | Free fonts by the Indian Type Foundry |
| [Fontsource](https://fontsource.org) | Open-source fonts that are not on Google Fonts |
| [Nerd Fonts](https://www.nerdfonts.com) | Coding fonts with additional icons |
| Indie Open Foundries | Over 90 selected fonts from [Velvetyne](https://velvetyne.fr), [Collletttivo](https://www.collletttivo.it), [The League of Moveable Type](https://www.theleagueofmoveabletype.com), GitHub projects and others |
| [Font Squirrel](https://www.fontsquirrel.com) | Fonts that are free for commercial use |
| [Font Library](https://fontlibrary.org) | Free fonts published by their designers |

A font that several sources offer is listed once, and you can choose which source to install it from. Each source can be switched off in the settings.

Yafa is not affiliated with these sources. Fonts belong to their authors and have their own licenses. By default, only fonts marked as free for commercial use are listed. That relies on the information of the sources, so check the license of a font before you use it in your work.

## Your files

On the first start, you choose a folder for your fonts. The default is `YafaFonts` in your home folder:

```text
YafaFonts/
├── inbox/       Files placed here are imported automatically
├── library/     One folder per font family, with its license and details
└── yafa.toml    Collections, tags, favorites, active fonts and settings
```

These are ordinary files that you can back up or sync between computers. Files that can't be imported are moved to `inbox/_skipped`, not deleted. Fonts that you uninstall or replace go to the recycle bin.

| | Windows | Linux |
| :--- | :--- | :--- |
| Settings of this computer | `%APPDATA%\yafa` | `~/.config/yafa` |
| Cache, and backups of `yafa.toml` | `%LOCALAPPDATA%\yafa` | `~/.cache/yafa` |
| Active fonts | `%LOCALAPPDATA%\Microsoft\Windows\Fonts\yafa` | `~/.local/share/fonts/yafa` |

Yafa also lists the fonts of your system. It only changes those that you installed yourself, and only when you move them into the library.

## Privacy

Yafa has no accounts, no tracking and no telemetry. It connects to the sources that are switched on, to load catalogs, previews and fonts, and to GitHub for its list of indie fonts. Once a day, it asks the sources whether installed fonts have a new version, and GitHub whether there is a new version of Yafa. You can switch both off in the settings.

For bug reports, Yafa keeps a short log in the cache folder (`yafa.log`, see **Settings → About Yafa**). It contains no names, folders, fonts or texts, and is never sent anywhere.

## Keyboard shortcuts

| Keys | Action |
| :--- | :--- |
| `Ctrl+F` | Search fonts |
| Arrow keys, `Enter` | Choose a font and open it |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next or previous view, settings page or preview mode |
| `Space` | Activate or deactivate |
| `Ctrl+A` | Select all fonts |
| `Delete` | Uninstall selected fonts |
| `Ctrl+Z` | Undo the last change to active fonts, favorites, tags or collections |
| `Ctrl+I` | Import fonts |
| `Ctrl+R` or `F5` | Look for new and changed fonts |
| `Ctrl+Shift+C` | Switch between list and columns |
| `Ctrl+Shift+L` | Light or dark previews |
| `Ctrl+Shift+M` | Open or close Compare |
| `Ctrl+,` | Open or close Settings |
| `?` or `F1` | Show all shortcuts |
| `Esc` | Close what is on top |

All of them can be changed under **Settings → Keyboard Shortcuts**, except `Esc`, `Ctrl+Tab` and the arrow keys.

## Building from source

You need a recent stable version of [Rust](https://rustup.rs), and:

- **Windows:** the "Desktop development with C++" workload of the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
- **Linux:** `pkg-config` and the OpenSSL headers, on Debian and Ubuntu `sudo apt install pkg-config libssl-dev`

```sh
git clone https://github.com/MLJay1/yafa.git
cd yafa
cargo run --release -p yafa-gui
```

`scripts/package-windows.ps1` and `scripts/package-linux.sh` build the release archives in `dist`.

The interface uses [iced](https://iced.rs). The code is divided into five crates:

| Crate | Purpose |
| :--- | :--- |
| `yafa-core` | Library folder, settings, search index, import |
| `yafa-sources` | Online sources, downloads, preview cache |
| `yafa-render` | Text rendering with axes and OpenType features |
| `yafa-os` | Font activation on Windows and Linux |
| `yafa-gui` | The desktop app |

Before you open a pull request, run:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

[Bug reports](https://github.com/MLJay1/yafa/issues) and pull requests are welcome.

## License

Yafa is available under the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option. Contributions are accepted under the same terms.

## Credits

- App icon, redrawn for Yafa: <a href="https://www.flaticon.com/free-icons/letter-y" title="letter y icons">Letter y icons created by NajmunNahar - Flaticon</a>
- Typeface of the Terminal theme: [Inconsolata](https://github.com/googlefonts/Inconsolata), under the [SIL Open Font License](crates/yafa-gui/assets/fonts/Inconsolata-OFL.txt)
- Fonts in the tests and pictures: JetBrains Mono, Lato, Open Sans and Source Sans 3, under the [SIL Open Font License](https://openfontlicense.org). Details are in [tests/fixtures](tests/fixtures/README.md).
