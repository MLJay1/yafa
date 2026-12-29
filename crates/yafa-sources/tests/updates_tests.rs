//! Looking for new versions of installed fonts, with made-up answers of the sources.

use std::collections::HashMap;
use std::sync::Mutex;

use yafa_core::LicenseKind;
use yafa_sources::{
    BoxFuture, FileInfo, FontSourceOffer, HttpClient, HttpRequestHeaders, HttpResponse,
    InstalledVersion, ProviderKind, Result, SourceError, UpdateStatus, check_for_updates,
    upstream_version,
};

const GOOGLE_LIST: &str = "https://fonts.google.com/download/list?family=Inter";
const FONTSOURCE: &str = "https://api.fontsource.org/v1/fonts/inter";
const NERD_LATEST: &str = "https://github.com/ryanoasis/nerd-fonts/releases/latest";
const NERD_HACK: &str =
    "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/Hack.tar.xz";
const NERD_AGAVE: &str =
    "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/Agave.tar.xz";
const LIBRARY: &str = "https://fontlibrary.org/api/catalogue/crass/download";

/// 7 December 2026, 20:07:33.
const RELEASED: i64 = 1_796_674_053;

#[derive(Default)]
struct Web {
    bodies: HashMap<&'static str, String>,
    files: HashMap<&'static str, FileInfo>,
    asked: Mutex<Vec<String>>,
}

impl HttpClient for Web {
    fn get<'a>(
        &'a self,
        url: &'a str,
        _: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<HttpResponse>> {
        self.asked.lock().unwrap().push(url.to_string());
        let body = self.bodies.get(url);
        Box::pin(async move {
            Ok(HttpResponse {
                status: if body.is_some() { 200 } else { 404 },
                etag: None,
                last_modified: None,
                body: body.cloned().unwrap_or_default().into_bytes(),
            })
        })
    }

    fn file_info<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<FileInfo>> {
        self.asked.lock().unwrap().push(url.to_string());
        let host = "example.com".to_string();
        let info = self.files.get(url).cloned();
        Box::pin(async move { info.ok_or(SourceError::Unreachable { host }) })
    }
}

fn web() -> Web {
    let google = format!(
        r#")]}}'{{"manifest":{{"files":[],"fileRefs":[
            {{"filename":"OFL.txt","url":"https://example.com/v99/OFL.txt"}},
            {{"filename":"static/Inter-Bold.ttf","date":{{"seconds":{RELEASED},"nanos":1}},
              "url":"https://fonts.gstatic.com/s/inter/v21/abc.ttf"}},
            {{"filename":"Inter-VariableFont_wght.ttf","date":{{"seconds":5}},
              "url":"https://fonts.gstatic.com/s/inter/v21/def.ttf"}}]}}}}"#
    );
    let fontsource = r#"{"id":"inter","lastModified":"2026-12-02","version":"v21"}"#;
    let file = |url: &str, etag: Option<&str>| FileInfo {
        url: url.into(),
        etag: etag.map(String::from),
        last_modified: Some("Mon, 07 Dec 2026 20:07:33 GMT".into()),
        size: Some(1000),
    };
    let tag = "https://github.com/ryanoasis/nerd-fonts/releases/tag/v3.5.1";
    Web {
        bodies: HashMap::from([(GOOGLE_LIST, google), (FONTSOURCE, fontsource.into())]),
        files: HashMap::from([
            (NERD_LATEST, file(tag, None)),
            (NERD_HACK, file("https://example.com/signed", Some("x"))),
            (
                LIBRARY,
                file("https://example.com/crass.zip", Some("W/\"57-41\"")),
            ),
        ]),
        asked: Mutex::default(),
    }
}

fn font(provider: ProviderKind, url: &str) -> InstalledVersion {
    InstalledVersion {
        slug: "font".into(),
        offer: FontSourceOffer {
            provider,
            provider_font_id: "font".into(),
            license: LicenseKind::Ofl,
            license_url: None,
            homepage_url: None,
            is_variable: false,
            download_url: Some(url.into()),
            version: None,
            preview_font_url: None,
            styles: Vec::new(),
            missing_charsets: Vec::new(),
        },
        version: None,
        installed_at: None,
    }
}

async fn check(web: &Web, font: &InstalledVersion) -> UpdateStatus {
    let mut answers = check_for_updates(std::slice::from_ref(font), web).await;
    assert_eq!(answers.len(), 1);
    answers.remove(0)
}

#[tokio::test]
async fn every_source_tells_its_version() {
    let web = web();
    let folder = "https://cdn.jsdelivr.net/gh/blobject/agave@8c34d42/";
    let mut fontshare = font(ProviderKind::Fontshare, "https://api.fontshare.com/kihim");
    // Its downloads don't say anything.
    assert!(matches!(
        check(&web, &fontshare).await,
        UpdateStatus::Failed(_)
    ));
    fontshare.offer.version = Some("1.0".into());
    for (font, version, has_date) in [
        (font(ProviderKind::GoogleFonts, GOOGLE_LIST), "v21", true),
        (font(ProviderKind::Fontsource, FONTSOURCE), "v21", true),
        (font(ProviderKind::NerdFonts, NERD_HACK), "v3.5.1", true),
        (font(ProviderKind::FontLibrary, LIBRARY), "57-41", true),
        (font(ProviderKind::IndieFoundries, folder), folder, false),
        (fontshare, "1.0", false),
    ] {
        assert_eq!(upstream_version(&font.offer, &web).await.unwrap(), version);
        let with = |version: Option<&str>, installed_at| InstalledVersion {
            version: version.map(String::from),
            installed_at,
            ..font.clone()
        };
        let id = version.to_string();
        let provider = font.offer.provider.as_str();
        // The version decides, whatever the dates of the files are.
        let current = check(&web, &with(Some(version), Some(0))).await;
        assert_eq!(current, UpdateStatus::UpToDate(id.clone()), "{provider}");
        let old = check(&web, &with(Some("older"), Some(i64::MAX))).await;
        assert_eq!(old, UpdateStatus::Available(id.clone()), "{provider}");
        // Installed before versions were remembered.
        let old = check(&web, &with(None, Some(0))).await;
        let new = check(&web, &with(None, Some(RELEASED))).await;
        if has_date {
            assert_eq!(old, UpdateStatus::Available(id.clone()), "{provider}");
            assert_eq!(new, UpdateStatus::UpToDate(id.clone()), "{provider}");
        } else {
            assert_eq!(old, UpdateStatus::CannotTell(id.clone()), "{provider}");
        }
        let undated = check(&web, &with(None, None)).await;
        assert_eq!(undated, UpdateStatus::CannotTell(id), "{provider}");
    }
}

#[tokio::test]
async fn nerd_fonts_are_asked_once_and_problems_stay_with_their_font() {
    let web = web();
    let installed = |url| InstalledVersion {
        version: Some("v3.4.0".into()),
        ..font(ProviderKind::NerdFonts, url)
    };
    let fonts = [
        installed(NERD_HACK),
        font(
            ProviderKind::GoogleFonts,
            "https://fonts.google.com/download/list?family=Gone",
        ),
        installed(NERD_AGAVE),
    ];
    let answers = check_for_updates(&fonts, &web).await;
    let new = UpdateStatus::Available("v3.5.1".into());
    assert_eq!((&answers[0], &answers[2]), (&new, &new));
    assert!(matches!(&answers[1], UpdateStatus::Failed(reason) if reason.contains("404")));
    let asked = web.asked.lock().unwrap().clone();
    assert_eq!(asked.iter().filter(|url| *url == NERD_LATEST).count(), 1);
    assert_eq!(asked.len(), 2);

    let offline = Web::default();
    assert!(matches!(
        check(&offline, &fonts[0]).await,
        UpdateStatus::Failed(_)
    ));
    assert_eq!(upstream_version(&fonts[0].offer, &offline).await, None);
}
