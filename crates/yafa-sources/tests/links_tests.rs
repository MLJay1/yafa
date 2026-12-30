//! Finding and downloading the fonts behind a link, with made-up answers of GitHub.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use yafa_sources::{
    BoxFuture, FileInfo, HttpClient, HttpRequestHeaders, HttpResponse, Result, SourceError,
    download_linked, fonts_behind,
};

#[path = "../../yafa-core/tests/common/mod.rs"]
mod common;

const PROJECT: &str = "https://github.com/ada/readerly";
const LATEST: &str = "https://api.github.com/repos/ada/readerly/releases/latest";
const FILES: &str = "https://api.github.com/repos/ada/readerly/git/trees/HEAD?recursive=1";

/// Answers with 404 for everything it doesn't know.
#[derive(Default)]
struct Web {
    bodies: HashMap<String, Vec<u8>>,
    asked: Mutex<Vec<String>>,
}

impl Web {
    fn with<const N: usize>(answers: [(&str, &[u8]); N]) -> Self {
        let bodies = answers.map(|(url, body)| (url.to_string(), body.to_vec()));
        Self {
            bodies: bodies.into(),
            asked: Mutex::default(),
        }
    }

    async fn names(&self, link: &str) -> Vec<String> {
        let found = fonts_behind(link, self).await.unwrap();
        found.into_iter().map(|fonts| fonts.name).collect()
    }
}

impl HttpClient for Web {
    fn get<'a>(
        &'a self,
        url: &'a str,
        _: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<HttpResponse>> {
        self.asked.lock().unwrap().push(url.to_string());
        let body = self.bodies.get(url).cloned();
        Box::pin(async move {
            Ok(HttpResponse {
                status: if body.is_some() { 200 } else { 404 },
                etag: None,
                last_modified: None,
                body: body.unwrap_or_default(),
            })
        })
    }

    fn file_info<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<FileInfo>> {
        let host = "example.com".to_string();
        Box::pin(async move { Err(SourceError::Unreachable { host }) })
    }
}

#[tokio::test]
async fn the_most_likely_download_of_a_release_comes_first() {
    let asset = |name: &str| {
        format!(r#"{{"name":"{name}","size":5,"browser_download_url":"https://x.com/{name}"}}"#)
    };
    let assets = [
        "KF_Readerly.zip",
        "Readerly_Web.zip",
        "notes.txt",
        "Readerly.zip",
    ];
    let release = format!(r#"{{"assets":[{}]}}"#, assets.map(asset).join(","));
    let web = Web::with([(LATEST, release.as_bytes())]);
    let expected = ["Readerly.zip", "KF_Readerly.zip", "Readerly_Web.zip"];
    assert_eq!(web.names(PROJECT).await, expected);
    assert_eq!(web.names("github.com/ada/readerly.git").await, expected);
}

#[tokio::test]
async fn fonts_among_the_files_of_a_project_come_with_the_nearest_license() {
    let file = |path: &str| format!(r#"{{"path":"{path}","type":"blob","size":5}}"#);
    let files = [
        "LICENSE",
        "src/Draft.ttf",
        "fonts/serif/OFL.txt",
        "fonts/serif/A #1[wght].ttf",
        "fonts/serif/B.ttf",
        "fonts/web/A.woff2",
        "fonts/sans/C.otf",
    ];
    let tree = format!(r#"{{"tree":[{}]}}"#, files.map(file).join(","));
    let font = common::build_test_font(&common::TestFontSpec::default());
    let web = Web::with([
        (FILES, tree.as_bytes()),
        (
            "https://github.com/ada/readerly/raw/HEAD/fonts/serif/A%20%231%5Bwght%5D.ttf",
            &font,
        ),
        (
            "https://github.com/ada/readerly/raw/HEAD/fonts/serif/B.ttf",
            &font,
        ),
        (
            "https://github.com/ada/readerly/raw/HEAD/fonts/serif/OFL.txt",
            b"SIL Open Font License",
        ),
    ]);
    let found = fonts_behind(PROJECT, &web).await.unwrap();
    let names: Vec<&str> = found.iter().map(|fonts| fonts.name.as_str()).collect();
    assert_eq!(names, ["fonts/sans", "fonts/serif", "src"]);
    assert_eq!(found[0].licenses[0].0, "LICENSE");
    assert_eq!(found[1].font_count(), Some(2));

    let bundle = download_linked(&found[1], &web, &|_| {}).await.unwrap();
    let folder = bundle.unpacked(&BTreeSet::new()).unwrap();
    let mut files: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files.len(), 3, "{files:?}");
    assert!(files.contains(&"OFL.txt".to_string()), "{files:?}");
}

#[tokio::test]
async fn links_to_folders_and_files_lead_to_just_those() {
    let folder = "https://api.github.com/repos/ada/readerly/git/trees/main:fonts%2Fserif";
    let folder = format!("{folder}?recursive=1");
    let tree = br#"{"tree":[{"path":"A.ttf","type":"blob"}]}"#;
    let web = Web::with([(folder.as_str(), tree)]);
    let found = fonts_behind(&format!("{PROJECT}/tree/main/fonts/serif"), &web).await;
    let found = found.unwrap();
    assert_eq!(found[0].name, "serif");
    let file = format!("{PROJECT}/raw/main/fonts/serif/A.ttf");
    assert_eq!(found[0].id(), file);

    let silent = Web::default();
    let link = format!("{PROJECT}/blob/main/fonts/serif/A.ttf");
    let found = fonts_behind(&link, &silent).await.unwrap();
    assert_eq!((found[0].id(), found[0].name.as_str()), (&*file, "A.ttf"));
    let other = "https://example.com/get/Font%20One.zip?key=secret";
    let found = fonts_behind(other, &silent).await.unwrap();
    assert_eq!((found[0].id(), &*found[0].name), (other, "Font One.zip"));
    // The key is nobody else's business, and the page is kept in the library.
    assert_eq!(found[0].page, "https://example.com/");
    assert!(silent.asked.lock().unwrap().is_empty());
    assert!(fonts_behind(PROJECT, &silent).await.is_err());
}

#[tokio::test]
async fn a_web_page_is_not_taken_for_a_font() {
    let page = "https://example.com/fonts/readerly";
    let web = Web::with([(page, b"<!DOCTYPE html><html></html>")]);
    let found = fonts_behind(page, &web).await.unwrap();
    let problem = download_linked(&found[0], &web, &|_| {}).await.unwrap_err();
    assert!(problem.to_string().contains("web page"), "{problem}");
}
