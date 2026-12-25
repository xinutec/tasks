//! What a refused body says back, through the real router (why: `crate::wire`).
//! The audience is the bare API: scripts, or an old app bundle. A lazy pool,
//! since extractors answer before the handler;
//! `a_change_may_still_leave_priority_out` and `filing_a_whole_task_still_works`
//! say why they differ.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use sqlx::mysql::MySqlPoolOptions;
use std::time::Duration;
use tasks::config::{AuthConfig, Config};
use tasks::routes;
use tasks::state::AppState;
use tower::ServiceExt;

const TOKEN: &str = "test-agent-token";
const SESSION: &str = "sess-wire";

fn config(database_url: &str) -> Config {
    Config {
        database_url: database_url.into(),
        bind_addr: "127.0.0.1:0".into(),
        static_dir: None,
        auth: Some(AuthConfig {
            session_secret: "test-secret".into(),
            nc_base_url: "https://dash.example".into(),
            nc_internal_url: None,
            nc_client_id: "id".into(),
            nc_client_secret: "secret".into(),
            nc_redirect_uri: "https://tasks.example/auth/callback".into(),
            allowed_users: vec!["user".into()],
        }),
        agent_token: Some(TOKEN.into()),
        reader_token: None,
    }
}

/// An app with no database behind it. All but one request below is refused before
/// anything wants one; that one shouldn't wait out the default thirty seconds.
fn app() -> axum::Router {
    let cfg = config("mysql://unused:unused@127.0.0.1:1/unused");
    let pool = MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy(&cfg.database_url)
        .expect("a lazy pool");
    routes::router(AppState::new(cfg, pool, reqwest::Client::new()))
}

async fn post(app: &axum::Router, path: &str, body: &str) -> (StatusCode, String) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .method("POST")
                .header("Authorization", format!("Bearer {TOKEN}"))
                .header("X-Session-Id", SESSION)
                .header("Content-Type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .expect("the router answered");
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 64 * 1024)
        .await
        .expect("a body");
    (status, String::from_utf8_lossy(&bytes).to_string())
}

/// The point of the whole file: both legal answers, in the refusal.
#[tokio::test]
async fn filing_without_priority_names_both_legal_answers() {
    let (status, body) = post(&app(), "/api/tasks", r#"{"subject":"Something"}"#).await;

    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a body this service can name the fault in is a 400, not serde's 422: {body}"
    );
    assert!(body.contains("priority"), "name the key: {body}");
    assert!(
        body.contains("P0") && body.contains("P4"),
        "say what a level looks like: {body}"
    );
    assert!(
        body.contains("null") && body.contains("unassessed"),
        "THE ESCAPE. Without it the message reads as `you must pick a level`, \
         which is the opposite of the rule: {body}"
    );
}

/// The refusal is this service's shape, so a client parses one error format.
#[tokio::test]
async fn a_refused_body_answers_in_the_services_own_error_shape() {
    let (_, body) = post(&app(), "/api/tasks", r#"{"subject":"Something"}"#).await;
    let parsed: serde_json::Value =
        serde_json::from_str(&body).unwrap_or_else(|_| panic!("not JSON: {body}"));
    assert!(
        parsed.get("error").and_then(|e| e.as_str()).is_some(),
        "every other error here is {{\"error\": ...}}: {body}"
    );
}

/// The ablation: a version answering the same 400 to everything would pass the
/// test above, so a present but wrong key must be refused for what it is.
#[tokio::test]
async fn a_priority_that_is_present_and_wrong_is_refused_for_that() {
    let (status, body) = post(
        &app(),
        "/api/tasks",
        r#"{"subject":"Something","priority":"P9"}"#,
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        !body.contains("is required"),
        "the key WAS given — telling this caller it is required sends them to \
         check the one thing they got right: {body}"
    );
    assert!(
        body.contains("P9") || body.contains("unknown") || body.contains("expected"),
        "say what was wrong with the value given: {body}"
    );
}

/// Absence still means *leave it alone* on a change, and that contrast is what
/// makes the filing rule legible rather than an inconsistency. A `PATCH` that
/// mentions no priority is a normal edit, not a refusal.
#[tokio::test]
async fn a_change_may_still_leave_priority_out() {
    let app = app();
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/tasks/1")
                .method("PATCH")
                .header("Authorization", format!("Bearer {TOKEN}"))
                .header("X-Session-Id", SESSION)
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"status":"done"}"#))
                .unwrap(),
        )
        .await
        .expect("the router answered");
    // 500 is the pass: the body got past extraction and the handler found no
    // database. `assert_ne!(BAD_REQUEST)` would also pass on a 401.
    assert_eq!(
        res.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "an edit that leaves priority alone never reached the handler — the \
         required-key rule has leaked onto the wrong body type"
    );
}

/// Everything above is about refusals, which an extractor refusing everything
/// would pass; this one accepts a filing, so it needs the database.
#[tokio::test]
async fn filing_a_whole_task_still_works() {
    let pool = common::fresh_db().await;
    let app = routes::router(AppState::new(
        config(&common::test_db_url()),
        pool,
        reqwest::Client::new(),
    ));

    let (status, body) = post(
        &app,
        "/api/tasks",
        r#"{"subject":"A filing that says how urgent it is","priority":"P3"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let task: serde_json::Value = serde_json::from_str(&body).expect("the task back");
    assert_eq!(task["priority"], "P3");
    assert_eq!(task["subject"], "A filing that says how urgent it is");
}

/// The response types round-trip with absent fields absent, so the CLI can read
/// typed responses; a missing `#[serde(default)]` breaks this.
mod a_response_comes_back_as_itself {
    use chrono::Utc;
    use tasks::tasks::types::{Assignee, AssigneeKind, Status, Task, TaskId};

    fn bare() -> Task {
        Task {
            id: TaskId(7),
            subject: "nothing optional is set".into(),
            status: Status::Open,
            priority: None,
            due: None,
            escalated_to: None,
            overdue: false,
            blocked_on: Vec::new(),
            blocked: false,
            assignee: Assignee {
                kind: AssigneeKind::Nobody,
                id: None,
                name: None,
            },
            detailed: false,
            body_lines: 0,
            filed_by: None,
            sprawl_chars: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            closed_at: None,
        }
    }

    #[test]
    fn a_task_with_every_option_empty_deserialises() {
        let json = serde_json::to_string(&bare()).expect("serialises");
        // The skipped fields really are absent — otherwise this proves nothing.
        assert!(!json.contains("priority"), "{json}");
        assert!(!json.contains("closed_at"), "{json}");
        let back: Task = serde_json::from_str(&json).expect("deserialises");
        assert_eq!(back.id, TaskId(7));
        assert_eq!(back.priority, None);
        assert_eq!(back.assignee.kind, AssigneeKind::Nobody);
    }
}
