//! Downloads a font offer to a temporary folder and files it in the library.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use futures_util::stream::{self, StreamExt, TryStreamExt};
use serde::Deserialize;
use tempfile::TempDir;
use yafa_core::{
    CacheDb, CollisionPolicy, Discard, FamilyManifest, FontBuild, FontFormat, FormatPreference,
    IngestOptions, IngestReport, InstallFamily, NerdFontVariant, YafaPaths, ingest_with_options,
    parse_font_file,
};

use crate::archive::{XZ_MAGIC, unpack_nerd_fonts};
use crate::error::{Result, SourceError};
use crate::http::{HttpClient, HttpRequestHeaders};
use crate::model::FontSourceOffer;

/// Files fetched at the same time when a font is offered as separate files.
const PARALLEL_FILES: usize = 6;

/// What to install and how.
#[derive(Debug, Clone, Copy)]
pub struct InstallRequest<'a> {
    pub offer: &'a FontSourceOffer,
    /// Library folder and name for everything in the download.
    pub family: InstallFamily<'a>,
    pub format_preference: FormatPreference,
    /// Nerd Fonts builds wanted in addition to the standard one.
    pub nerd_font_extras: &'a BTreeSet<NerdFontVariant>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DownloadProgress {
    pub received: u64,
    /// Unknown when the server doesn't say, or while a font arrives as separate files.
    pub total: Option<u64>,
    pub files_done: usize,
    pub files_total: usize,
}

/// A finished download in a temporary folder, which is removed when this is dropped.
#[derive(Debug)]
pub struct DownloadedBundle {
    dir: TempDir,
    kind: BundleKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BundleKind {
    /// Separate files in [`DownloadedBundle::files_dir`].
    Files,
    Zip,
    TarXz,
}

impl DownloadedBundle {
    fn new(kind: BundleKind) -> Result<Self> {
        let dir = TempDir::new().map_err(|e| SourceError::io("temporary folder", e))?;
        let bundle = Self { dir, kind };
        let files = bundle.files_dir();
        fs::create_dir_all(&files).map_err(|e| SourceError::io(&files, e))?;
        Ok(bundle)
    }

    pub(crate) fn files_dir(&self) -> PathBuf {
        self.dir.path().join("files")
    }

    fn archive_path(&self) -> PathBuf {
        self.dir.path().join("download.zip")
    }

    /// The file or folder to import. `extras` are the Nerd Fonts builds that are wanted.
    pub fn unpacked(&self, extras: &BTreeSet<NerdFontVariant>) -> Result<PathBuf> {
        Ok(match self.kind {
            BundleKind::Files => self.files_dir(),
            BundleKind::Zip => self.archive_path(),
            BundleKind::TarXz => {
                unpack_nerd_fonts(&self.archive_path(), &self.files_dir(), extras)?;
                self.files_dir()
            }
        })
    }
}

impl PartialEq for DownloadedBundle {
    /// Every download has a folder of its own.
    fn eq(&self, other: &Self) -> bool {
        self.dir.path() == other.dir.path()
    }
}

/// Downloads everything `request` needs, reporting to `progress` along the way.
///
/// Handles Google Fonts download lists, Fontsource font details, folders, archives and single
/// fonts.
/// Fails if any file is missing, so an install is never silently incomplete.
pub async fn download_offer_bundle(
    request: &InstallRequest<'_>,
    http: &dyn HttpClient,
    progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<DownloadedBundle> {
    let url = request
        .offer
        .download_url
        .as_deref()
        .ok_or_else(|| SourceError::InvalidUrl("this source has no download".into()))?;

    if is_gf_download_list(url) {
        let list = fetch_gf_download_list(url, http).await?;
        return download_gf_files(list, request.format_preference, http, progress).await;
    }
    if url.starts_with("https://api.fontsource.org/v1/fonts/") {
        return download_fontsource_files(url, http, progress).await;
    }

    // A folder: every style names its own file.
    if url.ends_with('/') {
        return download_style_files(request, url, http, progress).await;
    }
    download_single(url, http, progress).await
}

/// Downloads an archive or a font.
pub(crate) async fn download_single(
    url: &str,
    http: &dyn HttpClient,
    progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<DownloadedBundle> {
    let mut bundle = DownloadedBundle::new(BundleKind::Zip)?;
    let path = bundle.archive_path();
    http.download(url, &path, &|received, total| {
        progress(DownloadProgress {
            received,
            total,
            files_done: 0,
            files_total: 1,
        });
    })
    .await?;

    let mut head = Vec::new();
    File::open(&path)
        .and_then(|file| file.take(512).read_to_end(&mut head))
        .map_err(|e| SourceError::io(&path, e))?;
    if head.starts_with(XZ_MAGIC) {
        bundle.kind = BundleKind::TarXz;
    } else if let Some(extension) = font_extension(&head) {
        bundle.kind = BundleKind::Files;
        let font = bundle.files_dir().join(format!("font.{extension}"));
        fs::rename(&path, &font).map_err(|e| SourceError::io(&font, e))?;
    } else if !head.starts_with(b"PK") {
        return Err(not_a_font(&head));
    }
    Ok(bundle)
}

/// Files a [`DownloadedBundle`] in the library as one family. With `replace`, files of the same
/// name are handed to it and replaced. Without, they stay and are reported as collisions.
///
/// Fails if the download holds no usable font, so it can never pass as a successful install.
pub fn ingest_downloaded_bundle(
    bundle: &DownloadedBundle,
    request: &InstallRequest<'_>,
    paths: &YafaPaths,
    db: &CacheDb,
    replace: Option<&Discard<'_>>,
) -> Result<IngestReport> {
    let offer = request.offer;
    let source = bundle.unpacked(request.nerd_font_extras)?;

    // The download of a linked font can hold others, which must not end up in its folder.
    let is_linked = replace.is_some()
        && FamilyManifest::load(&paths.family_manifest(request.family.slug))
            .is_ok_and(|manifest| manifest.source_font.is_some());
    let own_families = is_linked.then(|| families_in(&paths.family_dir(request.family.slug)));

    let known_fonts = db.known_font_paths(&paths.library)?;
    let report = ingest_with_options(
        &source,
        paths,
        &known_fonts,
        &IngestOptions {
            policy: match replace {
                Some(_) => CollisionPolicy::Overwrite,
                None => CollisionPolicy::Prompt,
            },
            discard: replace,
            source_label: Some(offer.provider.as_str()),
            source_url: offer.homepage_url.as_deref(),
            family: Some(request.family),
            only_families: own_families.as_ref(),
            format_preference: Some(request.format_preference),
            fallback_license: offer.license,
            convert_woff2: false,
        },
    )?;

    if let Some(reason) = report.write_failure() {
        return Err(SourceError::Parse(format!(
            "could not save fonts to the library: {reason}"
        )));
    }
    if report.installed_files.is_empty()
        && report.duplicates_skipped == 0
        && report.collisions.is_empty()
    {
        if is_linked {
            return Err(SourceError::Parse(format!(
                "the download from {} has no fonts with the name of this one",
                offer.provider.display_name()
            )));
        }
        return Err(SourceError::Parse(format!(
            "the download from {} contained no desktop fonts",
            offer.provider.display_name()
        )));
    }
    Ok(report)
}

/// See [`FontBuild::family`].
fn families_in(folder: &Path) -> BTreeSet<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| parse_font_file(&entry.path()).ok())
        .flatten()
        .map(|font| FontBuild::of(&font).family().to_string())
        .collect()
}

/// Downloads a font offer and files it in the library.
pub async fn install_offer(
    request: &InstallRequest<'_>,
    http: &dyn HttpClient,
    paths: &YafaPaths,
    db: &CacheDb,
) -> Result<IngestReport> {
    let bundle = download_offer_bundle(request, http, &|_| {}).await?;
    ingest_downloaded_bundle(&bundle, request, paths, db, None)
}

#[derive(Debug, Deserialize)]
struct GfDownloadListRoot {
    manifest: GfDownloadList,
}

/// Files Google Fonts offers for one family.
#[derive(Debug, Deserialize)]
pub(crate) struct GfDownloadList {
    #[serde(default)]
    files: Vec<GfInlineFile>,
    #[serde(rename = "fileRefs", default)]
    file_refs: Vec<GfFileRef>,
}

#[derive(Debug, Deserialize)]
struct GfInlineFile {
    filename: String,
    contents: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GfFileRef {
    filename: String,
    url: String,
    #[serde(default)]
    date: Option<GfDate>,
}

#[derive(Debug, Clone, Deserialize)]
struct GfDate {
    #[serde(default)]
    seconds: i64,
}

impl GfFileRef {
    /// Families with a variable build keep their fixed weights in a `static` folder.
    fn is_static_build(&self) -> bool {
        self.filename.replace('\\', "/").starts_with("static/")
    }

    fn is_font(&self) -> bool {
        Path::new(&self.filename)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(FontFormat::is_supported_font_extension)
    }
}

impl GfDownloadList {
    /// What Google calls this version of the family, and when it was published.
    pub(crate) fn version(&self) -> Option<(String, Option<i64>)> {
        // Every address has it: https://fonts.gstatic.com/s/inter/v21/….ttf
        let version_of = |file: &GfFileRef| {
            let is_version = |part: &&str| {
                part.strip_prefix('v')
                    .is_some_and(|number| number.parse::<u32>().is_ok())
            };
            file.url.split('/').find(is_version).map(str::to_string)
        };
        let fonts = || self.file_refs.iter().filter(|file| file.is_font());
        let versions: BTreeSet<String> = fonts().filter_map(version_of).collect();
        let date = fonts()
            .filter_map(|file| Some(file.date.as_ref()?.seconds))
            .max();
        let version = versions.into_iter().collect::<Vec<_>>().join(" ");
        (!version.is_empty()).then_some((version, date))
    }

    /// Web address of the variable font for one slope.
    pub(crate) fn variable_font_url(&self, italic: bool) -> Option<&str> {
        let vars: Vec<&GfFileRef> = self
            .file_refs
            .iter()
            .filter(|file| {
                file.is_font() && !file.is_static_build() && file.filename.contains("VariableFont")
            })
            .collect();
        if let Some(exact) = vars
            .iter()
            .find(|file| file.filename.contains("Italic") == italic)
        {
            return Some(exact.url.as_str());
        }
        // Single-file variable fonts implement italics via an `ital` or `slnt` axis rather than
        // shipping a separate `*Italic*VariableFont*` file.
        if italic
            && let Some(with_axis) = vars.iter().find(|file| {
                let lower = file.filename.to_ascii_lowercase();
                lower.contains("ital") || lower.contains("slnt")
            })
        {
            return Some(with_axis.url.as_str());
        }
        None
    }
}

pub(crate) fn is_gf_download_list(url: &str) -> bool {
    url.starts_with("https://fonts.google.com/download/list")
}

pub(crate) async fn fetch_gf_download_list(
    url: &str,
    http: &dyn HttpClient,
) -> Result<GfDownloadList> {
    let resp = http
        .get(url, &HttpRequestHeaders::default())
        .await?
        .require_ok(url)?;
    let raw = String::from_utf8_lossy(&resp.body);
    let trimmed = raw.trim_start();
    let json = trimmed.strip_prefix(")]}'").unwrap_or(trimmed);
    let root: GfDownloadListRoot = serde_json::from_str(json.trim_start())?;
    Ok(root.manifest)
}

async fn download_gf_files(
    list: GfDownloadList,
    format_preference: FormatPreference,
    http: &dyn HttpClient,
    progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<DownloadedBundle> {
    let (static_builds, main_builds): (Vec<GfFileRef>, Vec<GfFileRef>) = list
        .file_refs
        .into_iter()
        .filter(GfFileRef::is_font)
        .partition(GfFileRef::is_static_build);
    let selected = if main_builds.is_empty()
        || (format_preference == FormatPreference::StaticPreferred && !static_builds.is_empty())
    {
        static_builds
    } else {
        main_builds
    };
    let fonts = selected
        .into_iter()
        .filter_map(|file| {
            let name = safe_leaf_filename(&file.filename);
            (!name.is_empty()).then_some(FontFile {
                name,
                url: file.url,
                may_be_missing: false,
            })
        })
        .collect();

    let bundle = download_files(fonts, http, progress).await?;
    for inline in list.files {
        let name = safe_leaf_filename(&inline.filename);
        if !name.is_empty() {
            let path = bundle.files_dir().join(&name);
            if !path.exists() {
                fs::write(&path, inline.contents).map_err(|e| SourceError::io(&path, e))?;
            }
        }
    }
    Ok(bundle)
}

#[derive(Debug, Deserialize)]
struct FontsourceDetail {
    id: String,
    #[serde(rename = "defSubset", default)]
    def_subset: Option<String>,
    #[serde(default)]
    subsets: Vec<String>,
    #[serde(default)]
    weights: Vec<u16>,
    #[serde(default)]
    styles: Vec<String>,
    /// Weight, then style, then character set. Empty for about half of the fonts.
    #[serde(default)]
    variants: BTreeMap<String, BTreeMap<String, BTreeMap<String, FontsourceVariant>>>,
}

#[derive(Debug, Deserialize)]
struct FontsourceVariant {
    url: FontsourceUrls,
}

#[derive(Debug, Deserialize)]
struct FontsourceUrls {
    #[serde(default)]
    ttf: Option<String>,
    #[serde(default)]
    woff2: Option<String>,
}

async fn download_fontsource_files(
    url: &str,
    http: &dyn HttpClient,
    progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<DownloadedBundle> {
    let resp = http
        .get(url, &HttpRequestHeaders::default())
        .await?
        .require_ok(url)?;
    let detail: FontsourceDetail = serde_json::from_slice(&resp.body)?;
    let main_subset = detail
        .def_subset
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            detail
                .subsets
                .iter()
                .map(String::as_str)
                .map(str::trim)
                .find(|s| !s.is_empty())
        })
        .unwrap_or("latin");

    let mut fonts = Vec::new();
    if detail.variants.is_empty() {
        let weights = if detail.weights.is_empty() {
            vec![400]
        } else {
            detail.weights.clone()
        };
        let styles = if detail.styles.is_empty() {
            vec!["normal".to_string()]
        } else {
            detail.styles.clone()
        };
        for weight in &weights {
            for style in &styles {
                fonts.push(FontFile {
                    name: safe_leaf_filename(&format!("{}-{weight}-{style}.ttf", detail.id)),
                    url: fontsource_file_url(&detail.id, main_subset, *weight, style),
                    // Not every weight has to come in every style.
                    may_be_missing: true,
                });
            }
        }
    }
    for (weight, styles) in detail.variants {
        for (style, subsets) in styles {
            let file_url = subsets
                .get(main_subset)
                .or_else(|| subsets.values().next())
                .and_then(|variant| {
                    variant
                        .url
                        .ttf
                        .clone()
                        .or_else(|| variant.url.woff2.clone())
                });
            if let Some(file_url) = file_url {
                fonts.push(FontFile {
                    name: safe_leaf_filename(&format!("{}-{weight}-{style}.ttf", detail.id)),
                    url: file_url,
                    may_be_missing: false,
                });
            }
        }
    }
    download_files(fonts, http, progress).await
}

/// Downloads the files of an offer in the folder `folder`, and its license.
async fn download_style_files(
    request: &InstallRequest<'_>,
    folder: &str,
    http: &dyn HttpClient,
    progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<DownloadedBundle> {
    let offer = request.offer;
    let (variable, fixed): (Vec<_>, Vec<_>) = offer.styles.iter().partition(|s| s.is_variable);
    let prefers_fixed = request.format_preference == FormatPreference::StaticPreferred;
    let selected = if variable.is_empty() || (prefers_fixed && !fixed.is_empty()) {
        fixed
    } else {
        variable
    };
    let fonts = selected
        .into_iter()
        .filter_map(|style| {
            let url = style.download_url.as_deref()?;
            Some(FontFile {
                name: safe_leaf_filename(&percent_decode(url.strip_prefix(folder)?)),
                url: url.to_string(),
                may_be_missing: false,
            })
        })
        .collect();

    let bundle = download_files(fonts, http, progress).await?;
    if let Some(url) = offer
        .license_url
        .as_deref()
        .filter(|url| url.starts_with(folder))
    {
        let license = http
            .get(url, &HttpRequestHeaders::default())
            .await?
            .require_ok(url)?;
        let path = bundle.files_dir().join("LICENSE.txt");
        fs::write(&path, license.body).map_err(|e| SourceError::io(&path, e))?;
    }
    Ok(bundle)
}

/// Turns `%20` in a web address back into a space, and so on.
pub(crate) fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let escaped = tail
            .get(..2)
            .filter(|_| *first == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(escaped.unwrap_or(*first));
        rest = if escaped.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Web address of one Fontsource font file.
pub(crate) fn fontsource_file_url(id: &str, subset: &str, weight: u16, style: &str) -> String {
    format!("{FONTSOURCE_CDN}{id}@latest/{subset}-{weight}-{style}.ttf")
}

const FONTSOURCE_CDN: &str = "https://cdn.jsdelivr.net/fontsource/fonts/";

/// Fontsource has some fonts only as WOFF2, which is at the same address but for the ending.
pub(crate) fn woff2_alternative(url: &str, err: &SourceError) -> Option<String> {
    let missing = matches!(err, SourceError::Status { status: 404, .. });
    let stem = url
        .strip_suffix(".ttf")
        .filter(|_| missing && url.starts_with(FONTSOURCE_CDN))?;
    Some(format!("{stem}.woff2"))
}

pub(crate) struct FontFile {
    pub(crate) name: String,
    pub(crate) url: String,
    /// Skip the file if the server doesn't have it, instead of failing.
    pub(crate) may_be_missing: bool,
}

/// Downloads separate font files, several at a time.
pub(crate) async fn download_files(
    files: Vec<FontFile>,
    http: &dyn HttpClient,
    progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<DownloadedBundle> {
    if files.is_empty() {
        return Err(SourceError::Parse(
            "this source offers no desktop font files".into(),
        ));
    }
    // Filter empty names and disambiguate duplicate file stems (case-insensitively) so parallel
    // downloads and `finish_font_file`'s extension rewrite never collide on the same target path.
    let mut seen_stems = std::collections::HashSet::new();
    let mut unique_files = Vec::with_capacity(files.len());
    for mut file in files {
        if file.name.is_empty() {
            continue;
        }
        let p = Path::new(&file.name);
        let stem = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let ext = p
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        if !seen_stems.insert(stem.to_ascii_lowercase()) {
            let mut n = 2usize;
            loop {
                let candidate_stem = format!("{stem}_{n}");
                if seen_stems.insert(candidate_stem.to_ascii_lowercase()) {
                    file.name = format!("{candidate_stem}{ext}");
                    break;
                }
                n += 1;
            }
        }
        unique_files.push(file);
    }
    if unique_files.is_empty() {
        return Err(SourceError::Parse(
            "this source offers no desktop font files".into(),
        ));
    }

    let bundle = DownloadedBundle::new(BundleKind::Files)?;
    let dir = bundle.files_dir();
    let files_total = unique_files.len();
    let received = AtomicU64::new(0);
    let last_single_total = AtomicU64::new(0);
    let files_done = AtomicUsize::new(0);
    let report = |total| {
        progress(DownloadProgress {
            received: received.load(Ordering::Relaxed),
            total,
            files_done: files_done.load(Ordering::Relaxed),
            files_total,
        });
    };
    report(None);

    let jobs: Vec<_> = unique_files
        .into_iter()
        .map(|file| {
            let (dir, received, last_single_total, files_done, report) =
                (&dir, &received, &last_single_total, &files_done, &report);
            async move {
                let path = dir.join(&file.name);
                let own = AtomicU64::new(0);
                let on_bytes = |bytes: u64, total: Option<u64>| {
                    let before = own.swap(bytes, Ordering::Relaxed);
                    received.fetch_add(bytes.saturating_sub(before), Ordering::Relaxed);
                    let reported_total = if files_total == 1 {
                        if let Some(t) = total {
                            last_single_total.store(t, Ordering::Relaxed);
                        }
                        total
                    } else {
                        None
                    };
                    report(reported_total);
                };

                let mut result = http.download(&file.url, &path, &on_bytes).await;
                if let Err(err) = &result
                    && let Some(woff2) = woff2_alternative(&file.url, err)
                {
                    result = http.download(&woff2, &path, &on_bytes).await;
                }
                match result {
                    Err(SourceError::Status { status: 404, .. }) if file.may_be_missing => {}
                    Err(err) => return Err(err),
                    Ok(()) => {
                        let path_owned = path.clone();
                        tokio::task::spawn_blocking(move || finish_font_file(&path_owned))
                            .await
                            .map_err(|e| {
                                SourceError::Parse(format!("font post-processing failed: {e}"))
                            })??;
                    }
                }
                files_done.fetch_add(1, Ordering::Relaxed);
                let final_total = if files_total == 1 {
                    let t = last_single_total.load(Ordering::Relaxed);
                    (t > 0).then_some(t)
                } else {
                    None
                };
                report(final_total);
                Ok(())
            }
        })
        .collect();
    stream::iter(jobs)
        .buffer_unordered(PARALLEL_FILES)
        .try_collect::<Vec<()>>()
        .await?;
    Ok(bundle)
}

/// Largest web font that is unpacked. This happens in memory.
const MAX_WEB_FONT_BYTES: u64 = 64 * 1024 * 1024;

/// Checks a downloaded font and gives it the format and file extension desktop apps expect.
/// Avoids reading large already-desktop font files into RAM.
fn finish_font_file(path: &Path) -> Result<()> {
    use std::io::Read;

    let mut head = [0u8; 512];
    let head_len = {
        let mut f = fs::File::open(path).map_err(|e| SourceError::io(path, e))?;
        f.read(&mut head).map_err(|e| SourceError::io(path, e))?
    };
    let head = &head[..head_len];

    if head.starts_with(b"wOF2") {
        let size = fs::metadata(path)
            .map_err(|e| SourceError::io(path, e))?
            .len();
        if size > MAX_WEB_FONT_BYTES {
            return Err(SourceError::Parse("the web font is too large".into()));
        }
        let bytes = fs::read(path).map_err(|e| SourceError::io(path, e))?;
        let font = to_desktop_font(bytes)?;
        let ext = font_extension(&font).unwrap_or("ttf");
        let target = path.with_extension(ext);
        fs::remove_file(path).map_err(|e| SourceError::io(path, e))?;
        return fs::write(&target, font).map_err(|e| SourceError::io(&target, e));
    }

    let Some(ext) = font_extension(head) else {
        let _ = fs::remove_file(path);
        return Err(not_a_font(head));
    };
    let target = path.with_extension(ext);
    if target != path {
        fs::rename(path, &target).map_err(|e| SourceError::io(&target, e))?;
    }
    Ok(())
}

/// Returns TTF, OTF and TTC data as it is and unpacks WOFF2.
pub(crate) fn to_desktop_font(bytes: Vec<u8>) -> Result<Vec<u8>> {
    let font = if bytes.starts_with(b"wOF2") {
        wuff::decompress_woff2(&bytes)
            .map_err(|_| SourceError::Parse("the web font is damaged".into()))?
    } else {
        bytes
    };
    if font_extension(&font).is_none() {
        return Err(not_a_font(&font[..font.len().min(512)]));
    }
    Ok(font)
}

fn not_a_font(head: &[u8]) -> SourceError {
    let text = String::from_utf8_lossy(head).trim_start().to_lowercase();
    SourceError::Parse(
        if text.starts_with("<!doctype html") || text.starts_with("<html") {
            "this address leads to a web page instead of a font".into()
        } else {
            "the download is not a font file".into()
        },
    )
}

/// File extension matching the content, or `None` if it isn't a font.
pub(crate) fn font_extension(head: &[u8]) -> Option<&'static str> {
    match head.get(..4)? {
        b"OTTO" => Some("otf"),
        b"ttcf" => Some("ttc"),
        [0, 1, 0, 0] | b"true" => Some("ttf"),
        _ => None,
    }
}

pub(crate) fn safe_leaf_filename(raw: &str) -> String {
    let leaf = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = leaf
        .chars()
        .map(|ch| {
            if matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control() {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || matches!(trimmed, "." | "..") {
        return String::new();
    }
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return String::new();
    }
    trimmed.to_string()
}
