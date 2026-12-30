//! Unpacks `.tar.xz` font archives. They are far smaller than the matching `.zip`: the
//! JetBrains Mono Nerd Font takes 7 MB instead of 134 MB.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufReader, Cursor, Read};
use std::path::{Component, Path, PathBuf};

use lzma_rust2::XzReader;
use yafa_core::{
    FontFormat, FontStyle, NerdFontVariant, is_windows_reserved_name, parse_font_bytes,
};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::error::{Result, SourceError};

/// First bytes of every `.xz` file.
pub(crate) const XZ_MAGIC: &[u8] = &[0xFD, b'7', b'z', b'X', b'Z', 0x00];

/// Largest single font accepted, matching the limit for ZIP archives.
const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

/// Largest unpacked size accepted for a whole archive. The biggest Nerd Font needs about 2 GB.
const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Maximum number of files extracted from a single archive to prevent inode exhaustion.
const MAX_EXTRACTED_ENTRIES: usize = 4096;
/// Families have fewer, and reading all fonts of a big collection would take too long.
const MAX_COMPARED_FONTS: usize = 200;

/// Reader wrapper that errors once total bytes read exceed `limit`, stopping decompression bombs
/// even when individual tar entries are skipped.
struct LimitedReader<R> {
    inner: R,
    remaining: u64,
}

impl<R: Read> LimitedReader<R> {
    fn new(inner: R, limit: u64) -> Self {
        Self {
            inner,
            remaining: limit,
        }
    }
}

impl<R: Read> Read for LimitedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let max = (buf.len() as u64).min(self.remaining.saturating_add(1)) as usize;
        let n = self.inner.read(&mut buf[..max])?;
        if n as u64 > self.remaining {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "archive decompressed stream exceeds size limit",
            ));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}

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

/// The font in a `.zip` that shows best what its family looks like: rather a regular than a bold,
/// italic or narrow one.
pub(crate) fn plainest_font_in_zip(archive: &[u8]) -> Result<Vec<u8>> {
    let damaged = |e: ZipError| SourceError::Parse(format!("the archive is damaged: {e}"));
    let mut zip = ZipArchive::new(Cursor::new(archive)).map_err(damaged)?;
    let mut best: Option<((bool, u32, u16), Vec<u8>)> = None;
    let mut fonts = 0;
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(damaged)?;
        let is_font = entry.name().is_ok_and(|name| {
            let extension = Path::new(&*name).extension().and_then(|ext| ext.to_str());
            extension.is_some_and(FontFormat::is_supported_font_extension)
        });
        if !is_font || entry.size() > MAX_ENTRY_BYTES {
            continue;
        }
        fonts += 1;
        if fonts > MAX_COMPARED_FONTS {
            break;
        }
        // The size above is only what the archive claims.
        let mut bytes = Vec::new();
        let read = entry.take(MAX_ENTRY_BYTES).read_to_end(&mut bytes);
        // Archives from a Mac have files that only look like fonts.
        let Some(font) = read
            .ok()
            .and_then(|_| parse_font_bytes(&bytes).ok())
            .and_then(|faces| faces.into_iter().next())
        else {
            continue;
        };
        let place = (
            font.style != FontStyle::Normal,
            (font.width - 100.0).abs() as u32,
            font.weight.abs_diff(400),
        );
        if best.as_ref().is_none_or(|(best, _)| place < *best) {
            best = Some((place, bytes));
        }
    }
    best.map(|(_, bytes)| bytes)
        .ok_or_else(|| SourceError::Parse("the download contained no desktop fonts".into()))
}

/// Returns the number of fonts unpacked.
fn unpack_tar_xz(archive: &Path, dest: &Path, wanted: impl Fn(&str) -> bool) -> Result<usize> {
    let damaged = |e: io::Error| SourceError::Parse(format!("the archive is damaged: {e}"));

    let file = File::open(archive).map_err(|e| SourceError::io(archive, e))?;
    let xz = XzReader::new(BufReader::new(file), true);
    let mut tar = tar::Archive::new(LimitedReader::new(xz, MAX_TOTAL_BYTES));
    let mut fonts = 0usize;
    let mut extracted = 0usize;
    let mut total = 0u64;

    for entry in tar.entries().map_err(damaged)? {
        let entry = entry.map_err(damaged)?;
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
        extracted += 1;
        if extracted > MAX_EXTRACTED_ENTRIES {
            return Err(SourceError::Parse(
                "the archive contains too many files to unpack".into(),
            ));
        }
        total = total.saturating_add(entry.size());
        if total > MAX_TOTAL_BYTES {
            return Err(SourceError::Parse(
                "the archive is too large to unpack".into(),
            ));
        }

        let target = dest.join(&relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| SourceError::io(parent, e))?;
        }
        let mut out = File::create(&target).map_err(|e| SourceError::io(&target, e))?;
        let written = io::copy(&mut entry.take(MAX_ENTRY_BYTES + 1), &mut out).map_err(damaged)?;
        if written > MAX_ENTRY_BYTES {
            drop(out);
            let _ = fs::remove_file(&target);
            return Err(SourceError::Parse(
                "an archive entry exceeded the size limit".into(),
            ));
        }
        fonts += usize::from(is_font);
    }
    Ok(fonts)
}

/// Path below the destination folder, or `None` if the entry tries to leave it or uses a
/// reserved Windows device name.
fn safe_relative_path(path: &Path) -> Option<PathBuf> {
    let mut safe = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                let cleaned = part
                    .to_string_lossy()
                    .replace([':', '\\', '/', '*', '?', '"', '<', '>', '|'], "_");
                let trimmed = cleaned.trim_end_matches(['.', ' ']);
                if trimmed.is_empty() || is_windows_reserved_name(trimmed) {
                    return None;
                }
                safe.push(trimmed);
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!safe.as_os_str().is_empty()).then_some(safe)
}
