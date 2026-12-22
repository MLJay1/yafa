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
