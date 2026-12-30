use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use common::{TestFontSpec, build_test_font, build_zip};
use tempfile::TempDir;
use yafa_core::FontStyle;
use yafa_sources::{
    BoxFuture, CacheStats, HttpClient, HttpRequestHeaders, HttpResponse, PreviewCache, Result,
};

#[path = "../../yafa-core/tests/common/mod.rs"]
mod common;

/// Ten bytes that start like a TrueType font.
const FONT: &[u8] = b"\x00\x01\x00\x00font-a";

struct CountingHttp {
    hits: Arc<AtomicUsize>,
    payload: Vec<u8>,
}

impl HttpClient for CountingHttp {
    fn get<'a>(
        &'a self,
        _url: &'a str,
        _headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<HttpResponse>> {
        let hits = self.hits.clone();
        let body = self.payload.clone();
        Box::pin(async move {
            hits.fetch_add(1, Ordering::Relaxed);
            Ok(HttpResponse {
                status: 200,
                etag: None,
                last_modified: None,
                body,
            })
        })
    }
}

#[tokio::test]
async fn preview_cache_hits_avoid_refetch_and_evicts_lru() {
    let tmp = TempDir::new().unwrap();
    let cache = PreviewCache::new(tmp.path().join("preview-cache"), 25);

    let hits = Arc::new(AtomicUsize::new(0));
    let http = CountingHttp {
        hits: hits.clone(),
        payload: FONT.to_vec(),
    };

    let p1 = cache
        .get_or_fetch_preview("https://example.com/a.ttf", &http)
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::Relaxed), 1);

    // Second fetch is a cache hit and does not call HTTP again.
    let p1_again = cache
        .get_or_fetch_preview("https://example.com/a.ttf", &http)
        .await
        .unwrap();
    assert_eq!(p1, p1_again);
    assert_eq!(hits.load(Ordering::Relaxed), 1);

    thread::sleep(Duration::from_millis(25));
    let p2 = cache.put("font-b", &[2u8; 10]).unwrap();
    assert!(p2.exists());

    // Touch font-a so font-b becomes oldest (LRU).
    thread::sleep(Duration::from_millis(25));
    cache
        .get_or_fetch_preview("https://example.com/a.ttf", &http)
        .await
        .unwrap();

    // Adding font-c (10 bytes -> total 30 > 25) should evict font-b.
    thread::sleep(Duration::from_millis(25));
    let p3 = cache.put("font-c", &[3u8; 10]).unwrap();
    assert!(p3.exists());
    assert!(p1.exists(), "recently used font-a should stay cached");
    assert!(!p2.exists(), "oldest font-b should be evicted");
    assert!(cache.total_bytes() <= 25);
}

#[tokio::test]
async fn preview_cache_extracts_google_fonts_css2_subset_url() {
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct CssMockHttp {
        routes: HashMap<String, Vec<u8>>,
        seen_urls: Arc<Mutex<Vec<String>>>,
    }

    impl HttpClient for CssMockHttp {
        fn get<'a>(
            &'a self,
            url: &'a str,
            _headers: &'a HttpRequestHeaders,
        ) -> BoxFuture<'a, Result<HttpResponse>> {
            let seen = self.seen_urls.clone();
            let body = self.routes.get(url).cloned();
            let url_owned = url.to_string();
            Box::pin(async move {
                seen.lock().unwrap().push(url_owned);
                match body {
                    Some(bytes) => Ok(HttpResponse {
                        status: 200,
                        etag: None,
                        last_modified: None,
                        body: bytes,
                    }),
                    None => Ok(HttpResponse {
                        status: 404,
                        etag: None,
                        last_modified: None,
                        body: Vec::new(),
                    }),
                }
            })
        }
    }

    let tmp = TempDir::new().unwrap();
    let cache = PreviewCache::new(tmp.path().join("preview-cache"), 1024 * 1024);

    let css_url = "https://fonts.googleapis.com/css2?family=Inter";
    let binary_url = "https://fonts.gstatic.com/s/inter/v18/full-latin.ttf";
    let fake_font = b"\x00\x01\x00\x00full-ttf-bytes".to_vec();

    let mut routes = HashMap::new();
    routes.insert(
        css_url.to_string(),
        format!(
            "@font-face {{ font-family: 'Inter'; src: url({binary_url}) format('truetype'); }}"
        )
        .into_bytes(),
    );
    routes.insert(binary_url.to_string(), fake_font.clone());

    let seen_urls = Arc::new(Mutex::new(Vec::new()));
    let http = CssMockHttp {
        routes,
        seen_urls: seen_urls.clone(),
    };

    let cached_path = cache
        .get_or_fetch_preview(css_url, &http)
        .await
        .expect("fetch css2 full preview");

    assert_eq!(std::fs::read(cached_path).unwrap(), fake_font);
    let calls = seen_urls.lock().unwrap().clone();
    assert_eq!(calls, vec![css_url, binary_url]);
}

#[tokio::test]
async fn a_preview_wanted_twice_at_once_is_downloaded_once() {
    struct SlowHttp(CountingHttp);
    impl HttpClient for SlowHttp {
        fn get<'a>(
            &'a self,
            url: &'a str,
            headers: &'a HttpRequestHeaders,
        ) -> BoxFuture<'a, Result<HttpResponse>> {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(30)).await;
                self.0.get(url, headers).await
            })
        }
    }

    let tmp = TempDir::new().unwrap();
    let cache = PreviewCache::new(tmp.path().to_path_buf(), 1024);
    let hits = Arc::new(AtomicUsize::new(0));
    let http = SlowHttp(CountingHttp {
        hits: hits.clone(),
        payload: FONT.to_vec(),
    });
    let url = "https://example.com/twice.ttf";
    let (first, second) = tokio::join!(
        cache.get_or_fetch_preview(url, &http),
        cache.get_or_fetch_preview(url, &http)
    );
    assert_eq!(first.unwrap(), second.unwrap());
    assert_eq!(hits.load(Ordering::Relaxed), 1);
}

#[test]
fn preview_cache_stats_and_clear_report_and_empty_cache() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path().join("preview-cache");
    let cache = PreviewCache::new(cache_dir.clone(), 1024 * 1024);

    // Missing directory reports empty stats and clears cleanly without error.
    assert_eq!(cache.stats(), CacheStats::default());
    assert_eq!(cache.clear().unwrap(), CacheStats::default());
    assert!(!cache_dir.exists());

    // Populate with two cached previews.
    cache.put("font-a", &[1u8; 120]).unwrap();
    cache.put("font-b", &[2u8; 345]).unwrap();
    assert_eq!(
        cache.stats(),
        CacheStats {
            file_count: 2,
            total_bytes: 465,
        }
    );
    assert_eq!(cache.total_bytes(), 465);

    // Clearing removes all files, leaves the cache directory intact, and returns removed totals.
    let cleared = cache.clear().unwrap();
    assert_eq!(
        cleared,
        CacheStats {
            file_count: 2,
            total_bytes: 465,
        }
    );
    assert!(cache_dir.is_dir());
    assert_eq!(cache.stats(), CacheStats::default());
    assert_eq!(cache.clear().unwrap(), CacheStats::default());
}

#[tokio::test]
async fn the_plainest_font_of_a_package_is_the_preview() {
    let font = |weight, style, width_class| {
        build_test_font(&TestFontSpec {
            weight,
            style,
            width_class,
            ..TestFontSpec::default()
        })
    };
    let regular = font(400, FontStyle::Normal, 5);
    let package = build_zip(&[
        ("__MACOSX/._A.ttf", b"no font"),
        ("A-Italic.ttf", &font(400, FontStyle::Italic, 5)),
        ("A-Narrow.ttf", &font(400, FontStyle::Normal, 3)),
        ("A-Bold.ttf", &font(700, FontStyle::Normal, 5)),
        ("A-Regular.ttf", &regular),
        ("license.txt", b"Free"),
    ]);
    let tmp = TempDir::new().unwrap();
    let cache = PreviewCache::new(tmp.path().to_path_buf(), 1024 * 1024);
    let fetch = |payload| {
        let hits = Arc::default();
        let http = CountingHttp { hits, payload };
        let cache = cache.clone();
        async move {
            cache
                .get_or_fetch_preview("https://example.com/a", &http)
                .await
        }
    };
    let nothing = build_zip(&[("readme.txt", b"Hello")]);
    assert!(fetch(nothing).await.is_err());
    let shown = fetch(package).await.unwrap();
    assert_eq!(std::fs::read(shown).unwrap(), regular);
}
