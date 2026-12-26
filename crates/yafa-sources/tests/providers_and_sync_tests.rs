use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use yafa_core::{CacheDb, CollisionPolicy, LicenseKind, YafaPaths, YafaState};
use yafa_sources::{
    BoxFuture, FontProvider, FontSourceOffer, FontSquirrelProvider, FontshareProvider,
    GoogleFontsProvider, HttpClient, HttpRequestHeaders, HttpResponse, IndieFoundriesProvider,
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
    let indie = IndieFoundriesProvider::new();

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
        preview_font_url: None,
        styles: Vec::new(),
    };

    let report = install_offer(&offer, &http, &paths, &db, CollisionPolicy::Prompt)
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
    use yafa_core::{FamilyManifest, FormatPreference};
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
        preview_font_url: None,
        styles: Vec::new(),
    };

    let bundle = download_offer_bundle(&offer, &http, FormatPreference::VariablePreferred)
        .await
        .expect("download gf manifest bundle");
    let report = ingest_downloaded_bundle(&bundle, &offer, &paths, &db, CollisionPolicy::Prompt)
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
    let err = download_offer_bundle(&html_offer, &http, FormatPreference::VariablePreferred)
        .await
        .expect_err("HTML payload must fail");
    assert!(err.to_string().contains("HTML"));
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
    assert_eq!(satoshi.popularity_score, Some(42000.0));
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
    let err = cache
        .get_or_fetch_preview("v2:bad", bad_url, None, &http)
        .await;
    assert!(err.is_err());
    assert!(cache.get("v2:bad").is_none());
}
