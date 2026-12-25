use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use walkdir::WalkDir;
use zip::ZipArchive;

use crate::config::FamilyManifest;
use crate::error::{Result, YafaError};
use crate::metadata::parse_font_bytes;
use crate::model::{FontFormat, LicenseKind, ParsedFontMetadata, StyleDedupeKey};
use crate::paths::YafaPaths;

/// Maximum uncompressed size allowed for a single font/license entry read from a ZIP (64 MiB).
const MAX_ZIP_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

/// How to handle a filename collision in `library/<family-slug>/` with different SHA-256 content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollisionPolicy {
    /// Leave the existing file untouched, record a `FamilyCollision`, and keep inbox input.
    #[default]
    Prompt,
    /// Replace the existing file with the incoming file.
    Overwrite,
    /// Leave the existing file untouched without recording a collision prompt.
    Skip,
}

/// Non-fatal informational or warning notice produced during ingestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestNotice {
    WebfontSkipped {
        path: String,
    },
    CorruptFontSkipped {
        path: String,
        reason: String,
    },
    DualFormatDeduped {
        family_slug: String,
        kept: String,
        skipped: String,
    },
    UnsafeArchivePathSkipped {
        path: String,
    },
}

/// Describes a family filename collision between an incoming file and an existing library file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyCollision {
    pub family_slug: String,
    pub incoming_source: PathBuf,
    pub target_path: PathBuf,
    pub incoming_sha256: String,
    pub existing_sha256: String,
}

/// Summary returned by [`ingest_path`].
#[derive(Debug, Default, Clone)]
pub struct IngestReport {
    pub installed_files: Vec<PathBuf>,
    pub installed_sha256: HashSet<String>,
    pub touched_families: BTreeSet<String>,
    pub duplicates_skipped: usize,
    pub collisions: Vec<FamilyCollision>,
    pub notices: Vec<IngestNotice>,
}

struct CandidateFont {
    display_path: String,
    filename: String,
    bytes: Vec<u8>,
    sha256: String,
    metadata: ParsedFontMetadata,
    dedupe_key: StyleDedupeKey,
}

struct CandidateLicense {
    filename: String,
    bytes: Vec<u8>,
    license_kind: LicenseKind,
}

/// Ingests a `.zip` archive, font file (`.ttf`/`.otf`/`.ttc`), or directory into
/// `YafaFonts/library/<family-slug>/`.
pub fn ingest_path(
    source: &Path,
    paths: &YafaPaths,
    known_sha256: &HashSet<String>,
    policy: CollisionPolicy,
    source_label: Option<&str>,
) -> Result<IngestReport> {
    ingest_path_with_origin(source, paths, known_sha256, policy, source_label, None)
}

/// Like [`ingest_path`], while also recording a direct `source_url` (e.g. font specimen page)
/// into `family.toml`.
pub fn ingest_path_with_origin(
    source: &Path,
    paths: &YafaPaths,
    known_sha256: &HashSet<String>,
    policy: CollisionPolicy,
    source_label: Option<&str>,
    source_url: Option<&str>,
) -> Result<IngestReport> {
    let mut report = IngestReport::default();
    let mut fonts: Vec<CandidateFont> = Vec::new();
    let mut licenses: Vec<CandidateLicense> = Vec::new();

    if source.is_file() {
        let name = source
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if is_junk_path(Path::new(&name)) {
            return Ok(report);
        }

        let ext = path_extension(source);
        if ext == "zip" {
            collect_from_zip(source, &mut fonts, &mut licenses, &mut report)?;
        } else if FontFormat::is_webfont_extension(&ext) {
            report.notices.push(IngestNotice::WebfontSkipped {
                path: source.display().to_string(),
            });
            return Ok(report);
        } else if FontFormat::is_supported_font_extension(&ext) {
            let bytes = fs::read(source).map_err(|e| YafaError::io(source, e))?;
            add_font_candidate(&name, &name, bytes, &mut fonts, &mut report);
        }
    } else if source.is_dir() {
        collect_from_dir(source, &mut fonts, &mut licenses, &mut report)?;
    }

    if fonts.is_empty() {
        return Ok(report);
    }

    // 1. In-batch exact SHA-256 deduplication.
    let mut batch_seen_hashes = HashSet::new();
    let mut unique_fonts = Vec::with_capacity(fonts.len());
    for candidate in fonts {
        if batch_seen_hashes.insert(candidate.sha256.clone()) {
            unique_fonts.push(candidate);
        } else {
            report.duplicates_skipped += 1;
        }
    }

    // 2. Smart dual-format deduplication (.ttf for variable, .otf for static).
    let deduped_fonts = dedupe_dual_formats(unique_fonts, &mut report.notices);

    // 3. Group surviving candidates by canonical family slug.
    let mut by_family: BTreeMap<String, Vec<CandidateFont>> = BTreeMap::new();
    for candidate in deduped_fonts {
        by_family
            .entry(candidate.dedupe_key.family_slug.clone())
            .or_default()
            .push(candidate);
    }

    // Choose primary license file (if archive/directory contained one).
    let best_license = select_best_license(&licenses);

    // 4. File each family cleanly into `library/<family-slug>/`.
    for (slug, candidates) in by_family {
        let family_dir = paths.family_dir(&slug);
        fs::create_dir_all(&family_dir).map_err(|e| YafaError::io(&family_dir, e))?;

        let mut family_hashes = collect_existing_dir_hashes(&family_dir)?;
        let mut family_installed_any = false;
        let first_meta = candidates[0].metadata.clone();

        for candidate in candidates {
            if known_sha256.contains(&candidate.sha256) || family_hashes.contains(&candidate.sha256)
            {
                report.duplicates_skipped += 1;
                continue;
            }

            let target_path = family_dir.join(&candidate.filename);
            if target_path.exists() {
                let existing_bytes =
                    fs::read(&target_path).map_err(|e| YafaError::io(&target_path, e))?;
                let existing_sha256 = sha256_hex(&existing_bytes);

                if existing_sha256 == candidate.sha256 {
                    report.duplicates_skipped += 1;
                    continue;
                }

                match policy {
                    CollisionPolicy::Prompt => {
                        report.collisions.push(FamilyCollision {
                            family_slug: slug.clone(),
                            incoming_source: source.to_path_buf(),
                            target_path,
                            incoming_sha256: candidate.sha256,
                            existing_sha256,
                        });
                        continue;
                    }
                    CollisionPolicy::Skip => continue,
                    CollisionPolicy::Overwrite => {}
                }
            }

            fs::write(&target_path, &candidate.bytes)
                .map_err(|e| YafaError::io(&target_path, e))?;
            family_hashes.insert(candidate.sha256.clone());
            report.installed_sha256.insert(candidate.sha256);
            report.installed_files.push(target_path);
            report.touched_families.insert(slug.clone());
            family_installed_any = true;
        }

        if family_installed_any {
            // Preserve license file(s) inside `library/<family-slug>/`.
            let mut preserved_license_name: Option<String> = None;
            let mut license_kind = LicenseKind::Unknown;

            if let Some(lic) = best_license {
                let dest = family_dir.join(&lic.filename);
                if !dest.exists() {
                    fs::write(&dest, &lic.bytes).map_err(|e| YafaError::io(&dest, e))?;
                }
                preserved_license_name = Some(lic.filename.clone());
                license_kind = lic.license_kind;
            }

            let manifest_path = paths.family_manifest(&slug);
            let mut manifest = match FamilyManifest::load_optional(&manifest_path)? {
                Some(mut existing) => {
                    existing.merge_from_metadata(
                        &first_meta,
                        source_label,
                        license_kind,
                        preserved_license_name.as_deref(),
                    );
                    existing
                }
                None => FamilyManifest::from_metadata(
                    slug.clone(),
                    &first_meta,
                    source_label.map(str::to_string),
                    license_kind,
                    preserved_license_name,
                ),
            };
            if let Some(url) = source_url
                && !url.trim().is_empty()
            {
                manifest.source_url = Some(url.to_string());
            }
            // Ensure slug matches directory name even if an existing manifest was edited.
            manifest.slug = slug;
            manifest.save(&manifest_path)?;
        }
    }

    Ok(report)
}

/// Returns `true` if a path is OS junk that should be ignored during ingest/scan.
pub fn is_junk_path(path: &Path) -> bool {
    for component in path.components() {
        if let Component::Normal(os) = component {
            let s = os.to_string_lossy();
            let lower = s.to_ascii_lowercase();
            if s == "__MACOSX"
                || s.starts_with("._")
                || lower == ".ds_store"
                || lower == "thumbs.db"
                || lower == "desktop.ini"
                || s.starts_with('.')
            {
                return true;
            }
        }
    }
    false
}

/// Returns `true` if a filename looks like a license document to preserve.
pub fn is_license_filename(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    if lower.starts_with("license") || lower.starts_with("ofl") || lower.starts_with("copying") {
        return true;
    }
    if lower.contains("license") {
        let ext = Path::new(&lower)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        return matches!(ext, "" | "txt" | "md");
    }
    false
}

/// Computes the lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn collect_from_zip(
    zip_path: &Path,
    fonts: &mut Vec<CandidateFont>,
    licenses: &mut Vec<CandidateLicense>,
    report: &mut IngestReport,
) -> Result<()> {
    let file = File::open(zip_path).map_err(|e| YafaError::io(zip_path, e))?;
    let mut archive = ZipArchive::new(file)?;

    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }

        let raw_name = entry.name()?.into_owned();
        let Some(safe_path) = entry.enclosed_name() else {
            report
                .notices
                .push(IngestNotice::UnsafeArchivePathSkipped { path: raw_name });
            continue;
        };

        if is_junk_path(&safe_path) {
            continue;
        }

        let filename = match safe_path.file_name() {
            Some(f) => f.to_string_lossy().into_owned(),
            None => continue,
        };

        let ext = path_extension(&safe_path);
        if FontFormat::is_webfont_extension(&ext) {
            report
                .notices
                .push(IngestNotice::WebfontSkipped { path: raw_name });
            continue;
        }

        if FontFormat::is_supported_font_extension(&ext) {
            let bytes = read_limited(entry, MAX_ZIP_ENTRY_BYTES, &raw_name)?;
            add_font_candidate(&raw_name, &filename, bytes, fonts, report);
        } else if is_license_filename(&filename) {
            let bytes = read_limited(entry, MAX_ZIP_ENTRY_BYTES, &raw_name)?;
            let license_kind = LicenseKind::infer_from_text(&String::from_utf8_lossy(&bytes));
            licenses.push(CandidateLicense {
                filename,
                bytes,
                license_kind,
            });
        }
    }

    Ok(())
}

fn collect_from_dir(
    dir: &Path,
    fonts: &mut Vec<CandidateFont>,
    licenses: &mut Vec<CandidateLicense>,
    report: &mut IngestReport,
) -> Result<()> {
    for entry in WalkDir::new(dir).follow_links(false) {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let rel = path.strip_prefix(dir).unwrap_or(path);
        if is_junk_path(rel) {
            continue;
        }

        let filename = match path.file_name() {
            Some(f) => f.to_string_lossy().into_owned(),
            None => continue,
        };
        let display_path = rel.display().to_string();
        let ext = path_extension(path);

        if FontFormat::is_webfont_extension(&ext) {
            report
                .notices
                .push(IngestNotice::WebfontSkipped { path: display_path });
        } else if FontFormat::is_supported_font_extension(&ext) {
            let bytes = fs::read(path).map_err(|e| YafaError::io(path, e))?;
            add_font_candidate(&display_path, &filename, bytes, fonts, report);
        } else if is_license_filename(&filename) {
            let bytes = fs::read(path).map_err(|e| YafaError::io(path, e))?;
            let license_kind = LicenseKind::infer_from_text(&String::from_utf8_lossy(&bytes));
            licenses.push(CandidateLicense {
                filename,
                bytes,
                license_kind,
            });
        }
    }

    Ok(())
}

fn add_font_candidate(
    display_path: &str,
    filename: &str,
    bytes: Vec<u8>,
    fonts: &mut Vec<CandidateFont>,
    report: &mut IngestReport,
) {
    let faces = match parse_font_bytes(&bytes) {
        Ok(f) => f,
        Err(err) => {
            report.notices.push(IngestNotice::CorruptFontSkipped {
                path: display_path.to_string(),
                reason: err.to_string(),
            });
            return;
        }
    };

    let metadata = faces[0].clone();
    let dedupe_key = metadata.style_dedupe_key();
    let sha256 = sha256_hex(&bytes);

    fonts.push(CandidateFont {
        display_path: display_path.to_string(),
        filename: filename.to_string(),
        bytes,
        sha256,
        metadata,
        dedupe_key,
    });
}

/// Applies the smart dual-format rule when both `.ttf` and `.otf` exist for the exact same style:
/// - Variable font: keep `.ttf`, skip `.otf`
/// - Static font: keep `.otf`, skip `.ttf`
fn dedupe_dual_formats(
    candidates: Vec<CandidateFont>,
    notices: &mut Vec<IngestNotice>,
) -> Vec<CandidateFont> {
    let mut groups: HashMap<StyleDedupeKey, Vec<CandidateFont>> = HashMap::new();
    let mut order: Vec<StyleDedupeKey> = Vec::new();

    for candidate in candidates {
        let key = candidate.dedupe_key.clone();
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(candidate);
    }

    let mut kept = Vec::new();
    for key in order {
        let mut group = groups.remove(&key).unwrap_or_default();
        if group.len() <= 1 {
            kept.extend(group);
            continue;
        }

        let has_ttf = group.iter().any(|c| c.metadata.format == FontFormat::Ttf);
        let has_otf = group.iter().any(|c| c.metadata.format == FontFormat::Otf);

        if !(has_ttf && has_otf) {
            kept.extend(group);
            continue;
        }

        let preferred = if key.is_variable {
            FontFormat::Ttf
        } else {
            FontFormat::Otf
        };

        let mut preferred_items = Vec::new();
        let mut skipped_items = Vec::new();
        for item in group.drain(..) {
            if item.metadata.format == preferred {
                preferred_items.push(item);
            } else {
                skipped_items.push(item);
            }
        }

        if let Some(winner) = preferred_items.first() {
            for loser in skipped_items {
                notices.push(IngestNotice::DualFormatDeduped {
                    family_slug: key.family_slug.clone(),
                    kept: winner.display_path.clone(),
                    skipped: loser.display_path.clone(),
                });
            }
        }
        kept.extend(preferred_items);
    }

    kept
}

fn select_best_license(licenses: &[CandidateLicense]) -> Option<&CandidateLicense> {
    if licenses.is_empty() {
        return None;
    }
    licenses
        .iter()
        .find(|l| l.license_kind != LicenseKind::Unknown)
        .or_else(|| licenses.first())
}

fn collect_existing_dir_hashes(family_dir: &Path) -> Result<HashSet<String>> {
    let mut hashes = HashSet::new();
    if !family_dir.exists() {
        return Ok(hashes);
    }
    for entry in fs::read_dir(family_dir).map_err(|e| YafaError::io(family_dir, e))? {
        let entry = entry.map_err(|e| YafaError::io(family_dir, e))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if FontFormat::is_supported_font_extension(&path_extension(&path))
            && let Ok(bytes) = fs::read(&path)
        {
            hashes.insert(sha256_hex(&bytes));
        }
    }
    Ok(hashes)
}

fn read_limited<R: Read>(mut reader: R, limit: u64, name: &str) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    reader
        .by_ref()
        .take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| YafaError::io(name, e))?;
    if buf.len() as u64 > limit {
        return Err(YafaError::invalid_font(format!(
            "archive entry '{name}' exceeds max allowed size"
        )));
    }
    Ok(buf)
}

fn path_extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}
