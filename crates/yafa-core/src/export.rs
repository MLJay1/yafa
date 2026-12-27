//! Collection bundle export to a portable ZIP archive.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::config::{FamilyManifest, YafaState};
use crate::error::{Result, YafaError};
use crate::ingest::{is_junk_path, is_license_filename};
use crate::model::{FontFormat, slugify_family};
use crate::paths::YafaPaths;

static EXPORT_TMP_NONCE: AtomicU64 = AtomicU64::new(0);

/// Summary returned by [`export_collection_zip`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportReport {
    pub families_exported: usize,
    pub files_exported: usize,
    pub missing_families: Vec<String>,
}

struct ExportedFamilyInfo {
    slug: String,
    name: String,
    foundry: Option<String>,
    license: Option<String>,
    source_url: Option<String>,
    file_count: usize,
}

/// Exports the collection `collection_name` of `state`, see [`export_families_zip`].
pub fn export_collection_zip(
    collection_name: &str,
    state: &YafaState,
    paths: &YafaPaths,
    output_zip: &Path,
) -> Result<ExportReport> {
    let Some(family_slugs) = state.collections.get(collection_name) else {
        return Err(YafaError::Config(format!(
            "collection '{collection_name}' not found"
        )));
    };
    export_families_zip(collection_name, family_slugs, paths, output_zip)
}

/// Exports installed families into a portable `.zip` bundle called `title`.
///
/// The archive is written atomically via a temporary sibling file and renamed onto
/// `output_zip`. Each installed family's supported font files and preserved license files
/// are written under `<title-slug>/<family-slug>/<filename>`, accompanied by a
/// `<title-slug>/README.txt` manifest summarizing the bundle and noting any families
/// that were not installed locally.
pub fn export_families_zip(
    title: &str,
    family_slugs: &BTreeSet<String>,
    paths: &YafaPaths,
    output_zip: &Path,
) -> Result<ExportReport> {
    let root_slug = slugify_family(title);

    let parent = output_zip
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| YafaError::io(parent, e))?;

    let filename = output_zip
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "collection.zip".to_string());
    let nonce = EXPORT_TMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{filename}.tmp-{}-{nonce}", std::process::id()));

    let result = write_families_zip(&tmp_path, title, &root_slug, family_slugs, paths)
        .and_then(|report| replace_file(&tmp_path, output_zip).map(|()| report));

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }

    result
}

fn write_families_zip(
    tmp_path: &Path,
    title: &str,
    root_slug: &str,
    family_slugs: &BTreeSet<String>,
    paths: &YafaPaths,
) -> Result<ExportReport> {
    let file = File::create(tmp_path).map_err(|e| YafaError::io(tmp_path, e))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let mut report = ExportReport::default();
    let mut exported_infos = Vec::new();

    for slug in family_slugs {
        if !is_safe_slug(slug) {
            return Err(YafaError::Config(format!(
                "invalid family slug '{slug}' in export request"
            )));
        }
        let family_dir = paths.family_dir(slug);
        if !family_dir.is_dir() {
            report.missing_families.push(slug.clone());
            continue;
        }

        let files = collect_family_export_files(&family_dir)?;
        if files.is_empty() {
            report.missing_families.push(slug.clone());
            continue;
        }

        let mut family_files_written = 0usize;
        for (entry_name, file_path) in files {
            let bytes = fs::read(&file_path).map_err(|e| YafaError::io(&file_path, e))?;
            let zip_entry = format!("{root_slug}/{slug}/{entry_name}");
            zip.start_file(zip_entry, options)?;
            zip.write_all(&bytes)
                .map_err(|e| YafaError::io(tmp_path, e))?;
            family_files_written += 1;
        }

        report.families_exported += 1;
        report.files_exported += family_files_written;

        let manifest = FamilyManifest::load_optional(&paths.family_manifest(slug))
            .ok()
            .flatten();
        let (name, foundry, license, source_url) = match manifest {
            Some(m) => (
                m.name,
                m.foundry,
                Some(m.license.as_str().to_string()),
                m.source_url,
            ),
            None => (slug.clone(), None, None, None),
        };
        exported_infos.push(ExportedFamilyInfo {
            slug: slug.clone(),
            name,
            foundry,
            license,
            source_url,
            file_count: family_files_written,
        });
    }

    let readme = build_readme(title, &exported_infos, &report.missing_families);
    zip.start_file(format!("{root_slug}/README.txt"), options)?;
    zip.write_all(readme.as_bytes())
        .map_err(|e| YafaError::io(tmp_path, e))?;

    let mut finished = zip.finish()?;
    finished
        .flush()
        .and_then(|()| finished.sync_all())
        .map_err(|e| YafaError::io(tmp_path, e))?;

    Ok(report)
}

/// Returns `(filename, path)` pairs for all supported font files and preserved license files
/// in `family_dir`, sorted by filename. Returns an empty `Vec` if `family_dir` contains no
/// supported font files.
fn collect_family_export_files(family_dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut entries = Vec::new();
    let mut has_font = false;

    for entry in fs::read_dir(family_dir).map_err(|e| YafaError::io(family_dir, e))? {
        let entry = entry.map_err(|e| YafaError::io(family_dir, e))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name() else {
            continue;
        };
        if is_junk_path(Path::new(file_name)) {
            continue;
        }
        let filename = file_name.to_string_lossy().into_owned();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        let is_font = FontFormat::is_supported_font_extension(&ext);
        if is_font {
            has_font = true;
            entries.push((filename, path));
        } else if is_license_filename(&filename) {
            entries.push((filename, path));
        }
    }

    if !has_font {
        return Ok(Vec::new());
    }

    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(entries)
}

fn build_readme(title: &str, exported: &[ExportedFamilyInfo], missing: &[String]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Collection: {title}");
    let _ = writeln!(out, "Exported families: {}", exported.len());
    let _ = writeln!(out);

    if exported.is_empty() {
        let _ = writeln!(out, "No locally installed families were exported.");
    } else {
        let _ = writeln!(out, "Included families:");
        for info in exported {
            let _ = writeln!(
                out,
                "- {} ({}/, {} file(s))",
                info.name, info.slug, info.file_count
            );
            if let Some(foundry) = &info.foundry {
                let _ = writeln!(out, "  Foundry: {foundry}");
            }
            if let Some(license) = &info.license {
                let _ = writeln!(out, "  License: {license}");
            }
            if let Some(source_url) = &info.source_url {
                let _ = writeln!(out, "  Source: {source_url}");
            }
        }
    }

    if !missing.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "Missing families (not installed locally):");
        for slug in missing {
            let _ = writeln!(out, "- {slug}");
        }
    }

    out
}

fn is_safe_slug(slug: &str) -> bool {
    if slug.is_empty() || slug.contains('/') || slug.contains('\\') {
        return false;
    }
    let mut components = Path::new(slug).components();
    matches!(components.next(), Some(std::path::Component::Normal(_)))
        && components.next().is_none()
}

fn replace_file(tmp_path: &Path, target: &Path) -> Result<()> {
    match fs::rename(tmp_path, target) {
        Ok(()) => Ok(()),
        Err(first_err) if target.exists() => {
            if fs::remove_file(target).is_ok() {
                fs::rename(tmp_path, target).map_err(|e| YafaError::io(target, e))
            } else {
                Err(YafaError::io(target, first_err))
            }
        }
        Err(err) => Err(YafaError::io(target, err)),
    }
}
