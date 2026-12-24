//! `index.html` must revalidate, the hashed bundle may be kept forever, and a
//! missing file gets no lifetime (`routes::cache_control_for`). A test, because a
//! header checked by hand once is watched by nobody. No database: a lazy pool.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use sqlx::MySqlPool;
use tasks::config::Config;
use tasks::routes;
use tasks::state::AppState;
use tower::ServiceExt;

/// A static dir shaped like a real `ng build` output: the document, and one
/// asset whose NAME carries the content hash.
struct StaticDir(std::path::PathBuf);

impl StaticDir {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "tasks-cache-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).expect("create static dir");
        std::fs::write(dir.join("index.html"), "<!doctype html><html></html>").expect("index");
        std::fs::write(dir.join("main-URXJXJF6.js"), "export {};").expect("bundle");
        for name in ["icon.svg", "manifest.webmanifest", "ngsw-worker.js"] {
            std::fs::write(dir.join(name), "x").expect("file");
        }
        Self(dir)
    }
}

impl Drop for StaticDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn cache_control(path: &str) -> (StatusCode, String) {
    let dir = StaticDir::new();
    let cfg = Config {
        database_url: "mysql://unused:unused@127.0.0.1:1/unused".into(),
        bind_addr: "127.0.0.1:0".into(),
        static_dir: Some(dir.0.to_string_lossy().into_owned()),
        // No login wall: the static service is not behind one, and adding an
        // auth config here would only invite a redirect to explain.
        auth: None,
        agent_token: None,
        reader_token: None,
    };
    let pool = MySqlPool::connect_lazy(&cfg.database_url).expect("a lazy pool");
    let res = routes::router(AppState::new(cfg, pool, reqwest::Client::new()))
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let value = res
        .headers()
        .get(header::CACHE_CONTROL)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    (status, value)
}

#[tokio::test]
async fn the_document_is_asked_for_every_time() {
    let (status, cc) = cache_control("/index.html").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cc, "no-cache");
}

/// The path that actually matters on a phone. A deep link matches no route, so
/// it reaches the SPA fallback and is served the document — which means the
/// fallback needs the header just as much as the file does, and here it is a
/// different service entirely, not another arm of `ServeDir`.
#[tokio::test]
async fn a_deep_link_served_the_shell_revalidates_too() {
    let (status, cc) = cache_control("/t/1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cc, "no-cache");
}

/// The only kind of response `immutable` is honestly available for: a new build
/// is a new URL, so the old one can never be wrong.
#[tokio::test]
async fn the_content_hashed_bundle_may_be_kept() {
    let (status, cc) = cache_control("/main-URXJXJF6.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cc, "public, max-age=31536000, immutable");
}

/// The case this app hits by DESIGN. `spa()` refuses a path whose last
/// segment has a dot, so a missing asset 404s rather than being handed the
/// shell — and a 404 stamped `immutable` would be a client that stops asking
/// for that name for a year. Not silence either: without a header, a 404 may be
/// kept on heuristics.
#[tokio::test]
async fn a_missing_asset_is_not_told_how_long_to_keep_the_404() {
    let (status, cc) = cache_control("/media/nope.woff2").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(cc, "no-cache", "a 404 must not be kept");
}

/// A 304 is not an error. `!status.is_success()` would catch it, and a
/// 304 must carry the headers a 200 would, or every revalidation becomes a
/// full re-fetch.
#[tokio::test]
async fn a_revalidated_asset_is_still_told_it_may_be_kept() {
    let dir = StaticDir::new();
    let cfg = Config {
        database_url: "mysql://unused:unused@127.0.0.1:1/unused".into(),
        bind_addr: "127.0.0.1:0".into(),
        static_dir: Some(dir.0.to_string_lossy().into_owned()),
        auth: None,
        agent_token: None,
        reader_token: None,
    };
    let pool = MySqlPool::connect_lazy(&cfg.database_url).expect("a lazy pool");
    let app = routes::router(AppState::new(cfg, pool, reqwest::Client::new()));

    let first = app
        .clone()
        .oneshot(
            Request::get("/main-URXJXJF6.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let etag = first
        .headers()
        .get(header::ETAG)
        .expect("ServeDir sends an ETag, which is what makes a 304 reachable")
        .clone();

    let second = app
        .oneshot(
            Request::get("/main-URXJXJF6.js")
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        second
            .headers()
            .get(header::CACHE_CONTROL)
            .map(|v| v.to_str().unwrap()),
        Some("public, max-age=31536000, immutable"),
    );
}

/// Only a name carrying its content hash may be kept for good. An icon, the
/// manifest and the service worker's files keep their names across builds, so a
/// year of `immutable` pins the old one on every phone.
#[tokio::test]
async fn a_file_that_keeps_its_name_revalidates() {
    for path in ["/icon.svg", "/manifest.webmanifest", "/ngsw-worker.js"] {
        let (status, cc) = cache_control(path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(cc, "no-cache", "{path}");
    }
}
