use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use walkdir::WalkDir;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::builds::FontBuild;
use crate::config::FamilyManifest;
use crate::error::{Result, YafaError};
use crate::fsutil::{is_windows_reserved_name, write_atomic, write_atomic_after};
use crate::metadata::parse_font_bytes;
use crate::model::{FontFormat, FormatPreference, LicenseKind, ParsedFontMetadata, StyleDedupeKey};
use crate::paths::YafaPaths;

/// Maximum uncompressed size allowed for a single font entry read from a ZIP (64 MiB).
const MAX_ZIP_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum total uncompressed bytes read from a single ZIP archive (512 MiB).
const MAX_ZIP_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// More entries than any font archive has. Going through millions of them would take forever.
const MAX_ZIP_ENTRIES: usize = 20_000;
/// Maximum size allowed for a license text file read from a ZIP or directory (1 MiB).
const MAX_LICENSE_BYTES: u64 = 1024 * 1024;

/// How to handle a filename collision in `library/<family-slug>/` with different SHA-256 content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollisionPolicy {
    /// Leave the existing file untouched, record a `FamilyCollision`, and keep inbox input.
    #[default]
    Prompt,
    /// Replace the existing file with the incoming file. Needs [`IngestOptions::discard`].
    Overwrite,
    /// Leave the existing file untouched without recording a collision prompt.
    Skip,
    /// Keep the existing file and save the incoming file alongside it with a numeric suffix.
    KeepBoth,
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
    /// An archive entry or file could not be read (encrypted, damaged, too large, locked).
    UnreadableSkipped {
        path: String,
        reason: String,
    },
    /// A font was valid but could not be stored in the library.
    WriteFailed {
        path: String,
        reason: String,
    },
    /// `family.toml` could not be read, so it was left untouched.
    ManifestUnreadable {
        family_slug: String,
        reason: String,
    },
}

/// SHA-256 digest of known library fonts and where a copy is expected on disk.
///
/// The index can be stale, so ingestion re-checks the file before treating a font as a duplicate.
pub type KnownFonts = HashMap<String, Vec<PathBuf>>;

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
    pub installed_hashes: KnownFonts,
    pub touched_families: BTreeSet<String>,
    pub duplicates_skipped: usize,
    /// Families that already hold an identical copy of a skipped file.
    pub duplicate_families: BTreeSet<String>,
    pub collisions: Vec<FamilyCollision>,
    pub notices: Vec<IngestNotice>,
    /// Source files that are now safely in the library (imported, saved license, or verified
    /// duplicate), as paths relative to the source.
    pub consumed: Vec<String>,
    /// Source files that are *not* in the library. Deleting the source would lose them.
    pub leftovers: Vec<String>,
}

impl IngestReport {
    /// First reason why a font could not be stored, if any.
    pub fn write_failure(&self) -> Option<&str> {
        self.notices.iter().find_map(|n| match n {
            IngestNotice::WriteFailed { reason, .. } => Some(reason.as_str()),
            _ => None,
        })
    }
}

/// Everything found in an ingest source before filing it into the library.
#[derive(Default)]
struct Collected {
    fonts: Vec<CandidateFont>,
    licenses: Vec<CandidateLicense>,
    /// Every file seen except OS junk, as paths relative to the source.
    files: Vec<String>,
}

/// Font data, kept in memory only when it can't be read again cheaply. A single download can
/// unpack to several hundred megabytes.
enum FontData {
    Memory(Vec<u8>),
    File(PathBuf),
    Woff2File(PathBuf),
    ZipEntry { archive: PathBuf, index: usize },
    Woff2ZipEntry { archive: PathBuf, index: usize },
}

impl FontData {
    fn load(
        &self,
        display_path: &str,
        zip_cache: &mut Option<(PathBuf, ZipArchive<File>)>,
    ) -> Result<Cow<'_, [u8]>> {
        match self {
            Self::Memory(bytes) => Ok(Cow::Borrowed(bytes)),
            Self::File(path) => fs::read(path)
                .map(Cow::Owned)
                .map_err(|e| YafaError::io(path, e)),
            Self::Woff2File(path) => {
                let raw = fs::read(path).map_err(|e| YafaError::io(path, e))?;
                let out = wuff::decompress_woff2(&raw).map_err(|e| {
                    YafaError::invalid_font(format!("WOFF2 decompression failed: {e}"))
                })?;
                Ok(Cow::Owned(out))
            }
            Self::ZipEntry { archive, index } => {
                let zip = cached_zip(zip_cache, archive)?;
                let entry = zip.by_index(*index)?;
                let bytes = read_limited(entry, MAX_ZIP_ENTRY_BYTES, display_path)?;
                Ok(Cow::Owned(bytes))
            }
            Self::Woff2ZipEntry { archive, index } => {
                let zip = cached_zip(zip_cache, archive)?;
                let entry = zip.by_index(*index)?;
                let raw = read_limited(entry, MAX_ZIP_ENTRY_BYTES, display_path)?;
                let out = wuff::decompress_woff2(&raw).map_err(|e| {
                    YafaError::invalid_font(format!("WOFF2 decompression failed: {e}"))
                })?;
                Ok(Cow::Owned(out))
            }
        }
    }
}

fn cached_zip<'a>(
    cache: &'a mut Option<(PathBuf, ZipArchive<File>)>,
    archive: &Path,
) -> Result<&'a mut ZipArchive<File>> {
    let needs_open = cache
        .as_ref()
        .is_none_or(|(opened_path, _)| opened_path != archive);
    if needs_open {
        let file = File::open(archive).map_err(|e| YafaError::io(archive, e))?;
        let zip = ZipArchive::new(file)?;
        *cache = Some((archive.to_path_buf(), zip));
    }
    Ok(&mut cache.as_mut().expect("zip just opened").1)
}

struct CandidateFont {
    display_path: String,
    filename: String,
    data: FontData,
    sha256: String,
    metadata: ParsedFontMetadata,
    dedupe_key: StyleDedupeKey,
    /// Multi-face font collections (`.ttc`) hold multiple styles and must not be dropped in
    /// favor of a single-style file during dual-format deduplication.
    is_collection: bool,
}

struct CandidateLicense {
    display_path: String,
    filename: String,
    bytes: Vec<u8>,
    license_kind: LicenseKind,
    /// See [`is_readme_filename`].
    is_readme: bool,
}

impl CandidateLicense {
    /// Whether a font lies in the same folder or below. Some downloads have a folder just for the
    /// license, which then stands for the one it is in.
    fn is_near(&self, font: &CandidateFont) -> bool {
        const OWN_FOLDERS: [&str; 7] = [
            "license",
            "licenses",
            "licence",
            "licences",
            "doc",
            "docs",
            "documentation",
        ];
        let place = self.display_path.replace('\\', "/");
        let mut folders: Vec<&str> = place.split('/').collect();
        folders.pop();
        if folders
            .last()
            .is_some_and(|name| OWN_FOLDERS.contains(&name.to_ascii_lowercase().as_str()))
        {
            folders.pop();
        }
        let font = font.display_path.replace('\\', "/");
        let font: Vec<&str> = font.split('/').collect();
        font.len() > folders.len() && font.starts_with(&folders)
    }

    /// Whether all fonts near it have names that start with the same word. In a folder with fonts
    /// from everywhere, nobody knows which one a readme is about.
    fn is_about_one_font(&self, fonts: &[CandidateFont]) -> bool {
        let near = fonts.iter().filter(|font| self.is_near(font));
        let mut names = near.map(|font| font.dedupe_key.family_slug.split('-').next());
        let first = names.next();
        names.all(|name| Some(name) == first)
    }
}

/// Files everything from one download as a single library family.
#[derive(Debug, Clone, Copy)]
pub struct InstallFamily<'a> {
    pub slug: &'a str,
    pub name: &'a str,
}

/// Puts a file out of the way so that it can be brought back, e.g. in the recycle bin.
pub type Discard<'a> = dyn Fn(&Path) -> std::result::Result<(), String> + 'a;

/// How [`ingest_with_options`] files the fonts it finds.
#[derive(Clone, Copy, Default)]
pub struct IngestOptions<'a> {
    pub policy: CollisionPolicy,
    /// Receives the files that others replace. Without it, nothing is ever replaced.
    pub discard: Option<&'a Discard<'a>>,
    /// Recorded as `source` in `family.toml`.
    pub source_label: Option<&'a str>,
    /// Recorded as `source_url` in `family.toml`, e.g. the font's page at its provider.
    pub source_url: Option<&'a str>,
    /// Without it, fonts are grouped by the family name stored inside each file.
    pub family: Option<InstallFamily<'a>>,
    /// See [`FontBuild::family`]. Fonts of other families are left out.
    pub only_families: Option<&'a BTreeSet<String>>,
    /// Keep only the preferred build where variable and static files cover the same styles.
    pub format_preference: Option<FormatPreference>,
    /// Used when neither a license file nor the font itself names a license.
    pub fallback_license: LicenseKind,
    /// When `true`, `.woff2` inputs are decompressed to `.ttf`/`.otf` during import.
    pub convert_woff2: bool,
}

/// Ingests a `.zip` archive, font file (`.ttf`/`.otf`/`.ttc`), or directory into
/// `YafaFonts/library/<family-slug>/`.
pub fn ingest_path(
    source: &Path,
    paths: &YafaPaths,
    known_fonts: &KnownFonts,
    policy: CollisionPolicy,
    source_label: Option<&str>,
) -> Result<IngestReport> {
    ingest_with_options(
        source,
        paths,
        known_fonts,
        &IngestOptions {
            policy,
            source_label,
            ..Default::default()
        },
    )
}

/// Like [`ingest_path`], with full control over grouping, format and recorded origin.
pub fn ingest_with_options(
    source: &Path,
    paths: &YafaPaths,
    known_fonts: &KnownFonts,
    options: &IngestOptions<'_>,
) -> Result<IngestReport> {
    let IngestOptions {
        policy,
        source_label,
        source_url,
        convert_woff2,
        ..
    } = *options;
    let mut report = IngestReport::default();
    let mut found = Collected::default();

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
            collect_from_zip(source, convert_woff2, &mut found, &mut report)?;
        } else {
            found.files.push(name.clone());
            if ext == "woff2" && convert_woff2 {
                let bytes = fs::read(source).map_err(|e| YafaError::io(source, e))?;
                add_woff2_candidate(
                    &name,
                    &name,
                    &bytes,
                    Some(FontData::Woff2File(source.to_path_buf())),
                    &mut found.fonts,
                    &mut report,
                );
            } else if FontFormat::is_webfont_extension(&ext) {
                report.notices.push(IngestNotice::WebfontSkipped {
                    path: source.display().to_string(),
                });
            } else if FontFormat::is_supported_font_extension(&ext) {
                let bytes = fs::read(source).map_err(|e| YafaError::io(source, e))?;
                add_font_candidate(
                    &name,
                    &name,
                    bytes,
                    Some(FontData::File(source.to_path_buf())),
                    &mut found.fonts,
                    &mut report,
                );
            }
        }
    } else if source.is_dir() {
        collect_from_dir(source, convert_woff2, &mut found, &mut report);
    }

    let Collected {
        mut fonts,
        mut licenses,
        files,
    } = found;
    let hash_by_path: HashMap<String, String> = fonts
        .iter()
        .map(|f| (f.display_path.clone(), f.sha256.clone()))
        .collect();
    let mut stored_hashes: HashSet<String> = HashSet::new();
    let mut stored_licenses: HashSet<String> = HashSet::new();

    if let Some(wanted) = options.only_families {
        fonts.retain(|font| wanted.contains(FontBuild::of(&font.metadata).family()));
    }
    if options.family.is_some() {
        drop_web_builds(&mut fonts);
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
    let mut deduped_fonts = dedupe_dual_formats(unique_fonts, &mut report.notices);
    if let Some(preference) = options.format_preference {
        keep_preferred_builds(&mut deduped_fonts, preference);
    }

    // What comes from a catalog has a license from there. Its readme is about other things.
    licenses.retain(|text| !text.is_readme || options.family.is_none());
    let is_one_download = options.family.is_some() || source.is_file();
    if !is_one_download {
        licenses.retain(|text| !text.is_readme || text.is_about_one_font(&deduped_fonts));
    }

    // 3. Group surviving candidates by family.
    let mut by_family: BTreeMap<String, Vec<CandidateFont>> = BTreeMap::new();
    for candidate in deduped_fonts {
        let slug = match &options.family {
            Some(family) => family.slug.to_string(),
            None => candidate.dedupe_key.family_slug.clone(),
        };
        by_family.entry(slug).or_default().push(candidate);
    }

    // 4. File each family cleanly into `library/<family-slug>/`.
    let mut zip_cache: Option<(PathBuf, ZipArchive<File>)> = None;
    for (slug, candidates) in by_family {
        let family_dir = paths.family_dir(&slug);
        let (mut family_hashes, existing_by_name) = collect_existing_dir_hashes(&family_dir);
        let mut family_installed_any = false;
        let first_meta = candidates[0].metadata.clone();
        let best_license = select_best_license(&licenses, &candidates, is_one_download);

        // Filter out exact duplicates before checking collisions or writing files.
        let mut pending = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            let existing_family = if family_hashes.contains(&candidate.sha256) {
                Some(slug.clone())
            } else {
                verified_copy(known_fonts, &candidate.sha256).map(family_of)
            };
            if let Some(family) = existing_family {
                report.duplicates_skipped += 1;
                report.duplicate_families.insert(family);
                stored_hashes.insert(candidate.sha256);
                continue;
            }
            pending.push(candidate);
        }

        // Under `Prompt`, pre-check all incoming files against existing library files before
        // mutating `family_dir` so a late collision or read failure never leaves partial writes.
        if policy == CollisionPolicy::Prompt {
            let mut prompt_collisions = Vec::new();
            let mut precheck_failed = false;
            let mut seen_target_names = HashSet::new();
            for candidate in &pending {
                let lower = candidate.filename.to_ascii_lowercase();
                if !seen_target_names.insert(lower.clone()) {
                    // Intra-batch duplicate filename is disambiguated on write rather than
                    // triggering a spurious self-collision.
                    continue;
                }
                let target_path = family_dir.join(&candidate.filename);
                if target_path.exists() {
                    let existing_sha = existing_by_name
                        .get(&lower)
                        .cloned()
                        .map(Ok)
                        .unwrap_or_else(|| fs::read(&target_path).map(|b| sha256_hex(&b)));
                    match existing_sha {
                        Ok(existing_sha256) => prompt_collisions.push(FamilyCollision {
                            family_slug: slug.clone(),
                            incoming_source: source.to_path_buf(),
                            target_path,
                            incoming_sha256: candidate.sha256.clone(),
                            existing_sha256,
                        }),
                        Err(err) => {
                            precheck_failed = true;
                            report.notices.push(IngestNotice::WriteFailed {
                                path: candidate.display_path.clone(),
                                reason: YafaError::io(&target_path, err).to_string(),
                            });
                        }
                    }
                }
            }
            if !prompt_collisions.is_empty() || precheck_failed {
                report.collisions.extend(prompt_collisions);
                continue;
            }
        }

        let mut written_targets: HashSet<String> = HashSet::new();
        for candidate in pending {
            let lower_name = candidate.filename.to_ascii_lowercase();
            let mut target_path = family_dir.join(&candidate.filename);
            let mut replaces_file = false;
            if written_targets.contains(&lower_name) {
                // Two distinct fonts in the same source share a filename; disambiguate so
                // the second never silently overwrites and destroys the first.
                target_path =
                    next_unique_path_avoiding(&family_dir, &candidate.filename, &written_targets);
            } else if target_path.exists() {
                match policy {
                    CollisionPolicy::Prompt | CollisionPolicy::Skip => continue,
                    CollisionPolicy::Overwrite => replaces_file = true,
                    CollisionPolicy::KeepBoth => {
                        target_path = next_unique_path_avoiding(
                            &family_dir,
                            &candidate.filename,
                            &written_targets,
                        );
                    }
                }
            }

            let written = candidate
                .data
                .load(&candidate.display_path, &mut zip_cache)
                .and_then(|bytes| {
                    write_atomic_after(&target_path, &bytes, || {
                        if !replaces_file {
                            return Ok(());
                        }
                        let discard = options
                            .discard
                            .ok_or_else(|| "the existing file must not be replaced".to_string());
                        discard
                            .and_then(|discard| discard(&target_path))
                            .map_err(YafaError::Config)
                    })
                });
            if let Err(err) = written {
                report.notices.push(IngestNotice::WriteFailed {
                    path: candidate.display_path,
                    reason: err.to_string(),
                });
                continue;
            }
            if let Some(final_name) = target_path.file_name() {
                written_targets.insert(final_name.to_string_lossy().to_ascii_lowercase());
            }
            family_hashes.insert(candidate.sha256.clone());
            stored_hashes.insert(candidate.sha256.clone());
            report
                .installed_hashes
                .entry(candidate.sha256)
                .or_default()
                .push(target_path.clone());
            report.installed_files.push(target_path);
            report.touched_families.insert(slug.clone());
            family_installed_any = true;
        }

        // Preserve the license file inside `library/<family-slug>/`.
        if let Some(lic) = best_license {
            let dest = family_dir.join(&lic.filename);
            if family_installed_any && !dest.exists() {
                let _ = write_atomic(&dest, &lic.bytes);
            }
            if fs::read(&dest).is_ok_and(|existing| existing == lic.bytes) {
                stored_licenses.extend(
                    licenses
                        .iter()
                        .filter(|other| other.bytes == lic.bytes)
                        .map(|other| other.display_path.clone()),
                );
            }
        }

        if family_installed_any {
            let license_name = best_license
                .map(|lic| lic.filename.clone())
                .filter(|name| family_dir.join(name).exists());
            let license_kind = best_license.map_or(LicenseKind::Unknown, |lic| lic.license_kind);

            let manifest_path = paths.family_manifest(&slug);
            let mut manifest = match FamilyManifest::load_optional(&manifest_path) {
                Ok(Some(mut existing)) => {
                    existing.merge_from_metadata(
                        &first_meta,
                        source_label,
                        license_kind,
                        license_name.as_deref(),
                    );
                    existing
                }
                Ok(None) => {
                    let mut created = FamilyManifest::from_metadata(
                        slug.clone(),
                        &first_meta,
                        source_label.map(str::to_string),
                        license_kind,
                        license_name,
                    );
                    if let Some(family) = &options.family {
                        created.name = family.name.to_string();
                    }
                    created
                }
                // The fonts are stored; a damaged manifest is reported, never replaced.
                Err(err) => {
                    report.notices.push(IngestNotice::ManifestUnreadable {
                        family_slug: slug,
                        reason: err.to_string(),
                    });
                    continue;
                }
            };
            if let Some(url) = source_url
                && !url.trim().is_empty()
                && !manifest.details_edited
            {
                manifest.source_url = Some(url.to_string());
            }
            if manifest.license == LicenseKind::Unknown && !manifest.details_edited {
                manifest.license = options.fallback_license;
            }
            // Ensure slug matches directory name even if an existing manifest was edited.
            manifest.slug = slug.clone();
            if let Err(err) = manifest.save(&manifest_path) {
                report.notices.push(IngestNotice::ManifestUnreadable {
                    family_slug: slug,
                    reason: err.to_string(),
                });
            }
        }
    }

    // 5. Account for every source file so callers know what may be deleted.
    for path in files {
        let stored = stored_licenses.contains(&path)
            || hash_by_path
                .get(&path)
                .is_some_and(|sha| stored_hashes.contains(sha));
        if stored {
            report.consumed.push(path);
        } else {
            report.leftovers.push(path);
        }
    }

    Ok(report)
}

/// Path of a library copy with this digest, if one really is on disk right now.
fn verified_copy<'a>(known_fonts: &'a KnownFonts, sha256: &str) -> Option<&'a Path> {
    known_fonts
        .get(sha256)?
        .iter()
        .find(|path| fs::read(path).is_ok_and(|bytes| sha256_hex(&bytes) == sha256))
        .map(PathBuf::as_path)
}

/// The identical copy of a font file in the library, if one really is on disk right now. Only
/// then may the file be deleted.
pub fn library_copy_of(file: &Path, known_fonts: &KnownFonts) -> Option<PathBuf> {
    let sha256 = sha256_hex(&fs::read(file).ok()?);
    verified_copy(known_fonts, &sha256).map(Path::to_path_buf)
}

/// Name of the family folder a library font is stored in.
fn family_of(font_path: &Path) -> String {
    font_path
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Returns `true` if a path is OS junk that should be ignored during ingest/scan.
pub fn is_junk_path(path: &Path) -> bool {
    for component in path.components() {
        if let Component::Normal(os) = component {
            let s = os.to_string_lossy();
            if s.starts_with('.') || is_os_junk_name(&s) {
                return true;
            }
        }
    }
    false
}

/// Files and folders operating systems create on their own. Unlike other hidden files,
/// these never hold user data and may be deleted together with an ingested source.
pub(crate) fn is_os_junk(path: &Path) -> bool {
    path.components()
        .any(|c| matches!(c, Component::Normal(os) if is_os_junk_name(&os.to_string_lossy())))
}

fn is_os_junk_name(name: &str) -> bool {
    name == "__MACOSX"
        || name.starts_with("._")
        || [".ds_store", "thumbs.db", "desktop.ini"]
            .iter()
            .any(|junk| name.eq_ignore_ascii_case(junk))
}

/// Returns `true` if a filename looks like a license document to preserve.
pub fn is_license_filename(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    if lower.starts_with("license") || lower.starts_with("ofl") || lower.starts_with("copying") {
        return true;
    }
    let path = Path::new(&lower);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    // Fontshare ships its terms as `FFL.txt`, many foundries as `EULA.txt`.
    let names_license = lower.contains("license")
        || lower.contains("licence")
        || stem
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| matches!(word, "ffl" | "eula"));
    names_license && matches!(ext, "" | "txt" | "md")
}

/// Whether a file is likely to say what the font may be used for, without being a license. Fonts
/// from hobby designers often have nothing else.
pub fn is_readme_filename(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    let (stem, ext) = lower.rsplit_once('.').unwrap_or((&lower, ""));
    if !matches!(ext, "" | "txt" | "md") || is_license_filename(filename) {
        return false;
    }
    let words = || stem.split(|c: char| !c.is_ascii_alphanumeric());
    let joined: String = words().collect();
    ["readme", "lisezmoi", "liesmich", "leeme"]
        .iter()
        .any(|name| joined.contains(name))
        || words().any(|word| {
            matches!(
                word,
                "info" | "information" | "terms" | "copyright" | "permission" | "permissions"
            )
        })
}

/// The text of a file from anywhere. Many readmes are older than UTF-8.
pub fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks().0.iter().map(|pair| unit(*pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            match std::str::from_utf8(bytes) {
                Ok(text) => text.to_string(),
                // Windows-1252, of which only the quotes and dashes matter here.
                Err(_) => bytes
                    .iter()
                    .map(|byte| match byte {
                        0x91 | 0x92 => '\'',
                        0x93 | 0x94 => '"',
                        0x96 | 0x97 => '-',
                        byte => char::from(*byte),
                    })
                    .collect(),
            }
        }
    }
}

/// Whether a downloaded file can be imported: a font, or an archive with fonts. Fails if the file
/// can't be opened right now.
pub fn has_fonts(path: &Path) -> Result<bool> {
    let is_font = |name: &Path| FontFormat::is_supported_font_extension(&path_extension(name));
    if path_extension(path) == "zip" {
        let file = File::open(path).map_err(|e| YafaError::io(path, e))?;
        return Ok(ZipArchive::new(file).is_ok_and(|archive| {
            archive.len() <= MAX_ZIP_ENTRIES
                && archive
                    .file_names()
                    .filter_map(|name| name.ok())
                    .any(|name| is_font(Path::new(&*name)) && !is_junk_path(Path::new(&*name)))
        }));
    }
    if !is_font(path) {
        return Ok(false);
    }
    let bytes = fs::read(path).map_err(|e| YafaError::io(path, e))?;
    Ok(parse_font_bytes(&bytes).is_ok())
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
    convert_woff2: bool,
    found: &mut Collected,
    report: &mut IngestReport,
) -> Result<()> {
    let file = File::open(zip_path).map_err(|e| YafaError::io(zip_path, e))?;
    let mut archive = ZipArchive::new(file)?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(ZipError::UnsupportedArchive("it contains more than 20,000 files").into());
    }
    let mut total_read = 0u64;

    for i in 0..archive.len() {
        let listed_name = archive
            .name_for_index(i)
            .and_then(|name| name.ok())
            .map(|name| name.into_owned());
        let entry = match archive.by_index(i) {
            Ok(entry) => entry,
            Err(err) => {
                let path = listed_name.unwrap_or_else(|| format!("entry {i}"));
                found.files.push(path.clone());
                report.notices.push(IngestNotice::UnreadableSkipped {
                    path,
                    reason: err.to_string(),
                });
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }

        let raw_name = entry.name()?.into_owned();
        let Some(safe_path) = entry.enclosed_name() else {
            found.files.push(raw_name.clone());
            report
                .notices
                .push(IngestNotice::UnsafeArchivePathSkipped { path: raw_name });
            continue;
        };

        if is_os_junk(&safe_path) {
            continue;
        }
        found.files.push(raw_name.clone());
        if is_junk_path(&safe_path) {
            continue;
        }

        let filename = match safe_path.file_name() {
            Some(f) => f.to_string_lossy().into_owned(),
            None => continue,
        };

        let ext = path_extension(&safe_path);
        let is_woff2_convert = ext == "woff2" && convert_woff2;
        if !is_woff2_convert && FontFormat::is_webfont_extension(&ext) {
            report
                .notices
                .push(IngestNotice::WebfontSkipped { path: raw_name });
            continue;
        }

        let is_font = FontFormat::is_supported_font_extension(&ext);
        let is_license = !is_font
            && !is_woff2_convert
            && (is_license_filename(&filename) || is_readme_filename(&filename));
        if !is_font && !is_woff2_convert && !is_license {
            continue;
        }
        let remaining = MAX_ZIP_TOTAL_BYTES.saturating_sub(total_read);
        let entry_cap = if is_license {
            MAX_LICENSE_BYTES
        } else {
            MAX_ZIP_ENTRY_BYTES
        };
        let limit = entry_cap.min(remaining);
        if limit == 0 {
            report.notices.push(IngestNotice::UnreadableSkipped {
                path: raw_name,
                reason: "archive exceeds max total uncompressed size".into(),
            });
            continue;
        }
        let bytes = match read_limited(entry, limit, &raw_name) {
            Ok(bytes) => {
                total_read = total_read.saturating_add(bytes.len() as u64);
                bytes
            }
            Err(err) => {
                report.notices.push(IngestNotice::UnreadableSkipped {
                    path: raw_name,
                    reason: err.to_string(),
                });
                continue;
            }
        };
        if is_woff2_convert {
            add_woff2_candidate(
                &raw_name,
                &filename,
                &bytes,
                Some(FontData::Woff2ZipEntry {
                    archive: zip_path.to_path_buf(),
                    index: i,
                }),
                &mut found.fonts,
                report,
            );
        } else if is_font {
            add_font_candidate(
                &raw_name,
                &filename,
                bytes,
                Some(FontData::ZipEntry {
                    archive: zip_path.to_path_buf(),
                    index: i,
                }),
                &mut found.fonts,
                report,
            );
        } else {
            add_license_candidate(raw_name, filename, bytes, &mut found.licenses);
        }
    }

    Ok(())
}

fn collect_from_dir(
    dir: &Path,
    convert_woff2: bool,
    found: &mut Collected,
    report: &mut IngestReport,
) {
    for entry in WalkDir::new(dir).follow_links(false).sort_by_file_name() {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                let path = err
                    .path()
                    .map(|p| p.strip_prefix(dir).unwrap_or(p).display().to_string())
                    .unwrap_or_else(|| dir.display().to_string());
                found.files.push(path.clone());
                report.notices.push(IngestNotice::UnreadableSkipped {
                    path,
                    reason: err.to_string(),
                });
                continue;
            }
        };
        if entry.file_type().is_dir() {
            continue;
        }
        let path = entry.path();
        let rel = path.strip_prefix(dir).unwrap_or(path);
        if is_os_junk(rel) {
            continue;
        }
        let display_path = rel.display().to_string();
        found.files.push(display_path.clone());
        // Links are listed but never followed or deleted through.
        if !entry.file_type().is_file() || is_junk_path(rel) {
            continue;
        }

        let filename = match path.file_name() {
            Some(f) => f.to_string_lossy().into_owned(),
            None => continue,
        };
        let ext = path_extension(path);

        let is_woff2_convert = ext == "woff2" && convert_woff2;
        if !is_woff2_convert && FontFormat::is_webfont_extension(&ext) {
            report
                .notices
                .push(IngestNotice::WebfontSkipped { path: display_path });
            continue;
        }
        let is_font = FontFormat::is_supported_font_extension(&ext);
        let is_license = !is_font
            && !is_woff2_convert
            && (is_license_filename(&filename) || is_readme_filename(&filename));
        if !is_font && !is_woff2_convert && !is_license {
            continue;
        }
        let bytes = if is_license {
            match File::open(path)
                .map_err(|e| YafaError::io(path, e))
                .and_then(|f| read_limited(f, MAX_LICENSE_BYTES, &display_path))
            {
                Ok(bytes) => bytes,
                Err(err) => {
                    report.notices.push(IngestNotice::UnreadableSkipped {
                        path: display_path,
                        reason: err.to_string(),
                    });
                    continue;
                }
            }
        } else {
            match fs::read(path) {
                Ok(bytes) => bytes,
                Err(err) => {
                    report.notices.push(IngestNotice::UnreadableSkipped {
                        path: display_path,
                        reason: err.to_string(),
                    });
                    continue;
                }
            }
        };
        if is_woff2_convert {
            add_woff2_candidate(
                &display_path,
                &filename,
                &bytes,
                Some(FontData::Woff2File(path.to_path_buf())),
                &mut found.fonts,
                report,
            );
        } else if is_font {
            add_font_candidate(
                &display_path,
                &filename,
                bytes,
                Some(FontData::File(path.to_path_buf())),
                &mut found.fonts,
                report,
            );
        } else {
            add_license_candidate(display_path, filename, bytes, &mut found.licenses);
        }
    }
}

fn add_license_candidate(
    display_path: String,
    filename: String,
    bytes: Vec<u8>,
    licenses: &mut Vec<CandidateLicense>,
) {
    let license_kind = LicenseKind::infer_from_text(&decode_text(&bytes));
    licenses.push(CandidateLicense {
        is_readme: !is_license_filename(&filename),
        display_path,
        filename: portable_file_name(&filename),
        bytes,
        license_kind,
    });
}

fn add_woff2_candidate(
    display_path: &str,
    filename: &str,
    compressed_bytes: &[u8],
    reread: Option<FontData>,
    fonts: &mut Vec<CandidateFont>,
    report: &mut IngestReport,
) {
    let decompressed = match wuff::decompress_woff2(compressed_bytes) {
        Ok(bytes) => bytes,
        Err(err) => {
            report.notices.push(IngestNotice::CorruptFontSkipped {
                path: display_path.to_string(),
                reason: format!("WOFF2 decompression failed: {err}"),
            });
            return;
        }
    };

    let faces = match parse_font_bytes(&decompressed) {
        Ok(f) => f,
        Err(err) => {
            report.notices.push(IngestNotice::CorruptFontSkipped {
                path: display_path.to_string(),
                reason: err.to_string(),
            });
            return;
        }
    };

    let is_collection = faces.len() > 1;
    let metadata = faces[0].clone();
    let dedupe_key = metadata.style_dedupe_key();
    let sha256 = sha256_hex(&decompressed);
    let desktop_filename = replace_extension(filename, metadata.format.extension());
    let desktop_filename = portable_file_name(&desktop_filename);

    fonts.push(CandidateFont {
        display_path: display_path.to_string(),
        filename: desktop_filename,
        data: reread.unwrap_or(FontData::Memory(decompressed)),
        sha256,
        metadata,
        dedupe_key,
        is_collection,
    });
}

/// A name every system accepts. The library may be synced to one that is stricter than this one,
/// and in Windows a colon would hide the content behind another file.
fn portable_file_name(name: &str) -> String {
    let is_allowed = |c: char| !c.is_control() && !r#"<>:"/\|?*"#.contains(c);
    let cleaned: String = name
        .chars()
        .map(|c| if is_allowed(c) { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || is_windows_reserved_name(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn replace_extension(filename: &str, new_ext: &str) -> String {
    match filename.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => format!("{stem}.{new_ext}"),
        _ => format!("{filename}.{new_ext}"),
    }
}

fn add_font_candidate(
    display_path: &str,
    filename: &str,
    bytes: Vec<u8>,
    reread: Option<FontData>,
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

    let is_collection = faces.len() > 1;
    let metadata = faces[0].clone();
    let dedupe_key = metadata.style_dedupe_key();
    let sha256 = sha256_hex(&bytes);

    fonts.push(CandidateFont {
        display_path: display_path.to_string(),
        filename: portable_file_name(filename),
        data: reread.unwrap_or(FontData::Memory(bytes)),
        sha256,
        metadata,
        dedupe_key,
        is_collection,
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
            if item.metadata.format == preferred || item.is_collection {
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

/// Leaves out the TTF and OTF copies some foundries prepare for websites in a separate folder,
/// unless there is nothing else. They often carry different names, so they'd pass as new styles.
fn drop_web_builds(fonts: &mut Vec<CandidateFont>) {
    let is_web_build = |font: &CandidateFont| {
        let path = font.display_path.replace('\\', "/").to_ascii_lowercase();
        path.split('/')
            .rev()
            .skip(1)
            .any(|folder| matches!(folder, "web" | "webfont" | "webfonts" | "webspecimen"))
    };
    if fonts.iter().any(|font| !is_web_build(font)) {
        fonts.retain(|font| !is_web_build(font));
    }
}

/// Drops static files covered by a variable build, or the other way round. See
/// [`FontBuild::covers`]: nothing disappears without a replacement.
fn keep_preferred_builds(fonts: &mut Vec<CandidateFont>, preference: FormatPreference) {
    let wants_variable = preference == FormatPreference::VariablePreferred;
    let preferred: Vec<FontBuild> = fonts
        .iter()
        .filter(|font| font.metadata.is_variable == wants_variable)
        .map(|font| FontBuild::of(&font.metadata))
        .collect();
    fonts.retain(|font| {
        let build = FontBuild::of(&font.metadata);
        font.metadata.is_variable == wants_variable
            || !preferred.iter().any(|better| better.covers(&build))
    });
}

/// The text that says most about the license of `fonts`. In a single download it can be anywhere,
/// otherwise it has to be near the fonts.
fn select_best_license<'a>(
    licenses: &'a [CandidateLicense],
    fonts: &[CandidateFont],
    is_one_download: bool,
) -> Option<&'a CandidateLicense> {
    let (near, far): (Vec<_>, Vec<_>) = licenses
        .iter()
        .partition(|text| fonts.iter().any(|font| text.is_near(font)));
    let far = far.into_iter().filter(|_| is_one_download);
    let texts: Vec<&CandidateLicense> = near.into_iter().chain(far).collect();
    let find = |is_right: &dyn Fn(&CandidateLicense) -> bool| {
        texts.iter().copied().find(|text| is_right(text))
    };
    let is_known = |text: &CandidateLicense| text.license_kind != LicenseKind::Unknown;
    find(&|text| !text.is_readme && is_known(text))
        // If several readmes disagree, the strictest one counts.
        .or_else(|| find(&|text| text.license_kind == LicenseKind::PersonalOnly))
        .or_else(|| find(&is_known))
        .or_else(|| find(&|text| !text.is_readme))
        .or_else(|| texts.first().copied())
}

fn collect_existing_dir_hashes(family_dir: &Path) -> (HashSet<String>, HashMap<String, String>) {
    let Ok(entries) = fs::read_dir(family_dir) else {
        return (HashSet::new(), HashMap::new());
    };
    let mut hashes = HashSet::new();
    let mut by_name = HashMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !FontFormat::is_supported_font_extension(&path_extension(&path)) {
            continue;
        }
        if let Ok(bytes) = fs::read(&path) {
            let sha = sha256_hex(&bytes);
            if let Some(name) = path.file_name() {
                by_name.insert(name.to_string_lossy().to_ascii_lowercase(), sha.clone());
            }
            hashes.insert(sha);
        }
    }
    (hashes, by_name)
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

fn next_unique_path_avoiding(
    dir: &Path,
    filename: &str,
    reserved_lower: &HashSet<String>,
) -> PathBuf {
    let path = Path::new(filename);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut n = 2usize;
    loop {
        let name = format!("{stem} ({n}){ext}");
        let candidate = dir.join(&name);
        if !reserved_lower.contains(&name.to_ascii_lowercase())
            && candidate.symlink_metadata().is_err()
            && !candidate.exists()
        {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_work_on_every_system() {
        assert_eq!(portable_file_name("Inter-Bold.ttf"), "Inter-Bold.ttf");
        assert_eq!(portable_file_name("family.toml:x.ttf"), "family.toml_x.ttf");
        assert_eq!(portable_file_name("CON.ttf"), "_CON.ttf");
        assert_eq!(portable_file_name("OFL. "), "OFL");
        assert_eq!(portable_file_name("..."), "_");
    }
}
