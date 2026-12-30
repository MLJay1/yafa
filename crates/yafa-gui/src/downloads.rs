//! Notices fonts that the user has downloaded with a browser.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use yafa_core::has_fonts;

const EXTENSIONS: [&str; 4] = ["zip", "ttf", "otf", "ttc"];

/// A file as it was at the last look.
#[derive(Debug, Clone, Copy)]
struct Seen {
    size: u64,
    modified: Option<SystemTime>,
    /// Nothing more has to be found out about it.
    is_done: bool,
}

/// What is known about the downloads folder.
#[derive(Debug, Default)]
pub struct Downloads {
    /// Nothing before the first look.
    files: Option<HashMap<PathBuf, Seen>>,
}

impl Downloads {
    /// Looks at the files in `folder`, not at those in folders below. Returns new ones with fonts,
    /// each once. What was there at the first look isn't new.
    pub fn look(&mut self, folder: &Path) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(folder) else {
            return Vec::new();
        };
        let is_first = self.files.is_none();
        let known = self.files.take().unwrap_or_default();
        let mut files = HashMap::new();
        let mut found = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let extension = path.extension().and_then(|ext| ext.to_str());
            if !extension.is_some_and(|ext| EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
            {
                continue;
            }
            let Some(meta) = entry.metadata().ok().filter(|meta| meta.is_file()) else {
                continue;
            };
            let mut now = Seen {
                size: meta.len(),
                modified: meta.modified().ok(),
                is_done: is_first,
            };
            if let Some(before) = known.get(&path)
                && (before.size, before.modified) == (now.size, now.modified)
            {
                now.is_done = before.is_done;
                // A download is complete once nothing changes. Some browsers start with an empty
                // file.
                if !before.is_done && now.size > 0 {
                    // While another program checks the file, it often can't be opened.
                    if let Ok(is_font) = has_fonts(&path) {
                        now.is_done = true;
                        if is_font {
                            found.push(path.clone());
                        }
                    }
                }
            }
            files.insert(path, now);
        }
        self.files = Some(files);
        found.sort();
        found
    }
}
