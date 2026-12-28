//! Writes `data/open_foundries.json` from the repositories in `data/open_foundries.toml`.
//!
//! Names, weights, axes, writing systems and licenses come from the files themselves. Fonts
//! without a license that allows commercial use are left out. Needs Git.
//!
//! Files on GitHub are loaded from the very address Yafa uses later. GitLab allows only a few
//! downloads per hour, so its files are taken from a clone.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use futures_util::stream::{self, StreamExt};
use serde::Deserialize;
use yafa_core::{
    AxisInfo, FontStyle, LicenseKind, ParsedFontMetadata, parse_font_bytes, slugify_family,
};
use yafa_sources::providers::indie_foundries::{OpenFoundryFont, OpenFoundryStyle};
use yafa_sources::{HttpClient, HttpRequestHeaders, ReqwestHttpClient};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// Previews load a whole file, so it must not be huge.
const MAX_FONT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seed {
    repo: Vec<Repo>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Repo {
    url: String,
    foundry: String,
    license: String,
    font: Vec<Font>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Font {
    name: Option<String>,
    designer: Option<String>,
    dirs: Vec<String>,
    only: Option<String>,
    #[serde(default)]
    skip: Vec<String>,
    page: Option<String>,
    added: Option<String>,
    tags: Vec<String>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let seed: Seed = toml::from_str(&std::fs::read_to_string(data.join("open_foundries.toml"))?)?;
    let http = ReqwestHttpClient::new()?;

    let results: Vec<Vec<Result<OpenFoundryFont>>> = stream::iter(&seed.repo)
        .map(|repo| read_repo(repo, &http))
        .buffer_unordered(10)
        .collect()
        .await;
    let mut fonts = Vec::new();
    for result in results.into_iter().flatten() {
        match result {
            Ok(font) => fonts.push(font),
            Err(err) => eprintln!("left out: {err}"),
        }
    }
    fonts.sort_by_key(|font| font.name.to_lowercase());

    std::fs::write(data.join("open_foundries.json"), to_json(&fonts)?)?;
    println!("{} fonts written", fonts.len());
    Ok(())
}

async fn read_repo(repo: &Repo, http: &ReqwestHttpClient) -> Vec<Result<OpenFoundryFont>> {
    let url = repo.url.clone();
    let clone = tokio::task::spawn_blocking(move || Clone::new(&url)).await;
    let clone = match clone {
        Ok(Ok(clone)) => clone,
        Ok(Err(err)) => return vec![Err(err)],
        Err(err) => return vec![Err(err.into())],
    };
    let mut fonts = Vec::new();
    for font in &repo.font {
        let read = read_font(repo, font, &clone, http).await;
        fonts.push(read.map_err(|err| format!("{} {:?}: {err}", repo.url, font.dirs).into()));
    }
    fonts
}

/// The latest revision of a repository.
struct Clone {
    dir: tempfile::TempDir,
    /// Address all files are relative to.
    base: String,
    files: Vec<String>,
    has_contents: bool,
}

impl Clone {
    fn new(url: &str) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let github_name = url.strip_prefix("https://github.com/");
        let address = format!("{url}.git");
        let mut args = vec!["clone", "--quiet", "--bare", "--depth=1"];
        if github_name.is_some() {
            args.push("--filter=blob:none");
        }
        args.extend([address.as_str(), "."]);
        git(dir.path(), &args)?;
        let revision = String::from_utf8(git(dir.path(), &["rev-parse", "HEAD"])?)?;
        let revision = revision.trim();
        let files = git(dir.path(), &["ls-tree", "-r", "--name-only", "HEAD"])?;
        Ok(Self {
            dir,
            base: match github_name {
                // GitHub itself limits how much can be loaded. This mirror doesn't.
                Some(name) => format!("https://cdn.jsdelivr.net/gh/{name}@{revision}/"),
                None => format!("{url}/-/raw/{revision}/"),
            },
            files: String::from_utf8(files)?
                .lines()
                .map(str::to_string)
                .collect(),
            has_contents: github_name.is_none(),
        })
    }

    async fn read(&self, file: &str, http: &ReqwestHttpClient) -> Result<Vec<u8>> {
        if self.has_contents {
            git(self.dir.path(), &["show", &format!("HEAD:{file}")])
        } else {
            load(http, &format!("{}{}", self.base, encode_path(file))).await
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "credential.helper=", "-c", "core.quotepath=off"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git {args:?}: {reason}").into());
    }
    Ok(output.stdout)
}

async fn read_font(
    repo: &Repo,
    seed: &Font,
    clone: &Clone,
    http: &ReqwestHttpClient,
) -> Result<OpenFoundryFont> {
    let wanted = select_files(seed, &clone.files);
    if wanted.is_empty() {
        return Err("no matching files".into());
    }
    let loaded: Vec<Result<(String, ParsedFontMetadata)>> = stream::iter(wanted)
        .map(|file| async move {
            let bytes = clone.read(file, http).await?;
            if bytes.len() > MAX_FONT_BYTES {
                return Err(format!("{file} is too big").into());
            }
            let faces = parse_font_bytes(&bytes).map_err(|err| format!("{file}: {err}"))?;
            let face = faces.into_iter().next().ok_or("empty font file")?;
            Ok((encode_path(file), face))
        })
        .buffered(4)
        .collect()
        .await;
    let faces = loaded.into_iter().collect::<Result<Vec<_>>>()?;

    let mut license_file = None;
    let mut license = LicenseKind::Unknown;
    if !repo.license.is_empty() {
        let bytes = clone.read(&repo.license, http).await?;
        license = LicenseKind::infer_from_text(&decode_text(&bytes));
        license_file = Some(encode_path(&repo.license));
    } else if let Some(text) = faces.iter().find_map(|(_, face)| face.license.as_deref()) {
        license = LicenseKind::infer_from_text(text);
    }
    if !license.is_commercial_safe() {
        return Err(format!("unclear license ({license:?})").into());
    }

    let name = match &seed.name {
        Some(name) => name.clone(),
        None => {
            let names: BTreeSet<&str> = faces
                .iter()
                .map(|(_, face)| face.family_name.as_str())
                .collect();
            if names.len() > 1 {
                return Err(format!("several names, needs `name`: {names:?}").into());
            }
            faces[0].1.family_name.clone()
        }
    };
    let designer = seed.designer.clone().or_else(|| {
        faces
            .iter()
            .find_map(|(_, face)| clean_designer(face.designer.as_deref()?))
    });
    let mut axes: BTreeMap<String, AxisInfo> = BTreeMap::new();
    for axis in faces.iter().flat_map(|(_, face)| &face.axes) {
        axes.entry(axis.tag.clone()).or_insert_with(|| {
            let mut axis = axis.clone();
            // Some fonts start with their thinnest weight. Previews should start with Regular.
            if axis.tag == "wght" && axis.min_value <= 400.0 && axis.max_value >= 400.0 {
                axis.default_value = 400.0;
            }
            axis
        });
    }
    let scripts: BTreeSet<String> = faces
        .iter()
        .flat_map(|(_, face)| face.scripts.iter().cloned())
        .collect();

    let mut styles: Vec<OpenFoundryStyle> = faces
        .iter()
        .map(|(file, face)| style(file, face, &name))
        .collect();
    name_weights(&mut styles);
    styles.sort_by(|a, b| {
        let key = |s: &OpenFoundryStyle| (s.variable, s.style != FontStyle::Normal, s.weight);
        key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
    });

    // GitLab allows too few downloads for previews, and a variable font alone may start with its
    // thinnest weight. Other sites have previews of many of these fonts.
    let has_regular = styles
        .iter()
        .any(|s| !s.variable && s.style == FontStyle::Normal && (350..=500).contains(&s.weight));
    let mut preview = None;
    if clone.has_contents || !has_regular {
        let slug = slugify_family(&name);
        for url in [
            format!(
                "https://cdn.jsdelivr.net/fontsource/fonts/{slug}@latest/latin-400-normal.woff2"
            ),
            format!(
                "https://cdn.jsdelivr.net/fontsource/fonts/{slug}@latest/latin-500-normal.woff2"
            ),
            format!("https://fontlibrary.org/face/{slug}"),
        ] {
            if load(http, &url).await.is_ok_and(|body| !body.is_empty()) {
                preview = Some(url);
                break;
            }
        }
    }
    println!(
        "{name}: {license:?}, {} files, {}, {}, {:?}",
        styles.len(),
        designer.as_deref().unwrap_or("no designer"),
        preview.as_deref().unwrap_or("own preview"),
        styles
            .iter()
            .map(|s| format!("{} {}", s.name, s.weight))
            .collect::<Vec<_>>()
    );

    Ok(OpenFoundryFont {
        name,
        designer,
        foundry: repo.foundry.clone(),
        license,
        homepage: seed.page.clone().unwrap_or_else(|| repo.url.clone()),
        added: seed.added.clone(),
        tags: seed.tags.clone(),
        scripts: scripts.into_iter().collect(),
        axes: axes.into_values().collect(),
        base: clone.base.clone(),
        license_file,
        preview,
        styles,
    })
}

/// The desktop fonts of `seed`. If a style comes in both formats, only the TrueType file.
fn select_files<'a>(seed: &Font, files: &'a [String]) -> Vec<&'a str> {
    let parts = |file: &'a str| -> Option<(&'a str, &'a str, &'a str)> {
        let (dir, leaf) = file.rsplit_once('/').unwrap_or(("", file));
        let (stem, ending) = leaf.rsplit_once('.')?;
        Some((dir, stem, ending))
    };
    let mut wanted: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for file in files {
        let Some((dir, stem, ending)) = parts(file) else {
            continue;
        };
        let is_otf = ending.eq_ignore_ascii_case("otf");
        if !(is_otf || ending.eq_ignore_ascii_case("ttf"))
            || !seed.dirs.iter().any(|d| d == dir)
            || seed
                .only
                .as_ref()
                .is_some_and(|only| !stem.starts_with(only.as_str()))
            || seed.skip.iter().any(|skip| stem.contains(skip.as_str()))
        {
            continue;
        }
        let entry = wanted.entry((dir, stem)).or_insert(file);
        if !is_otf {
            *entry = file;
        }
    }
    wanted.into_values().collect()
}

fn style(file: &str, face: &ParsedFontMetadata, family: &str) -> OpenFoundryStyle {
    // Some files have the style in the family name instead.
    let extra = face.family_name.strip_prefix(family).unwrap_or("");
    let extra: Vec<&str> = extra
        .split([' ', '_'])
        // Not versions like "0.3".
        .filter(|word| !word.is_empty() && !word.contains('.'))
        .collect();
    let subfamily = match face.subfamily_name.trim() {
        name if family.ends_with(name) => "Regular",
        name => name,
    };
    let name = match (extra.join(" ").as_str(), subfamily) {
        _ if face.is_variable => "Variable".to_string(),
        ("", style) => style.to_string(),
        (extra, "Regular") => extra.to_string(),
        (extra, style) if extra == style => style.to_string(),
        (extra, style) => format!("{extra} {style}"),
    };
    let hint = format!("{name} {file}").to_lowercase();
    // Small foundries often forget to set these in the file.
    let style = if face.style == FontStyle::Normal && hint.contains("italic") {
        FontStyle::Italic
    } else {
        face.style
    };
    let weight = match face.weight {
        _ if face.is_variable => 400,
        400 => WEIGHT_WORDS
            .iter()
            .find(|(word, _)| hint.contains(word))
            .map_or(400, |(_, weight)| *weight),
        weight => weight,
    };
    OpenFoundryStyle {
        name: match (face.is_variable, style) {
            (true, FontStyle::Italic | FontStyle::Oblique) => "Variable Italic".to_string(),
            _ => name,
        },
        weight,
        style,
        variable: face.is_variable,
        file: file.to_string(),
    }
}

/// The more specific words come first.
const WEIGHT_WORDS: &[(&str, u16)] = &[
    ("semibold", 600),
    ("extrabold", 800),
    ("bold", 700),
    ("black", 900),
    ("extralight", 200),
    ("light", 300),
    ("thin", 100),
    ("medium", 500),
];

/// Gives styles that all have the same name one with their weight.
fn name_weights(styles: &mut [OpenFoundryStyle]) {
    let mut names = BTreeMap::new();
    for style in styles.iter() {
        *names.entry(style.name.clone()).or_insert(0) += 1;
    }
    for style in styles.iter_mut().filter(|s| names[&s.name] > 1) {
        let weight = match style.weight {
            100 => "Thin",
            200 => "ExtraLight",
            300 => "Light",
            400 => "Regular",
            500 => "Medium",
            600 => "SemiBold",
            700 => "Bold",
            800 => "ExtraBold",
            900 => "Black",
            _ => continue,
        };
        style.name = match style.style {
            FontStyle::Normal => weight.to_string(),
            _ => format!("{weight} Italic"),
        };
    }
}

fn clean_designer(raw: &str) -> Option<String> {
    let name = raw
        .split(['\n', '\r', ';', '(', '<'])
        .next()?
        .trim()
        .trim_end_matches(['.', ',']);
    let is_name = !name.is_empty() && !name.contains("://") && !name.contains('@');
    (is_name && name.chars().count() <= 80).then(|| name.to_string())
}

/// Some license files are UTF-16.
fn decode_text(bytes: &[u8]) -> String {
    match bytes.strip_prefix(&[0xFF, 0xFE]) {
        Some(rest) => {
            let (units, _) = rest.as_chunks();
            let units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
            String::from_utf16_lossy(&units)
        }
        None => String::from_utf8_lossy(bytes).into_owned(),
    }
}

async fn load(http: &ReqwestHttpClient, url: &str) -> Result<Vec<u8>> {
    let resp = http.get(url, &HttpRequestHeaders::default()).await?;
    Ok(resp.require_ok(url)?.body)
}

/// Escapes everything in a path that could mean something else in a web address.
fn encode_path(path: &str) -> String {
    let mut encoded = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// One style per line, so that changes are easy to review.
fn to_json(fonts: &[OpenFoundryFont]) -> Result<String> {
    let mut json = String::from("[\n");
    for (index, font) in fonts.iter().enumerate() {
        let mut details = serde_json::to_value(font)?;
        let styles = details["styles"].take();
        let details = details.as_object_mut().ok_or("not an object")?;
        details.remove("styles");
        json.push_str("  {\n");
        for (key, value) in details {
            writeln!(json, "    {}: {value},", serde_json::to_string(key)?)?;
        }
        json.push_str("    \"styles\": [\n");
        let styles = styles.as_array().ok_or("not a list")?;
        for (index, style) in styles.iter().enumerate() {
            let comma = if index + 1 < styles.len() { "," } else { "" };
            writeln!(json, "      {style}{comma}")?;
        }
        let comma = if index + 1 < fonts.len() { "," } else { "" };
        writeln!(json, "    ]\n  }}{comma}")?;
    }
    json.push_str("]\n");
    Ok(json)
}
