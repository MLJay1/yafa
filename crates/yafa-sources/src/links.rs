//! Finds the fonts behind a link that the user has pasted: a project on GitHub, a folder or a
//! file in it, or a download from any other website.

use std::collections::BTreeMap;
use std::fs;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use url::Url;
use yafa_core::{FontFormat, is_license_filename};

use crate::error::{Result, SourceError};
use crate::http::{HttpClient, HttpRequestHeaders};
use crate::install::{
    DownloadProgress, DownloadedBundle, FontFile, download_files, download_single, percent_decode,
    safe_leaf_filename,
};

/// Folders with more fonts are collections of fonts, not a font.
const MAX_FILES: usize = 400;

/// More choices would not help anybody.
const MAX_CHOICES: usize = 60;

/// Words in the names of downloads that are rarely what somebody wants to install.
const UNLIKELY: [&str; 13] = [
    "web", "webfont", "webfonts", "woff", "woff2", "src", "source", "sources", "test", "tests",
    "old", "archive", "build",
];

/// Something that can be downloaded: an archive, a font, or a folder of fonts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedFonts {
    /// Of the file, or of the folder and the ones it is in.
    pub name: String,
    /// The address of the archive or font. For a folder, those of its fonts, with their names.
    pub files: Vec<(String, String)>,
    /// Texts about the license of a folder.
    pub licenses: Vec<(String, String)>,
    pub is_folder: bool,
    pub size: Option<u64>,
    /// Where the user can read more about it.
    pub page: String,
}

impl LinkedFonts {
    /// Tells it from other downloads.
    pub fn id(&self) -> &str {
        self.files.first().map_or("", |(_, url)| url)
    }

    /// How many fonts are in a folder. Nobody knows that about an archive.
    pub fn font_count(&self) -> Option<usize> {
        self.is_folder.then_some(self.files.len())
    }
}

/// What a link to GitHub is about.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// The newest release, or the one with this tag.
    Project {
        tag: Option<String>,
    },
    Folder {
        revision: String,
        path: Vec<String>,
    },
}

/// Finds what can be downloaded behind `link`, with the most likely choice first. Asks only
/// GitHub, because other addresses can only be files.
pub async fn fonts_behind(link: &str, http: &dyn HttpClient) -> Result<Vec<LinkedFonts>> {
    let url = read_link(link)?;
    if url.host_str() != Some("github.com") {
        return Ok(vec![single_file(&url)]);
    }
    let parts: Vec<String> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .map(percent_decode)
        .collect();
    let [owner, project, rest @ ..] = &parts[..] else {
        return Err(SourceError::Parse(
            "this link leads to no project on GitHub; open the page of the font there".into(),
        ));
    };
    let project = Project {
        owner,
        name: project.strip_suffix(".git").unwrap_or(project),
    };
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let place = match rest[..] {
        ["releases", "download", ..] | ["raw" | "archive", ..] => {
            return Ok(vec![single_file(&url)]);
        }
        ["blob", revision, ref path @ ..] if path.last().is_some_and(|name| is_download(name)) => {
            let file = project.file_url(revision, path);
            let mut fonts = single_file(&read_link(&file)?);
            fonts.page = project.page();
            return Ok(vec![fonts]);
        }
        ["releases", "tag", tag] => Place::Project {
            tag: Some(tag.to_string()),
        },
        ["tree", revision, ref path @ ..] => Place::Folder {
            revision: revision.to_string(),
            path: path.iter().map(|part| part.to_string()).collect(),
        },
        _ => Place::Project { tag: None },
    };
    let (revision, path) = match place {
        Place::Project { tag } => {
            let found = project.release(tag.as_deref(), http).await?;
            if !found.is_empty() {
                return Ok(found);
            }
            (tag.unwrap_or_else(|| "HEAD".into()), Vec::new())
        }
        Place::Folder { revision, path } => (revision, path),
    };
    let found = project.folders(&revision, &path, http).await?;
    if found.is_empty() {
        return Err(SourceError::Parse(
            "there are no desktop fonts in this project, neither in its newest release nor among \
             its files"
                .into(),
        ));
    }
    Ok(found)
}

/// Downloads one of the [`fonts_behind`] a link.
pub async fn download_linked(
    fonts: &LinkedFonts,
    http: &dyn HttpClient,
    progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<DownloadedBundle> {
    if !fonts.is_folder {
        return download_single(fonts.id(), http, progress).await;
    }
    let files = fonts.files.iter().map(|(name, url)| FontFile {
        name: safe_leaf_filename(name),
        url: url.clone(),
        may_be_missing: false,
    });
    let bundle = download_files(files.collect(), http, progress).await?;
    for (name, url) in &fonts.licenses {
        let text = http.get(url, &HttpRequestHeaders::default()).await?;
        let path = bundle.files_dir().join(safe_leaf_filename(name));
        fs::write(&path, text.require_ok(url)?.body).map_err(|e| SourceError::io(&path, e))?;
    }
    Ok(bundle)
}

/// Reads what the user has typed. `github.com/rsms/inter` is enough.
fn read_link(link: &str) -> Result<Url> {
    let no_link = || SourceError::Parse("this is not a link to a website".into());
    let link = link.trim();
    let address = match link.split_once("://") {
        Some(("https" | "http", address)) => address,
        Some(_) => return Err(no_link()),
        None => link,
    };
    let mut url = Url::parse(&format!("https://{address}")).map_err(|_| no_link())?;
    let host = url.host_str().unwrap_or_default().to_string();
    if !host.contains('.') || address.contains(char::is_whitespace) {
        return Err(no_link());
    }
    if host == "www.github.com" {
        url.set_host(Some("github.com")).map_err(|_| no_link())?;
    }
    url.set_fragment(None);
    Ok(url)
}

fn is_download(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| {
        extension.eq_ignore_ascii_case("zip") || FontFormat::is_supported_font_extension(extension)
    })
}

fn single_file(url: &Url) -> LinkedFonts {
    let host = url.host_str().unwrap_or_default();
    let last = url.path_segments().and_then(|mut parts| parts.next_back());
    let name = last.map(percent_decode).filter(|name| !name.is_empty());
    let parts: Vec<&str> = url.path_segments().into_iter().flatten().collect();
    let page = match parts[..] {
        [owner, project, _, ..] if host == "github.com" => {
            format!("https://github.com/{owner}/{project}")
        }
        // The rest of the address may only be valid once, or for one person.
        _ => format!("https://{host}/"),
    };
    LinkedFonts {
        name: name.unwrap_or_else(|| host.to_string()),
        files: vec![(String::new(), url.to_string())],
        licenses: Vec::new(),
        is_folder: false,
        size: None,
        page,
    }
}

struct Project<'a> {
    owner: &'a str,
    name: &'a str,
}

#[derive(Debug, Deserialize)]
struct Release {
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    #[serde(default)]
    size: Option<u64>,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct Tree {
    #[serde(default)]
    tree: Vec<TreeEntry>,
}

#[derive(Debug, Deserialize)]
struct TreeEntry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    size: Option<u64>,
}

/// An address made of `parts`, whatever characters are in them.
fn address<'a>(start: &str, parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut url = Url::parse(start).expect("the start is a constant");
    if let Ok(mut path) = url.path_segments_mut() {
        path.pop_if_empty().extend(parts);
    }
    // They are in the names of most variable fonts, and GitHub doesn't find them otherwise.
    url.as_str().replace('[', "%5B").replace(']', "%5D")
}

/// The answer to a question, or none if there is no such thing.
async fn ask<T: DeserializeOwned>(url: &str, http: &dyn HttpClient) -> Result<Option<T>> {
    let answer = http.get(url, &HttpRequestHeaders::default()).await?;
    if answer.status == 404 {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&answer.require_ok(url)?.body)?))
}

impl Project<'_> {
    fn page(&self) -> String {
        address("https://github.com/", [self.owner, self.name])
    }

    fn file_url(&self, revision: &str, path: &[&str]) -> String {
        let parts = [self.owner, self.name, "raw", revision];
        address(
            "https://github.com/",
            parts.into_iter().chain(path.iter().copied()),
        )
    }

    /// The downloads of a release.
    async fn release(&self, tag: Option<&str>, http: &dyn HttpClient) -> Result<Vec<LinkedFonts>> {
        let start = ["repos", self.owner, self.name, "releases"];
        let which = match tag {
            Some(tag) => vec!["tags", tag],
            None => vec!["latest"],
        };
        let url = address("https://api.github.com/", start.into_iter().chain(which));
        let release: Option<Release> = ask(&url, http).await?;
        let assets = release.map(|release| release.assets).unwrap_or_default();
        let mut found: Vec<LinkedFonts> = assets
            .into_iter()
            .filter(|asset| is_download(&asset.name))
            .map(|asset| LinkedFonts {
                files: vec![(String::new(), asset.browser_download_url)],
                licenses: Vec::new(),
                is_folder: false,
                size: asset.size,
                page: self.page(),
                name: asset.name,
            })
            .collect();
        found.sort_by_key(|fonts| {
            let stem = fonts.name.rsplit_once('.').map_or("", |(stem, _)| stem);
            let is_named_like_project = stem.eq_ignore_ascii_case(self.name);
            (is_unlikely(&fonts.name), !is_named_like_project)
        });
        found.truncate(MAX_CHOICES);
        Ok(found)
    }

    /// The folders below `path` that have fonts in them.
    async fn folders(
        &self,
        revision: &str,
        path: &[String],
        http: &dyn HttpClient,
    ) -> Result<Vec<LinkedFonts>> {
        let place = if path.is_empty() {
            revision.to_string()
        } else {
            format!("{revision}:{}", path.join("/"))
        };
        let parts = ["repos", self.owner, self.name, "git", "trees", &place];
        let url = address("https://api.github.com/", parts) + "?recursive=1";
        let tree: Tree = ask(&url, http).await?.ok_or_else(|| {
            SourceError::Parse("GitHub has no project or folder with this address".into())
        })?;

        let split = |path: &str| -> (String, String) {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            (folder.to_string(), name.to_string())
        };
        let start: Vec<&str> = path.iter().map(String::as_str).collect();
        let file_url = |path: &str| {
            let path: Vec<&str> = start.iter().copied().chain(path.split('/')).collect();
            self.file_url(revision, &path)
        };
        let mut licenses: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        let mut folders: BTreeMap<String, LinkedFonts> = BTreeMap::new();
        for entry in tree.tree.iter().filter(|entry| entry.kind == "blob") {
            let (folder, name) = split(&entry.path);
            let is_zip = name.to_ascii_lowercase().ends_with(".zip");
            if is_license_filename(&name) {
                let file = (name, file_url(&entry.path));
                licenses.entry(folder).or_default().push(file);
            } else if is_download(&name) && !is_zip {
                let fonts = folders
                    .entry(folder.clone())
                    .or_insert_with(|| LinkedFonts {
                        name: if folder.is_empty() {
                            path.last().map_or(self.name, String::as_str).to_string()
                        } else {
                            folder
                        },
                        files: Vec::new(),
                        licenses: Vec::new(),
                        is_folder: true,
                        size: Some(0),
                        page: self.page(),
                    });
                fonts.files.push((name, file_url(&entry.path)));
                fonts.size = fonts.size.zip(entry.size).map(|(a, b)| a + b);
            }
        }
        let mut found: Vec<LinkedFonts> = folders
            .into_iter()
            .filter(|(_, fonts)| fonts.files.len() <= MAX_FILES)
            .map(|(folder, mut fonts)| {
                // The nearest ones, in the same folder or in one around it.
                let mut place = folder.as_str();
                loop {
                    if let Some(texts) = licenses.get(place) {
                        fonts.licenses.clone_from(texts);
                        break;
                    }
                    if place.is_empty() {
                        break;
                    }
                    place = place.rsplit_once('/').map_or("", |(around, _)| around);
                }
                fonts
            })
            .collect();
        found.sort_by_key(|fonts| is_unlikely(&fonts.name));
        found.truncate(MAX_CHOICES);
        Ok(found)
    }
}

fn is_unlikely(name: &str) -> bool {
    name.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| UNLIKELY.contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_read_as_people_type_them() {
        let read = |link| read_link(link).map(|url| url.to_string()).ok();
        let inter = Some("https://github.com/rsms/inter".to_string());
        assert_eq!(read(" github.com/rsms/inter "), inter);
        assert_eq!(read("http://www.github.com/rsms/inter#readme"), inter);
        for wrong in ["", "inter", "file:///C:/fonts", "https://", "two words.com"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }
}
