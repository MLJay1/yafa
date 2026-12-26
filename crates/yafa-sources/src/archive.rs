//! Unpacks `.tar.xz` font archives. They are far smaller than the matching `.zip`: the
//! JetBrains Mono Nerd Font takes 7 MB instead of 134 MB.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};

use lzma_rust2::XzReader;
use yafa_core::{FontFormat, NerdFontVariant};

use crate::error::{Result, SourceError};

/// First bytes of every `.xz` file.
pub(crate) const XZ_MAGIC: &[u8] = &[0xFD, b'7', b'z', b'X', b'Z', 0x00];

/// Largest single font accepted, matching the limit for ZIP archives.
const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

/// Largest unpacked size accepted for a whole archive. The biggest Nerd Font needs about 2 GB.
const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Unpacks the fonts and accompanying texts of a Nerd Fonts archive into `dest`, leaving out the
/// Mono and Propo builds unless `extras` asks for them.
pub fn unpack_nerd_fonts(
    archive: &Path,
    dest: &Path,
    extras: &BTreeSet<NerdFontVariant>,
) -> Result<()> {
    let wanted = |filename: &str| {
        nerd_font_variant(filename).is_none_or(|variant| extras.contains(&variant))
    };
    if unpack_tar_xz(archive, dest, wanted)? == 0 {
        // The archive holds only builds that would be left out, so take what there is.
        unpack_tar_xz(archive, dest, |_| true)?;
    }
    Ok(())
}

/// Which optional build a Nerd Fonts file belongs to; `None` for the standard build.
pub fn nerd_font_variant(filename: &str) -> Option<NerdFontVariant> {
    if filename.contains("NerdFontMono") {
        Some(NerdFontVariant::Mono)
    } else if filename.contains("NerdFontPropo") {
        Some(NerdFontVariant::Propo)
    } else {
        None
    }
}

/// Returns the number of fonts unpacked.
fn unpack_tar_xz(archive: &Path, dest: &Path, wanted: impl Fn(&str) -> bool) -> Result<usize> {
    let damaged = |e: io::Error| SourceError::Parse(format!("the archive is damaged: {e}"));

    let file = File::open(archive).map_err(|e| SourceError::io(archive, e))?;
    let mut tar = tar::Archive::new(XzReader::new(BufReader::new(file), true));
    let mut fonts = 0;
    let mut total = 0u64;

    for entry in tar.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let Some(relative) = entry.path().ok().and_then(|path| safe_relative_path(&path)) else {
            continue;
        };
        let filename = relative
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extension = relative
            .extension()
            .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let is_font = FontFormat::is_supported_font_extension(&extension);
        let is_text = matches!(extension.as_str(), "" | "txt" | "md");
        if !(is_font && wanted(&filename) || is_text) || entry.size() > MAX_ENTRY_BYTES {
            continue;
        }
        total += entry.size();
        if total > MAX_TOTAL_BYTES {
            return Err(SourceError::Parse(
                "the archive is too large to unpack".into(),
            ));
        }

        let target = dest.join(&relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| SourceError::io(parent, e))?;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(damaged)?;
        fs::write(&target, bytes).map_err(|e| SourceError::io(&target, e))?;
        fonts += usize::from(is_font);
    }
    Ok(fonts)
}

/// Path below the destination folder, or `None` if the entry tries to leave it.
fn safe_relative_path(path: &Path) -> Option<PathBuf> {
    let mut safe = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                safe.push(part.to_string_lossy().replace([':', '\\', '/'], "_"));
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!safe.as_os_str().is_empty()).then_some(safe)
}
