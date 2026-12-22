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
