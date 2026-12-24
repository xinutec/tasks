//! The reader's key: one GET, the person's own open tasks, and nothing else.
//! Another app on the public internet holds it, so what it cannot do matters
//! more than what it can.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sqlx::MySqlPool;
use tasks::config::{AuthConfig, Config};
use tasks::routes;
use tasks::sessions;
use tasks::state::AppState;
use tasks::tasks::repo::{self, Change, NewTask};
use tasks::tasks::types::{Actor, Assignee, AssigneeKind, Priority, Ranking, Status, TaskId};
use tower::ServiceExt;

const AGENT: &str = "test-agent-token";
const READER: &str = "test-reader-token";
const ROUTE: &str = "/api/person/tasks";

fn app(pool: MySqlPool, reader_token: Option<&str>) -> axum::Router {
    let cfg = Config {
        database_url: String::new(),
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
        agent_token: Some(AGENT.into()),
        reader_token: reader_token.map(str::to_string),
    };
    routes::router(AppState::new(cfg, pool, reqwest::Client::new()))
}

async fn send(app: &axum::Router, method: &str, uri: &str, bearer: &str) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(uri)
                .method(method)
                .header("Authorization", format!("Bearer {bearer}"))
                // Sent, to show it buys nothing and records nobody.
                .header("X-Session-Id", "sess-claimed")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"status":"done"}"#))
                .unwrap(),
        )
        .await
        .expect("the router answered");
    let status = res.status();
    let body = axum::body::to_bytes(res.into_body(), 64 * 1024)
        .await
        .expect("a body");
    // A refused method answers with no body at all.
    let said = match body.is_empty() {
        true => Value::Null,
        false => serde_json::from_slice(&body).expect("the service answers in JSON"),
    };
    (status, said)
}

async fn filed(pool: &MySqlPool, subject: &str, kind: AssigneeKind, id: Option<&str>) -> TaskId {
    repo::create(
        pool,
        NewTask {
            subject: subject.into(),
            checked: true,
            not_duplicate_of: Vec::new(),
            body: "prose that stays here".into(),
            priority: Ranking::At(Priority::P3),
            due: None,
            blocked_on: Vec::new(),
            spare: (kind == AssigneeKind::Nobody).then(|| "going spare".to_string()),
            assignee: Some(Assignee {
                kind,
                id: id.map(str::to_string),
                name: None,
            }),
        },
        &Actor::Person("user".into()),
    )
    .await
    .expect("filing")
    .id
}

async fn change(pool: &MySqlPool, id: TaskId, change: Change) {
    repo::update(pool, id, change, &Actor::Person("user".into()))
        .await
        .expect("changing");
}

#[tokio::test]
async fn it_answers_with_the_persons_open_tasks_and_no_prose() {
    let pool = common::fresh_db().await;
    sessions::touch(&pool, "sess-1", Some("life"))
        .await
        .expect("a session");
    let plain = filed(&pool, "no date", AssigneeKind::Person, Some("user")).await;
    let soon = filed(&pool, "soon", AssigneeKind::Person, Some("user")).await;
    let day = (chrono::Utc::now() + chrono::Duration::days(2)).date_naive();
    change(
        &pool,
        soon,
        Change {
            due: Some(day),
            ..Change::default()
        },
    )
    .await;
    let done = filed(&pool, "finished", AssigneeKind::Person, Some("user")).await;
    change(
        &pool,
        done,
        Change {
            status: Some(Status::Done),
            ..Change::default()
        },
    )
    .await;
    filed(
        &pool,
        "somebody else's",
        AssigneeKind::Person,
        Some("other"),
    )
    .await;
    filed(&pool, "a session's", AssigneeKind::Session, Some("sess-1")).await;
    filed(&pool, "the pile's", AssigneeKind::Nobody, None).await;

    let (status, rows) = send(&app(pool, Some(READER)), "GET", ROUTE, READER).await;
    assert_eq!(status, StatusCode::OK, "{rows}");
    // Whole rows, so a field added to a task cannot reach another app unnoticed.
    assert_eq!(
        rows,
        json!([
            { "id": soon, "subject": "soon", "priority": "P3", "escalated_to": "P0",
              "due": day.to_string(), "overdue": false, "blocked": false },
            { "id": plain, "subject": "no date", "priority": "P3",
              "overdue": false, "blocked": false },
        ])
    );
}

#[tokio::test]
async fn asking_for_somebody_else_changes_nothing() {
    let pool = common::fresh_db().await;
    filed(&pool, "another's", AssigneeKind::Person, Some("other")).await;
    let app = app(pool, Some(READER));
    for query in ["person=other", "session=sess-1", "done=true", "unheld=true"] {
        let (status, rows) = send(&app, "GET", &format!("{ROUTE}?{query}"), READER).await;
        assert_eq!((status, rows), (StatusCode::OK, json!([])), "{query}");
    }
}

/// Every other API route and method.
#[tokio::test]
async fn it_opens_no_other_door() {
    let pool = common::fresh_db().await;
    let id = filed(&pool, "untouched", AssigneeKind::Person, Some("user")).await;
    let app = app(pool.clone(), Some(READER));
    for (method, uri) in [
        ("GET", "/api/me".to_string()),
        ("GET", "/api/digest".into()),
        ("GET", "/api/focus".into()),
        ("POST", "/api/focus".into()),
        ("DELETE", "/api/focus".into()),
        ("GET", "/api/tasks".into()),
        ("POST", "/api/tasks".into()),
        ("GET", format!("/api/tasks/{id}")),
        ("PATCH", format!("/api/tasks/{id}")),
        ("GET", format!("/api/tasks/{id}/previous")),
        ("GET", "/api/sessions".into()),
        ("PATCH", "/api/sessions/sess-claimed".into()),
        ("GET", "/api/holders".into()),
        ("GET", "/api/checks".into()),
        ("POST", "/api/checks".into()),
        ("GET", "/api/checks/licence?subject=x".into()),
        ("GET", "/api/checks/overrules".into()),
        ("GET", "/api/commands".into()),
        ("POST", "/api/commands".into()),
        ("POST", "/api/telemetry".into()),
    ] {
        let (status, said) = send(&app, method, &uri, READER).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {uri} answered {said}"
        );
    }
    for method in ["POST", "PATCH", "PUT", "DELETE"] {
        let (status, _) = send(&app, method, ROUTE, READER).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
    }
    let now = repo::get(&pool, id).await.expect("reading").expect("there");
    assert_eq!(now.task.status, Status::Open);
}

#[tokio::test]
async fn nobody_is_recorded_as_seen() {
    let pool = common::fresh_db().await;
    let app = app(pool.clone(), Some(READER));
    let (status, _) = send(&app, "GET", ROUTE, READER).await;
    assert_eq!(status, StatusCode::OK);
    let seen = sessions::list(&pool).await.expect("listing");
    assert!(seen.is_empty(), "{seen:?}");
}

#[tokio::test]
async fn only_this_key_opens_it_and_unset_means_closed() {
    let pool = common::fresh_db().await;
    let open = app(pool.clone(), Some(READER));
    for wrong in ["", "nope", AGENT, &READER[1..]] {
        let (status, _) = send(&open, "GET", ROUTE, wrong).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "admitted {wrong:?}");
    }
    let closed = app(pool, None);
    for any in ["", READER] {
        let (status, _) = send(&closed, "GET", ROUTE, any).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "admitted {any:?}");
    }
}
