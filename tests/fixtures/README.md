# Test Font Fixtures

Compact open-licensed (SIL Open Font License 1.1) font fixtures used by `yafa-render` invariant tests and the opt-in contact-sheet verification test.

| File | Format | Role | Source |
| :--- | :--- | :--- | :--- |
| `Lato-Regular.ttf` | Static `.ttf` (TrueType) | Kerning pairs (`AV`, `To`) | https://github.com/google/fonts (`ofl/lato/Lato-Regular.ttf`) |
| `SourceSans3-Regular.otf` | Static `.otf` (CFF cubic) | CFF outline extraction & rasterization | https://github.com/adobe-fonts/source-sans (`release/OTF/SourceSans3-Regular.otf`) |
| `OpenSans-VF.ttf` | Variable `.ttf` (`wdth`, `wght`) | Multi-axis variation interpolation | https://github.com/google/fonts (`ofl/opensans/OpenSans[wdth,wght].ttf`) |
| `JetBrainsMono-Regular.ttf` | Static `.ttf` | Coding ligatures (`->`, `!==`) & diacritics (`Café € äöü`) | https://github.com/JetBrains/JetBrainsMono (`fonts/ttf/JetBrainsMono-Regular.ttf`) |

All fonts are licensed under the **SIL Open Font License, Version 1.1**.
