use yafa_core::CacheDb;
use yafa_sources::{
    FontProvider, FontSquirrelProvider, FontshareProvider, GoogleFontsProvider,
    IndieFoundriesProvider, ReqwestHttpClient, SyncOptions, sync_all_providers,
};

#[tokio::test]
#[ignore = "live network smoke test"]
async fn live_catalog_providers_smoke_test() {
    let http = ReqwestHttpClient::new().expect("create reqwest client");
    let gf = GoogleFontsProvider::new();
    let fs = FontshareProvider::new();
    let sq = FontSquirrelProvider::new();
    let indie = IndieFoundriesProvider::new();

    let providers: Vec<&dyn FontProvider> = vec![&gf, &fs, &sq, &indie];
    let mut db = CacheDb::open_in_memory().unwrap();

    let outcomes = sync_all_providers(&providers, &http, &mut db, SyncOptions::default()).await;
    for outcome in &outcomes {
        println!("{outcome:?}");
    }
    assert!(!db.list_catalog_entries().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "live network smoke test"]
async fn live_install_fontdiner_swanky_from_google_fonts() {
    use yafa_core::{CollisionPolicy, FormatPreference, LicenseKind, YafaPaths};
    use yafa_sources::{
        FontSourceOffer, ProviderKind, download_offer_bundle, ingest_downloaded_bundle,
    };

    let tmp = tempfile::TempDir::new().unwrap();
    let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
    paths.ensure_dirs().unwrap();
    let db = CacheDb::open(&paths.cache_db).unwrap();
    let http = ReqwestHttpClient::new().expect("create reqwest client");

    let offer = FontSourceOffer {
        provider: ProviderKind::GoogleFonts,
        provider_font_id: "fontdiner-swanky".to_string(),
        license: LicenseKind::Apache,
        license_url: None,
        homepage_url: Some("https://fonts.google.com/specimen/Fontdiner+Swanky".to_string()),
        is_variable: false,
        download_url: Some(
            "https://fonts.google.com/download/list?family=Fontdiner+Swanky".to_string(),
        ),
        preview_font_url: None,
        styles: Vec::new(),
    };

    let bundle = download_offer_bundle(&offer, &http, FormatPreference::VariablePreferred)
        .await
        .expect("download Fontdiner Swanky bundle");
    let report = ingest_downloaded_bundle(&bundle, &offer, &paths, &db, CollisionPolicy::Prompt)
        .expect("ingest Fontdiner Swanky bundle");
    println!("Installed: {:?}", report.installed_files);
    assert!(
        !report.installed_files.is_empty(),
        "expected Fontdiner Swanky font file to install"
    );
}
