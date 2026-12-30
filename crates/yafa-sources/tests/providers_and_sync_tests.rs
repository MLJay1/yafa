use std::collections::{BTreeSet, HashMap};
use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use yafa_core::{
    CacheDb, CollisionPolicy, FontStyle, FormatPreference, InstallFamily, LicenseKind,
    NerdFontVariant, YafaPaths, YafaState,
};
use yafa_sources::{
    BoxFuture, CatalogEntry, FontLibraryProvider, FontProvider, FontSourceOffer,
    FontSquirrelProvider, FontshareProvider, GoogleFontsProvider, HttpClient, HttpRequestHeaders,
    HttpResponse, IndieFoundriesProvider, InstallRequest, PreviewCache, ProviderFetchResult,
    ProviderKind, ProviderSyncStatus, Result, SyncOptions, install_offer, load_merged_catalog,
    sync_all_providers, sync_provider,
};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

#[derive(Clone, Default)]
struct MockHttp {
    responses: Arc<Mutex<HashMap<String, HttpResponse>>>,
    seen_headers: Arc<Mutex<Vec<(String, HttpRequestHeaders)>>>,
}

impl MockHttp {
    fn insert(&self, url: &str, resp: HttpResponse) {
        self.responses.lock().unwrap().insert(url.to_string(), resp);
    }

    fn calls(&self) -> Vec<(String, HttpRequestHeaders)> {
        self.seen_headers.lock().unwrap().clone()
    }
}

impl HttpClient for MockHttp {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<HttpResponse>> {
        let seen = self.seen_headers.clone();
        let map = self.responses.clone();
        Box::pin(async move {
            seen.lock()
                .unwrap()
                .push((url.to_string(), headers.clone()));
            let resp = map
                .lock()
                .unwrap()
                .get(url)
                .cloned()
                .unwrap_or(HttpResponse {
                    status: 404,
                    etag: None,
                    last_modified: None,
                    body: Vec::new(),
                });
            Ok(resp)
        })
    }
}

fn ok(body: impl Into<Vec<u8>>) -> HttpResponse {
    HttpResponse {
        status: 200,
        etag: None,
        last_modified: None,
        body: body.into(),
    }
}

fn offer(provider: ProviderKind, url: &str) -> FontSourceOffer {
    FontSourceOffer {
        provider,
        provider_font_id: "test".to_string(),
        license: LicenseKind::Ofl,
        license_url: None,
        homepage_url: None,
        is_variable: false,
        download_url: Some(url.to_string()),
        version: None,
        preview_font_url: None,
        styles: Vec::new(),
        missing_charsets: Vec::new(),
    }
}

static NO_EXTRAS: BTreeSet<NerdFontVariant> = BTreeSet::new();

fn request<'a>(offer: &'a FontSourceOffer, slug: &'a str, name: &'a str) -> InstallRequest<'a> {
    InstallRequest {
        offer,
        family: InstallFamily { slug, name },
        format_preference: FormatPreference::VariablePreferred,
        nerd_font_extras: &NO_EXTRAS,
    }
}

fn test_library() -> (tempfile::TempDir, YafaPaths, CacheDb) {
    let tmp = tempfile::TempDir::new().unwrap();
    let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
    paths.ensure_dirs().unwrap();
    let db = CacheDb::open(&paths.cache_db).unwrap();
    (tmp, paths, db)
}

fn library_files(paths: &YafaPaths, slug: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(paths.family_dir(slug))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn minimal_ttf(family: &str, subfamily: &str) -> Vec<u8> {
    let entries = [(1u16, family), (2u16, subfamily)];
    let mut string_data = Vec::new();
    let mut records = Vec::new();
    for (id, text) in entries {
        let off = string_data.len() as u16;
        for u in text.encode_utf16() {
            string_data.extend_from_slice(&u.to_be_bytes());
        }
        let len = string_data.len() as u16 - off;
        for v in [3u16, 1, 0x0409, id, len, off] {
            records.extend_from_slice(&v.to_be_bytes());
        }
    }
    let mut name = Vec::new();
    for v in [0u16, entries.len() as u16, 6 + records.len() as u16] {
        name.extend_from_slice(&v.to_be_bytes());
    }
    name.extend_from_slice(&records);
    name.extend_from_slice(&string_data);

    let mut head = vec![0u8; 54];
    head[0..2].copy_from_slice(&1u16.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());

    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes());
    os2[4..6].copy_from_slice(&400u16.to_be_bytes());
    os2[6..8].copy_from_slice(&5u16.to_be_bytes());
    os2[62..64].copy_from_slice(&0x0040u16.to_be_bytes());

    let tables = [
        (*b"OS/2", os2),
        (*b"glyf", vec![0, 0, 0, 0]),
        (*b"head", head),
        (*b"name", name),
    ];

    let mut out = Vec::new();
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    for v in [tables.len() as u16, 0, 0, 0] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut offset = (12 + 16 * tables.len()) as u32;
    let mut payloads = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&offset.to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let padded = (data.len() + 3) & !3;
        payloads.push((data, padded));
        offset += padded as u32;
    }
    for (data, padded) in payloads {
        out.extend_from_slice(data);
        out.resize(out.len() + (padded - data.len()), 0);
    }
    out
}

fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default();
        for (name, bytes) in entries {
            writer.start_file(*name, opts).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }
    buf.into_inner()
}

#[tokio::test]
async fn syncs_all_providers_and_handles_ttl_and_304() {
    let http = MockHttp::default();
    let gf_meta_url = "https://mock/gf/meta";
    let gf_csv_url = "https://mock/gf/tags.csv";
    let fs_url = "https://mock/fontshare";
    let sq_url = "https://mock/squirrel";

    http.insert(
        gf_meta_url,
        HttpResponse {
            status: 200,
            etag: Some("\"gf-v1\"".to_string()),
            last_modified: Some("Mon, 21 Dec 2026 00:00:00 GMT".to_string()),
            body: br#")]}'
{
  "familyMetadataList": [
    {
      "family": "Inter",
      "category": "Sans Serif",
      "designers": ["Rasmus Andersson"],
      "axes": [{"tag": "wght", "min": 100, "max": 900, "defaultValue": 400}],
      "fonts": {"400": {}, "700": {}, "400i": {}},
      "license": "OFL"
    },
    {
      "family": "Unlabeled",
      "category": "Serif",
      "fonts": {"400": {}},
      "isOpenSource": true
    }
  ]
}"#
            .to_vec(),
        },
    );
    http.insert(
        gf_csv_url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: b"Family,Group/Tag,Weight\nInter,/Expressive/Friendly,85\nInter,/Expressive/Modern,92\n".to_vec(),
        },
    );
    http.insert(
        fs_url,
        HttpResponse {
            status: 200,
            etag: Some("\"fs-v1\"".to_string()),
            last_modified: None,
            body: br#"{
  "fonts": [
    {
      "slug": "clash-display",
      "name": "Clash Display",
      "category": "Display",
      "foundry": {"name": "Indian Type Foundry"},
      "is_variable": true,
      "styles": [{"name": "Regular", "weight": {"weight": 400}, "is_italic": false, "is_variable": true}],
      "axes": [{"tag": "wght", "name": "Weight", "min": 200, "default": 400, "max": 700}]
    }
  ]
}"#
            .to_vec(),
        },
    );
    http.insert(
        sq_url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: br#"[
  {
    "family_name": "Open Sans",
    "family_urlname": "open-sans",
    "foundry_name": "Ascender Corporation",
    "classification": "Sans Serif"
  }
]"#
            .to_vec(),
        },
    );

    let gf = GoogleFontsProvider::with_urls(gf_meta_url, gf_csv_url);
    let fs_prov = FontshareProvider::with_url(fs_url);
    let sq = FontSquirrelProvider::with_url(sq_url);
    let indie = IndieFoundriesProvider::bundled();

    let providers: Vec<&dyn FontProvider> = vec![&gf, &fs_prov, &sq, &indie];
    let mut db = CacheDb::open_in_memory().unwrap();

    let outcomes = sync_all_providers(&providers, &http, &mut db, SyncOptions::default()).await;
    assert_eq!(outcomes.len(), 4);
    assert!(
        outcomes
            .iter()
            .all(|o| matches!(o.status, ProviderSyncStatus::Updated { count } if count >= 1))
    );

    let state = YafaState::default();
    let catalog = load_merged_catalog(&db, &state).unwrap();
    let inter = catalog.iter().find(|f| f.slug == "inter").unwrap();
    assert!(inter.is_variable);
    assert!(inter.tags.contains("friendly"));
    assert_eq!(inter.tag_weights.get("friendly"), Some(&85.0));
    assert!(inter.tags.contains("modern"));

    assert_eq!(inter.license, LicenseKind::Ofl);
    let unlabeled = catalog.iter().find(|f| f.slug == "unlabeled").unwrap();
    assert_eq!(unlabeled.license, LicenseKind::OpenSource);

    let clash = catalog.iter().find(|f| f.slug == "clash-display").unwrap();
    assert_eq!(clash.license, LicenseKind::ItfFree);

    assert!(catalog.iter().any(|f| f.slug == "open-sans"));
    assert!(catalog.iter().any(|f| f.slug == "league-spartan"));

    // Second sync within 7-day TTL skips all providers without hitting HTTP.
    let before_calls = http.calls().len();
    let skipped = sync_all_providers(&providers, &http, &mut db, SyncOptions::default()).await;
    assert!(
        skipped
            .iter()
            .all(|o| o.status == ProviderSyncStatus::SkippedFresh)
    );
    assert_eq!(http.calls().len(), before_calls);

    // Force refresh with 304 Not Modified sends stored ETag and preserves cached entries.
    http.insert(
        gf_meta_url,
        HttpResponse {
            status: 304,
            etag: None,
            last_modified: None,
            body: Vec::new(),
        },
    );
    let refreshed = sync_provider(
        &gf,
        &http,
        &mut db,
        SyncOptions {
            force_refresh: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(refreshed.status, ProviderSyncStatus::NotModified);
    let last_gf_call = http
        .calls()
        .into_iter()
        .rev()
        .find(|(u, _)| u == gf_meta_url)
        .unwrap();
    assert_eq!(last_gf_call.1.if_none_match.as_deref(), Some("\"gf-v1\""));
    assert!(
        load_merged_catalog(&db, &state)
            .unwrap()
            .iter()
            .any(|f| f.slug == "inter")
    );
}

#[tokio::test]
async fn install_offer_downloads_zip_and_ingests_into_library() {
    let tmp = tempfile::TempDir::new().unwrap();
    let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
    paths.ensure_dirs().unwrap();
    let db = CacheDb::open(&paths.cache_db).unwrap();

    let ttf = minimal_ttf("Mock Sans", "Regular");
    let zip_bytes = build_zip(&[
        ("MockSans-Regular.ttf", &ttf),
        ("OFL.txt", b"SIL Open Font License, Version 1.1"),
    ]);

    let http = MockHttp::default();
    let url = "https://mock/download/mock-sans.zip";
    http.insert(
        url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: zip_bytes,
        },
    );

    let offer = FontSourceOffer {
        provider: ProviderKind::Fontshare,
        provider_font_id: "mock-sans".to_string(),
        license: LicenseKind::Ofl,
        license_url: None,
        homepage_url: None,
        is_variable: false,
        download_url: Some(url.to_string()),
        version: None,
        preview_font_url: None,
        styles: Vec::new(),
        missing_charsets: Vec::new(),
    };

    let report = install_offer(
        &request(&offer, "mock-sans", "Mock Sans"),
        &http,
        &paths,
        &db,
    )
    .await
    .expect("install offer");
    assert_eq!(report.installed_files.len(), 1);
    assert!(
        paths
            .family_dir("mock-sans")
            .join("MockSans-Regular.ttf")
            .is_file()
    );
    assert!(paths.family_dir("mock-sans").join("OFL.txt").is_file());
}

#[tokio::test]
async fn installs_google_fonts_download_list_manifest_and_rejects_html() {
    use yafa_core::FamilyManifest;
    use yafa_sources::{download_offer_bundle, ingest_downloaded_bundle};

    let tmp = tempfile::TempDir::new().unwrap();
    let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
    paths.ensure_dirs().unwrap();
    let db = CacheDb::open(&paths.cache_db).unwrap();

    let ttf = minimal_ttf("Fontdiner Swanky", "Regular");
    let http = MockHttp::default();
    let list_url = "https://fonts.google.com/download/list?family=Fontdiner+Swanky";
    let ttf_url = "https://fonts.gstatic.com/s/fontdinerswanky/v24/FontdinerSwanky-Regular.ttf";

    http.insert(
        list_url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: format!(
                r#")]}}'
{{
  "zipName": "Fontdiner_Swanky.zip",
  "manifest": {{
    "files": [
      {{"filename": "LICENSE.txt", "contents": "Apache License Version 2.0"}}
    ],
    "fileRefs": [
      {{"filename": "FontdinerSwanky-Regular.ttf", "url": "{ttf_url}"}}
    ]
  }}
}}"#
            )
            .into_bytes(),
        },
    );
    http.insert(
        ttf_url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: ttf,
        },
    );

    let offer = FontSourceOffer {
        provider: ProviderKind::GoogleFonts,
        provider_font_id: "fontdiner-swanky".to_string(),
        license: LicenseKind::Apache,
        license_url: None,
        homepage_url: Some("https://fonts.google.com/specimen/Fontdiner+Swanky".to_string()),
        is_variable: false,
        download_url: Some(list_url.to_string()),
        version: None,
        preview_font_url: None,
        styles: Vec::new(),
        missing_charsets: Vec::new(),
    };

    let bundle = download_offer_bundle(
        &request(&offer, "fontdiner-swanky", "Fontdiner Swanky"),
        &http,
        &|_| {},
    )
    .await
    .expect("download gf manifest bundle");
    let report = ingest_downloaded_bundle(
        &bundle,
        &request(&offer, "fontdiner-swanky", "Fontdiner Swanky"),
        &paths,
        &db,
        None,
    )
    .expect("ingest gf bundle");
    assert_eq!(report.installed_files.len(), 1);
    assert!(
        paths
            .family_dir("fontdiner-swanky")
            .join("FontdinerSwanky-Regular.ttf")
            .is_file()
    );
    assert!(
        paths
            .family_dir("fontdiner-swanky")
            .join("LICENSE.txt")
            .is_file()
    );
    let manifest = FamilyManifest::load(&paths.family_manifest("fontdiner-swanky")).unwrap();
    assert_eq!(
        manifest.source_url.as_deref(),
        Some("https://fonts.google.com/specimen/Fontdiner+Swanky")
    );

    // Reject HTML error pages cleanly instead of reporting 0 installed files.
    let html_url = "https://mock/legacy-html-page";
    http.insert(
        html_url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: b"<!DOCTYPE html><html><body>Google Fonts</body></html>".to_vec(),
        },
    );
    let html_offer = FontSourceOffer {
        download_url: Some(html_url.to_string()),
        ..offer
    };
    let err = download_offer_bundle(&request(&html_offer, "x", "X"), &http, &|_| {})
        .await
        .expect_err("HTML payload must fail");
    assert!(err.to_string().contains("web page"));
}

#[tokio::test]
async fn fontshare_paginates_parses_tags_foundry_and_canonicalizes() {
    let http = MockHttp::default();
    let page1 = "https://mock/fs?limit=1";
    let page2 = "https://mock/fs?limit=1&offset=1";

    http.insert(
        page1,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: br#"{
  "has_more": true,
  "fonts": [{
    "slug": "satoshi",
    "name": "Satoshi",
    "category": "Sans",
    "publisher": {"name": "Indian Type Foundry"},
    "font_tags": [{"name": "Grotesque"}, {"name": "Clean"}],
    "views": 42000,
    "inserted_at": "2022-03-10T10:00:00Z",
    "styles": [{
      "default": true,
      "file": "//cdn.fontshare.com/wf/satoshi-regular",
      "weight": {"label": "Regular", "number": 400},
      "is_italic": false,
      "is_variable": false
    }]
  }]
}"#
            .to_vec(),
        },
    );
    http.insert(
        page2,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: br#"{
  "has_more": false,
  "fonts": [{
    "slug": "zodiak",
    "name": "Zodiak",
    "category": "Serif",
    "publisher": {"name": "Indian Type Foundry"},
    "font_tags": [{"name": "Magazines"}, {"name": "Editorial"}],
    "views": 12000,
    "inserted_at": "2023-08-01T10:00:00Z",
    "styles": []
  }]
}"#
            .to_vec(),
        },
    );

    let fs_prov = FontshareProvider::with_url(page1);
    let mut db = CacheDb::open_in_memory().unwrap();
    let outcome = sync_provider(&fs_prov, &http, &mut db, SyncOptions::default())
        .await
        .unwrap();
    assert_eq!(outcome.status, ProviderSyncStatus::Updated { count: 2 });

    let catalog = load_merged_catalog(&db, &YafaState::default()).unwrap();
    let satoshi = catalog.iter().find(|f| f.slug == "satoshi").unwrap();
    assert_eq!(satoshi.foundry.as_deref(), Some("Indian Type Foundry"));
    // The more popular one of two.
    assert_eq!(satoshi.popularity_score, Some(1.0));
    assert_eq!(satoshi.date_added.as_deref(), Some("2022-03-10"));
    assert_eq!(
        satoshi.primary_source.preview_font_url.as_deref(),
        Some("https://cdn.fontshare.com/wf/satoshi-regular.ttf")
    );
    assert!(satoshi.tags.contains("sans-serif"));
    assert!(satoshi.tags.contains("modern"));
}

#[test]
fn google_fonts_4_column_quoted_csv_parses_expressive_tags_and_skips_quality() {
    use yafa_sources::providers::google_fonts::parse_tags_csv;

    let csv = concat!(
        "ABeeZee,,/Expressive/Playful,81\n",
        "ABeeZee,,/Expressive/Loud,3\n",
        "ABeeZee,,/Quality/Wordspace,90\n",
        "Roboto,\"wdth,wght@100,400\",/Expressive/Futuristic,92\n",
        "Roboto,\"wdth,wght@100,400\",/Sans/Neo Grotesque,75\n",
    );

    let parsed = parse_tags_csv(csv);
    let abeezee = parsed.get("abeezee").expect("abeezee tags");
    assert!(abeezee.iter().any(|(t, _)| t == "playful"));
    assert!(
        !abeezee.iter().any(|(t, _)| t == "loud"),
        "weight < 50 should be ignored"
    );
    assert!(
        !abeezee.iter().any(|(t, _)| t == "wordspace"),
        "/Quality/* metrics should be skipped"
    );

    let roboto = parsed.get("roboto").expect("roboto tags");
    assert!(roboto.iter().any(|(t, _)| t == "futuristic"));
    assert!(roboto.iter().any(|(t, _)| t == "neo-grotesque"));
}

#[tokio::test]
async fn fontsource_and_nerd_fonts_providers_parse_and_preview_cache_rejects_html() {
    use yafa_sources::{FontsourceProvider, NerdFontsProvider, PreviewCache};

    let http = MockHttp::default();
    let fsrc_url = "https://mock/fontsource/fonts";
    let nf_url = "https://mock/nerdfonts/fonts.json";

    http.insert(
        fsrc_url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: br#"[
  {
    "id": "0xproto",
    "family": "0xProto",
    "subsets": ["latin"],
    "weights": [400, 700],
    "styles": ["normal", "italic"],
    "defSubset": "latin",
    "variable": false,
    "lastModified": "2026-01-16",
    "category": "monospace",
    "license": "OFL-1.1",
    "type": "other"
  },
  {
    "id": "roboto",
    "family": "Roboto",
    "subsets": ["latin"],
    "weights": [400],
    "styles": ["normal"],
    "defSubset": "latin",
    "variable": true,
    "category": "sans-serif",
    "license": "Apache-2.0",
    "type": "google"
  }
]"#
            .to_vec(),
        },
    );

    http.insert(
        nf_url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: br#"{
  "fonts": [{
    "unpatchedName": "IBM 3270",
    "patchedName": "3270",
    "folderName": "3270",
    "licenseId": "BSD-3-Clause",
    "imagePreviewFontSource": "3270/3270-Regular.ttf",
    "isMonospaced": true,
    "description": "Derived from x3270 with high nostalgic retro value"
  }, {
    "unpatchedName": "Monofur",
    "patchedName": "Monofur",
    "folderName": "Monofur",
    "licenseId": "LicenseRef-Monofur",
    "imagePreviewFontSource": "Monofur/Regular.ttf",
    "isMonospaced": true,
    "description": "Rounded"
  }]
}"#
            .to_vec(),
        },
    );

    let fsrc = FontsourceProvider::with_url(fsrc_url);
    let nf = NerdFontsProvider::with_url(nf_url);
    let mut db = CacheDb::open_in_memory().unwrap();
    let outcomes = sync_all_providers(&[&fsrc, &nf], &http, &mut db, SyncOptions::default()).await;
    assert_eq!(outcomes.len(), 2);

    let catalog = load_merged_catalog(&db, &YafaState::default()).unwrap();
    // Google-typed entry inside Fontsource is filtered out so GoogleFontsProvider owns it.
    assert!(catalog.iter().all(|f| f.slug != "roboto"));
    let proto = catalog.iter().find(|f| f.slug == "0xproto").unwrap();
    assert!(proto.tags.contains("monospace"));
    assert!(proto.tags.contains("coding"));
    assert_eq!(
        proto.primary_source.preview_font_url.as_deref(),
        Some("https://cdn.jsdelivr.net/fontsource/fonts/0xproto@latest/latin-400-normal.ttf")
    );

    // Unrecognized licenses stay unknown instead of being presented as OFL.
    let monofur = catalog.iter().find(|f| f.name.contains("Monofur")).unwrap();
    assert_eq!(monofur.license, LicenseKind::Unknown);

    let nf_3270 = catalog.iter().find(|f| f.slug == "3270-nerd-font").unwrap();
    assert_eq!(nf_3270.license, LicenseKind::OpenSource);
    assert!(nf_3270.tags.contains("coding"));
    assert!(nf_3270.tags.contains("vintage"));
    assert!(
        nf_3270
            .primary_source
            .preview_font_url
            .as_deref()
            .unwrap()
            .ends_with("/3270/3270-Regular.ttf")
    );

    // PreviewCache rejects HTML responses instead of caching broken font files.
    let tmp = tempfile::TempDir::new().unwrap();
    let cache = PreviewCache::from_mb(tmp.path().join("previews"), 10);
    let bad_url = "https://mock/bad-preview.ttf";
    http.insert(
        bad_url,
        HttpResponse {
            status: 200,
            etag: None,
            last_modified: None,
            body: b"<!DOCTYPE html><html>404</html>".to_vec(),
        },
    );
    let err = cache.get_or_fetch_preview(bad_url, &http).await;
    assert!(err.is_err());
    assert_eq!(cache.total_bytes(), 0);
}

#[test]
fn fontshare_reads_the_current_axis_names_and_licenses_and_skips_odd_entries() {
    use yafa_sources::providers::fontshare::parse_fontshare_json;

    let entries = parse_fontshare_json(
        r#"{"has_more": false, "fonts": [
          {"slug": "technor", "name": "Technor", "category": "Sans", "publisher": null,
           "designers": [{"name": "Someone"}], "license_type": "itf_ffl",
           "axes": [{"name": "wght", "property": "wght", "range_default": 340.0,
                     "range_left": 200.0, "range_right": 900.0}],
           "styles": [{"file": "//cdn.fontshare.com/wf/A/B/C", "default": true, "is_italic": false,
                       "is_variable": true,
                       "weight": {"label": "Variable", "number": 1, "weight": 0}}]},
          {"slug": "open", "name": "Open", "license_type": "sil_ofl"},
          {"slug": "new", "name": "New", "license_type": "something_else"},
          {"slug": "odd", "name": 7}
        ]}"#,
    )
    .unwrap();

    assert_eq!(entries.len(), 3);
    let technor = &entries[0];
    assert_eq!(technor.axes[0].tag, "wght");
    assert_eq!(technor.axes[0].min_value, 200.0);
    assert_eq!(technor.axes[0].default_value, 340.0);
    assert_eq!(technor.axes[0].max_value, 900.0);
    assert_eq!(technor.styles[0].weight, 400);
    let licenses: Vec<_> = entries.iter().map(|e| e.license).collect();
    assert_eq!(
        licenses,
        [LicenseKind::ItfFree, LicenseKind::Ofl, LicenseKind::Unknown]
    );
}

#[tokio::test]
async fn unusable_lists_are_errors_and_keep_the_last_good_catalog() {
    let http = MockHttp::default();
    let url = "https://mock/squirrel";
    let provider = FontSquirrelProvider::with_url(url);
    let mut db = CacheDb::open_in_memory().unwrap();
    let force = SyncOptions {
        force_refresh: true,
        ..Default::default()
    };

    http.insert(
        url,
        ok(r#"[{"family_name": "Good", "family_urlname": "good"}]"#),
    );
    sync_provider(&provider, &http, &mut db, force)
        .await
        .unwrap();

    for (body, expected) in [
        ("[]", "empty"),
        (
            r#"[{"renamed": "a"}, {"renamed": "b"}]"#,
            "2 of 2 fonts are unreadable",
        ),
        ("<html>", "unexpected data format"),
    ] {
        http.insert(url, ok(body));
        let err = sync_provider(&provider, &http, &mut db, force)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains(expected), "{err}");
    }
    http.insert(
        url,
        HttpResponse {
            status: 503,
            ..ok("")
        },
    );
    let err = sync_provider(&provider, &http, &mut db, force)
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "mock answered with error 503");
    assert_eq!(db.list_catalog_entries().unwrap().len(), 1);
}

#[test]
fn google_previews_work_without_a_regular_weight_and_offer_the_variable_font() {
    use yafa_sources::providers::google_fonts::parse_metadata_json;

    let entries = parse_metadata_json(
        r#"{"familyMetadataList": [
          {"family": "Buda", "subsets": ["menu", "latin", "cyrillic-ext"], "fonts": {"300": {}}},
          {"family": "Molle", "fonts": {"400i": {}}},
          {"family": "Dosis", "fonts": {"200": {}, "400": {}},
           "axes": [{"tag": "wght", "min": 200, "max": 800, "defaultValue": 400}]}
        ]}"#,
    )
    .unwrap();
    let scripts: Vec<_> = entries[0].scripts.iter().collect();
    assert_eq!(scripts, ["cyrillic", "latin"]);
    let preview = |i: usize| entries[i].preview_font_url.as_deref().unwrap();
    assert!(preview(0).ends_with("family=Buda:wght@300"));
    assert!(preview(1).ends_with("family=Molle:ital,wght@1,400"));
    assert!(preview(2).ends_with("family=Dosis:wght@400"));

    let variable: Vec<_> = entries[2].styles.iter().filter(|s| s.is_variable).collect();
    assert_eq!(variable.len(), 1);
    assert_eq!(variable[0].style, FontStyle::Normal);
    assert_eq!(
        variable[0].download_url.as_deref(),
        Some("https://fonts.google.com/download/list?family=Dosis#variable")
    );
}

/// A Google Fonts family with a variable build, two fixed weights and an inline license.
fn mock_google_family(http: &MockHttp) -> FontSourceOffer {
    let list_url = "https://fonts.google.com/download/list?family=Dosis";
    let file = |name: &str| {
        let url = format!("https://fonts.gstatic.com/{name}");
        http.insert(&url, ok(minimal_ttf("Dosis", name)));
        format!(r#"{{"filename": "{name}", "url": "{url}"}}"#)
    };
    let refs = [
        file("Dosis-VariableFont_wght.ttf"),
        file("static/Dosis-Bold.ttf"),
        file("static/Dosis-Light.ttf"),
    ]
    .join(",");
    http.insert(
        list_url,
        ok(format!(
            ")]}}'\n{{\"manifest\": {{\"files\": [{{\"filename\": \"OFL.txt\", \"contents\": \"SIL Open Font License\"}}], \"fileRefs\": [{refs}]}}}}"
        )),
    );
    offer(ProviderKind::GoogleFonts, list_url)
}

#[tokio::test]
async fn google_install_follows_the_format_preference() {
    let http = MockHttp::default();
    let offer = mock_google_family(&http);

    for (preference, expected) in [
        (
            FormatPreference::VariablePreferred,
            vec!["Dosis-VariableFont_wght.ttf"],
        ),
        (
            FormatPreference::StaticPreferred,
            vec!["Dosis-Bold.ttf", "Dosis-Light.ttf"],
        ),
    ] {
        let (_tmp, paths, db) = test_library();
        let request = InstallRequest {
            format_preference: preference,
            ..request(&offer, "dosis", "Dosis")
        };
        install_offer(&request, &http, &paths, &db).await.unwrap();
        let fonts: Vec<String> = library_files(&paths, "dosis")
            .into_iter()
            .filter(|name| name.ends_with(".ttf"))
            .collect();
        assert_eq!(fonts, expected);
    }
}

#[tokio::test]
async fn previews_of_the_variable_style_come_from_the_download_list() {
    let http = MockHttp::default();
    mock_google_family(&http);
    let tmp = tempfile::TempDir::new().unwrap();
    let cache = yafa_sources::PreviewCache::from_mb(tmp.path().to_path_buf(), 10);

    let list = "https://fonts.google.com/download/list?family=Dosis";
    let path = cache
        .get_or_fetch_preview(&format!("{list}#variable"), &http)
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(path).unwrap(),
        minimal_ttf("Dosis", "Dosis-VariableFont_wght.ttf")
    );
    // There is no italic, and the upright one must not be shown in its place.
    let err = cache
        .get_or_fetch_preview(&format!("{list}#variable-italic"), &http)
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "no variable font available");
}

fn build_tar_xz(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let encoder =
        lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
    let mut tar = tar::Builder::new(encoder);
    for (name, bytes) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        tar.append_data(&mut header, name, bytes.as_slice())
            .unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

#[tokio::test]
async fn nerd_fonts_install_as_one_family_without_the_extra_builds() {
    let font = |family: &str| minimal_ttf(family, "Regular");
    let http = MockHttp::default();
    let url = "https://mock/JetBrainsMono.tar.xz";
    http.insert(
        url,
        ok(build_tar_xz(&[
            (
                "JetBrainsMonoNerdFont-Regular.ttf",
                font("JetBrainsMono Nerd Font"),
            ),
            (
                "JetBrainsMonoNLNerdFont-Regular.ttf",
                font("JetBrainsMonoNL Nerd Font"),
            ),
            (
                "JetBrainsMonoNerdFontMono-Regular.ttf",
                font("JetBrainsMono Nerd Font Mono"),
            ),
            (
                "JetBrainsMonoNerdFontPropo-Regular.ttf",
                font("JetBrainsMono Nerd Font Propo"),
            ),
            ("OFL.txt", b"SIL Open Font License, Version 1.1".to_vec()),
        ])),
    );
    let offer = offer(ProviderKind::NerdFonts, url);

    let slug = "jetbrainsmono-nerd-font";
    let (_tmp, paths, db) = test_library();
    let report = install_offer(
        &request(&offer, slug, "JetBrainsMono Nerd Font"),
        &http,
        &paths,
        &db,
    )
    .await
    .unwrap();
    assert_eq!(report.touched_families, BTreeSet::from([slug.to_string()]));
    let files = library_files(&paths, slug);
    assert!(files.contains(&"JetBrainsMonoNerdFont-Regular.ttf".to_string()));
    assert!(files.contains(&"JetBrainsMonoNLNerdFont-Regular.ttf".to_string()));
    assert!(files.contains(&"OFL.txt".to_string()));
    assert!(
        !files
            .iter()
            .any(|f| f.contains("FontMono") || f.contains("FontPropo"))
    );

    let (_tmp, paths, db) = test_library();
    let extras = BTreeSet::from([NerdFontVariant::Mono]);
    let request = InstallRequest {
        nerd_font_extras: &extras,
        ..request(&offer, slug, "JetBrainsMono Nerd Font")
    };
    install_offer(&request, &http, &paths, &db).await.unwrap();
    let files = library_files(&paths, slug);
    assert!(files.contains(&"JetBrainsMonoNerdFontMono-Regular.ttf".to_string()));
    assert!(!files.iter().any(|f| f.contains("FontPropo")));
}

#[tokio::test]
async fn an_incomplete_fontsource_download_fails_instead_of_installing_half() {
    let http = MockHttp::default();
    let url = "https://api.fontsource.org/v1/fonts/half";
    http.insert(
        url,
        ok(r#"{"id": "half", "defSubset": "latin", "variants": {
            "400": {"normal": {"latin": {"url": {"ttf": "https://mock/400.ttf"}}}},
            "700": {"normal": {"latin": {"url": {"ttf": "https://mock/700.ttf"}}}}
        }}"#),
    );
    http.insert("https://mock/400.ttf", ok(minimal_ttf("Half", "Regular")));

    let offer = offer(ProviderKind::Fontsource, url);
    let (_tmp, paths, db) = test_library();
    let request = request(&offer, "half", "Half");
    let err = install_offer(&request, &http, &paths, &db)
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "mock answered with error 404");
    assert!(!paths.family_dir("half").exists());

    http.insert("https://mock/700.ttf", ok(minimal_ttf("Half", "Bold")));
    install_offer(&request, &http, &paths, &db).await.unwrap();
    assert!(library_files(&paths, "half").contains(&"half-700-normal.ttf".to_string()));
}

#[tokio::test]
async fn installing_a_font_that_is_already_there_names_the_family_holding_it() {
    let http = MockHttp::default();
    let url = "https://mock/font.ttf";
    http.insert(url, ok(minimal_ttf("Same Font", "Regular")));
    let offer = offer(ProviderKind::FontSquirrel, url);
    let (_tmp, paths, mut db) = test_library();

    let first = request(&offer, "same-font", "Same Font");
    install_offer(&first, &http, &paths, &db).await.unwrap();
    let mut state = YafaState::default();
    yafa_core::reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

    let second = request(&offer, "other-name", "Other Name");
    let report = install_offer(&second, &http, &paths, &db).await.unwrap();
    assert!(report.installed_files.is_empty());
    assert_eq!(
        report.duplicate_families,
        BTreeSet::from(["same-font".to_string()])
    );
    assert!(!paths.family_dir("other-name").exists());
}

#[tokio::test]
async fn fontsource_fonts_without_a_file_list_are_found_by_address() {
    let http = MockHttp::default();
    let url = "https://api.fontsource.org/v1/fonts/listless";
    http.insert(
        url,
        ok(r#"{"id": "listless", "defSubset": "latin", "variants": {},
               "weights": [400, 700], "styles": ["normal", "italic"]}"#),
    );
    let file =
        |name: &str| format!("https://cdn.jsdelivr.net/fontsource/fonts/listless@latest/{name}");
    http.insert(
        &file("latin-400-normal.ttf"),
        ok(minimal_ttf("Listless", "Regular")),
    );
    http.insert(
        &file("latin-700-normal.ttf"),
        ok(minimal_ttf("Listless", "Bold")),
    );

    // The italics don't exist, neither as TTF nor as WOFF2.
    let offer = offer(ProviderKind::Fontsource, url);
    let (_tmp, paths, db) = test_library();
    let request = request(&offer, "listless", "Listless");
    let report = install_offer(&request, &http, &paths, &db).await.unwrap();
    assert_eq!(report.installed_files.len(), 2);
    let tried: Vec<String> = http.calls().into_iter().map(|(url, _)| url).collect();
    assert!(tried.contains(&file("latin-400-italic.woff2")));

    // A file that is there but unusable is an error, not a missing style.
    http.insert(&file("latin-400-italic.woff2"), ok(b"wOF2 broken".to_vec()));
    let (_tmp, paths, db) = test_library();
    let err = install_offer(&request, &http, &paths, &db)
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "the web font is damaged");
}

#[tokio::test]
async fn copies_meant_for_websites_are_left_out() {
    let http = MockHttp::default();
    let url = "https://mock/sporting.zip";
    let desktop = minimal_ttf("Sporting", "Bold");
    let web = minimal_ttf("Sporting Web", "Bold");
    http.insert(
        url,
        ok(build_zip(&[
            ("Sporting-main/fonts/Sporting-Bold.ttf", &desktop),
            ("Sporting-main/webfonts/Bold/Sporting-Bold_web.ttf", &web),
        ])),
    );
    let offer = offer(ProviderKind::IndieFoundries, url);
    let (_tmp, paths, db) = test_library();
    let request = request(&offer, "sporting", "Sporting");
    let report = install_offer(&request, &http, &paths, &db).await.unwrap();
    assert_eq!(report.installed_files.len(), 1);
    assert!(library_files(&paths, "sporting").contains(&"Sporting-Bold.ttf".to_string()));
}

async fn fetch(provider: &dyn FontProvider, http: &MockHttp) -> Vec<CatalogEntry> {
    let headers = HttpRequestHeaders::default();
    match provider.fetch_catalog(http, &headers).await.unwrap() {
        ProviderFetchResult::Updated { entries, .. } => entries,
        ProviderFetchResult::NotModified => panic!("nothing was cached"),
    }
}

#[tokio::test]
async fn font_library_lists_all_pages_and_previews_the_regular_style() {
    let http = MockHttp::default();
    let page = |number: usize, families: &str| {
        let url = format!("https://fl.test/api/catalogue?page={number}&limit=60&order=name");
        let body = format!(r#"{{"page":{number},"total":61,"families":[{families}]}}"#);
        http.insert(&url, ok(body));
    };
    page(
        1,
        r#"{"family_name":"Old Standard Plus","project_name":"old-standard-plus",
            "category":"Serif","license":"OFL (SIL Open Font License)",
            "license_url":"http://scripts.sil.org/OFL","font_count":3,
            "created_at":"2026-12-26T13:15:56.346Z",
            "designer":"Alexey Kryukov <someone@example.org>"},
           {"family_name":"Odd","project_name":"../odd","license":"CC-0"}"#,
    );
    page(
        2,
        r#"{"family_name":"Arrows","project_name":"arrows","category":"Dingbat",
            "license":"Freeware","license_url":"","font_count":1,"designer":null}"#,
    );

    let entries = fetch(&FontLibraryProvider::with_url("https://fl.test"), &http).await;
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Old Standard Plus", "Arrows"]);
    let [serif, arrows] = &entries[..] else {
        unreachable!()
    };
    assert_eq!(serif.provider, ProviderKind::FontLibrary);
    assert_eq!(serif.license, LicenseKind::Ofl);
    assert_eq!(serif.designer.as_deref(), Some("Alexey Kryukov"));
    assert_eq!(serif.date_added.as_deref(), Some("2026-12-26"));
    assert_eq!(serif.styles.len(), 3);
    assert_eq!(
        serif.download_url.as_deref(),
        Some("https://fl.test/api/catalogue/old-standard-plus/download")
    );
    assert_eq!(arrows.license, LicenseKind::Unknown);
    assert_eq!(arrows.license_url, None);
    assert!(arrows.scripts.is_empty());

    // Its stylesheet starts with other styles and has addresses without the site.
    http.insert(
        "https://fl.test/face/old-standard-plus",
        ok(r#"
@font-face { font-family: "Old"; font-style: normal; font-weight: bold;
  src: url("/assets/bold.otf") format("opentype"); }
@font-face { font-family: "Old"; font-style: italic; font-weight: normal;
  src: url("/assets/italic.otf") format("opentype"); }
@font-face { font-family: "Old"; font-style: normal; font-weight: normal;
  src: url("/assets/regular.otf") format("opentype"); }"#),
    );
    let font = minimal_ttf("Old Standard Plus", "Regular");
    http.insert("https://fl.test/assets/regular.otf", ok(font.clone()));
    let tmp = tempfile::TempDir::new().unwrap();
    let cache = PreviewCache::from_mb(tmp.path().to_path_buf(), 1);
    let preview = cache
        .get_or_fetch_preview(serif.preview_font_url.as_deref().unwrap(), &http)
        .await
        .unwrap();
    assert_eq!(std::fs::read(preview).unwrap(), font);
}

#[tokio::test]
async fn the_bundled_foundry_catalog_is_complete_and_used_offline() {
    let http = MockHttp::default();
    // Nothing answers at the address of the latest version.
    let entries = fetch(&IndieFoundriesProvider::new(), &http).await;
    assert_eq!(http.calls().len(), 1);
    assert!(entries.len() >= 80, "{}", entries.len());

    let mut slugs = BTreeSet::new();
    for entry in &entries {
        let name = &entry.name;
        assert!(slugs.insert(&entry.slug), "{name} is there twice");
        assert!(entry.license.is_commercial_safe(), "{name}");
        assert!(entry.tags.len() >= 2, "{name}: {:?}", entry.tags);
        assert!(!entry.scripts.is_empty(), "{name}");
        assert!(entry.preview_font_url.is_some(), "{name}");
        let folder = entry.download_url.as_deref().unwrap();
        assert!(folder.starts_with("https://") && folder.ends_with('/'));
        assert!(entry.license_url.as_deref().unwrap().starts_with(folder));
        assert!(!entry.styles.is_empty(), "{name}");
        for style in &entry.styles {
            assert!(style.download_url.as_deref().unwrap().starts_with(folder));
        }
        assert_eq!(entry.is_variable, !entry.axes.is_empty(), "{name}");
    }
}

#[tokio::test]
async fn foundry_fonts_are_installed_file_by_file_with_their_license() {
    let folder = "https://cdn.test/gh/someone/sample@1234/";
    let catalog = format!(
        r#"[{{"name":"Sample","foundry":"Someone","license":"ofl","homepage":"https://someone.test",
              "tags":["serif"],"scripts":["latin"],"base":"{folder}","license_file":"OFL.txt",
              "axes":[{{"tag":"wght","min_value":100,"default_value":400,"max_value":900}}],
              "styles":[
                {{"name":"Regular","weight":400,"style":"normal","file":"ttf/Sample-Regular.ttf"}},
                {{"name":"Bold","weight":700,"style":"normal","file":"ttf/Sample-Bold.ttf"}},
                {{"name":"Variable","weight":400,"style":"normal","variable":true,
                  "file":"variable/Sample%5Bwght%5D.ttf"}}]}},
            {{"name":"Unsafe","foundry":"Someone","license":"ofl","homepage":"","tags":[],
              "scripts":[],"base":"http://cdn.test/","styles":[]}}]"#
    );
    let http = MockHttp::default();
    http.insert("https://catalog.test", ok(catalog));
    let font = |name| ok(minimal_ttf("Sample", name));
    http.insert(&format!("{folder}ttf/Sample-Regular.ttf"), font("Regular"));
    http.insert(&format!("{folder}ttf/Sample-Bold.ttf"), font("Bold"));
    http.insert(
        &format!("{folder}variable/Sample%5Bwght%5D.ttf"),
        font("Variable"),
    );
    http.insert(&format!("{folder}OFL.txt"), ok("SIL Open Font License"));

    let provider = IndieFoundriesProvider::with_url("https://catalog.test");
    let entries = fetch(&provider, &http).await;
    assert_eq!(entries.len(), 1);
    let offer = FontSourceOffer::from(&entries[0]);
    assert!(offer.is_variable);
    assert_eq!(
        offer.preview_font_url.as_deref(),
        Some(format!("{folder}ttf/Sample-Regular.ttf").as_str())
    );

    for (preference, expected) in [
        (
            FormatPreference::VariablePreferred,
            vec!["Sample[wght].ttf"],
        ),
        (
            FormatPreference::StaticPreferred,
            vec!["Sample-Bold.ttf", "Sample-Regular.ttf"],
        ),
    ] {
        let (_tmp, paths, db) = test_library();
        let request = InstallRequest {
            format_preference: preference,
            ..request(&offer, "sample", "Sample")
        };
        install_offer(&request, &http, &paths, &db).await.unwrap();
        let files = library_files(&paths, "sample");
        let fonts: Vec<_> = files.iter().filter(|f| f.ends_with(".ttf")).collect();
        assert_eq!(fonts, expected.iter().collect::<Vec<_>>());
        assert!(files.iter().any(|f| f == "LICENSE.txt"), "{files:?}");
    }
}

#[tokio::test]
async fn a_linked_font_takes_only_its_own_files_from_a_download() {
    use yafa_core::FamilyManifest;
    use yafa_sources::{download_offer_bundle, ingest_downloaded_bundle};

    let http = MockHttp::default();
    let url = "https://mock/icons.zip";
    let pack = |own: &str| {
        ok(build_zip(&[
            ("Icons-Free.ttf", &minimal_ttf(own, "Regular")),
            ("Icons-Brands.ttf", &minimal_ttf("Icons Brands", "Regular")),
        ]))
    };
    http.insert(url, pack("Icons Free"));
    let offer = FontSourceOffer {
        provider: ProviderKind::FontSquirrel,
        provider_font_id: "icons".into(),
        license: LicenseKind::Ofl,
        license_url: None,
        homepage_url: None,
        is_variable: false,
        download_url: Some(url.into()),
        version: None,
        preview_font_url: None,
        styles: Vec::new(),
        missing_charsets: Vec::new(),
    };
    let (_tmp, paths, db) = test_library();
    let folder = paths.family_dir("icons-free");
    std::fs::create_dir_all(&folder).unwrap();
    // The same font with another file name and content
    std::fs::write(folder.join("Old.ttf"), minimal_ttf("Icons Free", "Bold")).unwrap();
    let mut manifest = FamilyManifest::from_metadata(
        "icons-free".into(),
        &yafa_core::parse_font_file(&folder.join("Old.ttf")).unwrap()[0],
        Some("fontsquirrel".into()),
        LicenseKind::Ofl,
        None,
    );
    manifest.source_font = Some("icons".into());
    manifest.save(&paths.family_manifest("icons-free")).unwrap();

    let request = request(&offer, "icons-free", "Icons Free");
    let discard =
        |_: &std::path::Path| -> std::result::Result<(), String> { panic!("nothing is replaced") };
    let bundle = download_offer_bundle(&request, &http, &|_| {})
        .await
        .unwrap();
    ingest_downloaded_bundle(&bundle, &request, &paths, &db, Some(&discard)).unwrap();
    let files = library_files(&paths, "icons-free");
    assert!(files.contains(&"Icons-Free.ttf".to_string()), "{files:?}");
    assert!(!files.contains(&"Icons-Brands.ttf".to_string()));

    // The next version has another name, so it is another font.
    http.insert(url, pack("Icons 2 Free"));
    let bundle = download_offer_bundle(&request, &http, &|_| {})
        .await
        .unwrap();
    let result = ingest_downloaded_bundle(&bundle, &request, &paths, &db, Some(&discard));
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("has no fonts with the name")
    );
    assert_eq!(library_files(&paths, "icons-free"), files);
}
