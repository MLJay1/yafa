//! Checks against the real providers. Run with
//! `cargo test -p yafa-sources --test live_smoke_tests -- --ignored --nocapture`.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Instant;

use futures_util::stream::{self, StreamExt};
use yafa_core::{
    CacheDb, CollisionPolicy, FormatPreference, InstallFamily, NerdFontVariant, YafaPaths,
    YafaState,
};
use yafa_sources::{
    ALL_PROVIDERS, DownloadProgress, FontLibraryProvider, FontProvider, FontSourceOffer,
    FontSquirrelProvider, FontshareProvider, FontsourceProvider, GoogleFontsProvider,
    IndieFoundriesProvider, InstallRequest, MergedCatalogFamily, NerdFontsProvider, PreviewCache,
    ProviderKind, ProviderSyncStatus, ReqwestHttpClient, SyncOptions, download_offer_bundle,
    ingest_downloaded_bundle, load_merged_catalog, sync_all_providers,
};

async fn live_catalog(http: &ReqwestHttpClient) -> Vec<MergedCatalogFamily> {
    let providers: Vec<Box<dyn FontProvider>> = vec![
        Box::new(GoogleFontsProvider::new()),
        Box::new(FontshareProvider::new()),
        Box::new(FontsourceProvider::new()),
        Box::new(NerdFontsProvider::new()),
        Box::new(IndieFoundriesProvider::new()),
        Box::new(FontSquirrelProvider::new()),
        Box::new(FontLibraryProvider::new()),
    ];
    assert_eq!(providers.len(), ALL_PROVIDERS.len());
    catalog_of(&providers, http).await
}

async fn catalog_of(
    providers: &[Box<dyn FontProvider>],
    http: &ReqwestHttpClient,
) -> Vec<MergedCatalogFamily> {
    let providers: Vec<&dyn FontProvider> = providers.iter().map(Box::as_ref).collect();
    let mut db = CacheDb::open_in_memory().unwrap();
    let outcomes = sync_all_providers(&providers, http, &mut db, SyncOptions::default()).await;
    for outcome in &outcomes {
        println!("{outcome:?}");
        assert!(matches!(outcome.status, ProviderSyncStatus::Updated { .. }));
    }
    load_merged_catalog(&db, &YafaState::default()).unwrap()
}

fn offer<'a>(
    catalog: &'a [MergedCatalogFamily],
    slug: &str,
    provider: &ProviderKind,
) -> (&'a MergedCatalogFamily, &'a FontSourceOffer) {
    let family = catalog
        .iter()
        .find(|f| f.slug == slug)
        .unwrap_or_else(|| panic!("{slug} is not in the catalog"));
    let offer = std::iter::once(&family.primary_source)
        .chain(&family.alternative_sources)
        .find(|offer| offer.provider == *provider)
        .unwrap_or_else(|| panic!("{provider:?} does not offer {slug}"));
    (family, offer)
}

#[tokio::test]
#[ignore = "needs the network"]
async fn every_provider_loads_and_shows_previews() {
    let http = ReqwestHttpClient::new().unwrap();
    let catalog = live_catalog(&http).await;
    println!("{} families after merging", catalog.len());

    let tmp = tempfile::TempDir::new().unwrap();
    let cache = PreviewCache::from_mb(tmp.path().to_path_buf(), 500);
    let mut urls = Vec::new();
    for slug in ["buda", "molle", "unifrakturcook", "inter"] {
        urls.push(
            offer(&catalog, slug, &ProviderKind::GoogleFonts)
                .1
                .preview_font_url
                .clone(),
        );
    }
    let (_, dosis) = offer(&catalog, "dosis", &ProviderKind::GoogleFonts);
    for style in dosis.styles.iter().filter(|s| s.is_variable) {
        urls.push(style.download_url.clone());
    }
    for provider in [
        ProviderKind::Fontshare,
        ProviderKind::Fontsource,
        ProviderKind::NerdFonts,
        ProviderKind::IndieFoundries,
        ProviderKind::FontLibrary,
    ] {
        urls.extend(
            catalog
                .iter()
                .filter(|f| f.primary_source.provider == provider)
                .step_by(9)
                .take(6)
                .map(|f| f.primary_source.preview_font_url.clone()),
        );
    }
    let mut failures = Vec::new();
    for url in urls {
        let url = url.expect("preview address");
        if let Err(err) = cache.get_or_fetch_preview(&url, &http).await {
            failures.push(format!("{url}: {err}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[tokio::test]
#[ignore = "needs the network"]
async fn every_provider_installs() {
    let http = ReqwestHttpClient::new().unwrap();
    let catalog = live_catalog(&http).await;
    let none = BTreeSet::new();
    let all = BTreeSet::from([NerdFontVariant::Mono, NerdFontVariant::Propo]);
    let variable = FormatPreference::VariablePreferred;
    let fixed = FormatPreference::StaticPreferred;

    let mut failures = Vec::new();
    for (provider, slug, format_preference, nerd_font_extras) in [
        (
            ProviderKind::GoogleFonts,
            "fontdiner-swanky",
            variable,
            &none,
        ),
        (ProviderKind::GoogleFonts, "dosis", variable, &none),
        (ProviderKind::GoogleFonts, "dosis", fixed, &none),
        (ProviderKind::Fontshare, "technor", variable, &none),
        (ProviderKind::Fontshare, "technor", fixed, &none),
        (ProviderKind::Fontsource, "0xproto", variable, &none),
        // Offered only as WOFF2, and with a weight that isn't there in every style.
        (ProviderKind::Fontsource, "anomaly-mono", variable, &none),
        (ProviderKind::Fontsource, "clear-sans", variable, &none),
        (ProviderKind::FontSquirrel, "1942-report", variable, &none),
        (
            ProviderKind::NerdFonts,
            "jetbrainsmono-nerd-font",
            variable,
            &none,
        ),
        (
            ProviderKind::NerdFonts,
            "jetbrainsmono-nerd-font",
            variable,
            &all,
        ),
        (
            ProviderKind::IndieFoundries,
            "league-spartan",
            variable,
            &none,
        ),
        (ProviderKind::IndieFoundries, "league-spartan", fixed, &none),
        (
            ProviderKind::IndieFoundries,
            "sporting-grotesque",
            variable,
            &none,
        ),
        (ProviderKind::IndieFoundries, "uncut-sans", variable, &none),
    ] {
        let (family, offer) = offer(&catalog, slug, &provider);
        let request = InstallRequest {
            offer,
            family: InstallFamily {
                slug: &family.slug,
                name: &family.name,
            },
            format_preference,
            nerd_font_extras,
        };
        let result = install(&request, &http).await;
        println!("{provider:?} {slug} {format_preference:?}: {result:#?}");
        if let Err(err) = result {
            failures.push(format!("{slug}: {err}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Loads the preview of every hand-picked font and of some from Font Library, and installs a few.
#[tokio::test]
#[ignore = "needs the network"]
async fn open_foundries_and_font_library_work() {
    let http = ReqwestHttpClient::new().unwrap();
    let catalog = catalog_of(
        &[
            Box::new(IndieFoundriesProvider::bundled()),
            Box::new(FontLibraryProvider::new()),
        ],
        &http,
    )
    .await;
    println!("{} families", catalog.len());
    let offers = |provider: ProviderKind| {
        catalog.iter().filter_map(move |family| {
            std::iter::once(&family.primary_source)
                .chain(&family.alternative_sources)
                .find(|offer| offer.provider == provider)
        })
    };

    let tmp = tempfile::TempDir::new().unwrap();
    let cache = PreviewCache::from_mb(tmp.path().to_path_buf(), 500);
    let previews: Vec<String> = offers(ProviderKind::IndieFoundries)
        .chain(offers(ProviderKind::FontLibrary).step_by(40))
        .map(|offer| offer.preview_font_url.clone().expect("preview address"))
        .collect();
    println!("{} previews", previews.len());
    let mut failures: Vec<String> = stream::iter(previews)
        .map(|url| {
            let (cache, http) = (&cache, &http);
            async move {
                let result = cache.get_or_fetch_preview(&url, http).await;
                result.err().map(|err| format!("{url}: {err}"))
            }
        })
        .buffer_unordered(8)
        .filter_map(|failure| async move { failure })
        .collect()
        .await;

    let none = BTreeSet::new();
    for (provider, slug, format_preference) in [
        (
            ProviderKind::IndieFoundries,
            "league-spartan",
            FormatPreference::VariablePreferred,
        ),
        (
            ProviderKind::IndieFoundries,
            "league-spartan",
            FormatPreference::StaticPreferred,
        ),
        // On GitLab.
        (
            ProviderKind::IndieFoundries,
            "gulax",
            FormatPreference::VariablePreferred,
        ),
        (
            ProviderKind::IndieFoundries,
            "monaspace-neon",
            FormatPreference::VariablePreferred,
        ),
        (
            ProviderKind::FontLibrary,
            "old-standard-plus",
            FormatPreference::VariablePreferred,
        ),
    ] {
        let (family, offer) = offer(&catalog, slug, &provider);
        let request = InstallRequest {
            offer,
            family: InstallFamily {
                slug: &family.slug,
                name: &family.name,
            },
            format_preference,
            nerd_font_extras: &none,
        };
        let result = install(&request, &http).await;
        println!("{provider:?} {slug} {format_preference:?}: {result:#?}");
        if let Err(err) = result {
            failures.push(format!("{slug}: {err}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The 134 MB archive that used to run into the 30 second limit.
#[tokio::test]
#[ignore = "downloads 134 MB"]
async fn a_large_archive_downloads_with_progress() {
    let http = ReqwestHttpClient::new().unwrap();
    let catalog = live_catalog(&http).await;
    let slug = "jetbrainsmono-nerd-font";
    let (family, offer) = offer(&catalog, slug, &ProviderKind::NerdFonts);
    let mut offer = offer.clone();
    offer.download_url = offer.download_url.map(|url| url.replace(".tar.xz", ".zip"));
    let request = InstallRequest {
        offer: &offer,
        family: InstallFamily {
            slug,
            name: &family.name,
        },
        format_preference: FormatPreference::VariablePreferred,
        nerd_font_extras: &BTreeSet::new(),
    };
    println!("{:#?}", install(&request, &http).await.unwrap());
}

/// Installs into a temporary library and describes the result.
async fn install(
    request: &InstallRequest<'_>,
    http: &ReqwestHttpClient,
) -> yafa_sources::Result<Vec<String>> {
    let tmp = tempfile::TempDir::new().unwrap();
    let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
    paths.ensure_dirs().unwrap();
    let db = CacheDb::open(&paths.cache_db).unwrap();

    let started = Instant::now();
    let seen: Mutex<Vec<DownloadProgress>> = Mutex::default();
    let bundle = download_offer_bundle(request, http, &|p| seen.lock().unwrap().push(p)).await?;
    let downloaded = started.elapsed();
    let report = ingest_downloaded_bundle(&bundle, request, &paths, &db, CollisionPolicy::Prompt)?;

    let seen = seen.into_inner().unwrap();
    let last = seen.last().expect("progress reported");
    assert!(seen.is_sorted_by_key(|p| p.received) || last.files_total > 1);
    let mut lines = vec![format!(
        "{} updates, last {last:?}; downloaded in {downloaded:.1?}, done after {:.1?}",
        seen.len(),
        started.elapsed()
    )];
    assert_eq!(report.touched_families.len(), 1);
    lines.extend(report.notices.iter().map(|n| format!("NOTE {n:?}")));
    lines.extend(
        report
            .installed_files
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned()),
    );
    let manifest = std::fs::read_to_string(paths.family_manifest(request.family.slug)).unwrap();
    lines.extend(manifest.lines().take(8).map(str::to_string));
    Ok(lines)
}
