//! What the `/api/digest` route selects, through the real router.
//!
//! `tests/tasks_db.rs` proves `Filter::digest_for` is right; one `match` in
//! `routes::api` decides to call it, and changing it would leave every other test
//! green while sessions carry every open task. Same for `/api/tasks` and
//! `pile=true`: `tests/selection.rs` only checks what the CLI sends. These use the
//! real database.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use sqlx::MySqlPool;
use tasks::config::{AuthConfig, Config};
use tasks::routes;
use tasks::session::{UserSession, create_session};
use tasks::sessions;
use tasks::state::AppState;
use tasks::tasks::repo::{self, NewTask};
use tasks::tasks::types::TaskId;
use tasks::tasks::types::{Actor, Assignee, AssigneeKind, Ranking};
use tower::ServiceExt;

const SECRET: &str = "test-secret";
const TOKEN: &str = "test-agent-token";

/// The real router over the real test database.
fn app(pool: MySqlPool) -> axum::Router {
    let cfg = Config {
        database_url: String::new(),
        bind_addr: "127.0.0.1:0".into(),
        static_dir: None,
        auth: Some(AuthConfig {
            session_secret: SECRET.into(),
            nc_base_url: "https://dash.example".into(),
            nc_internal_url: None,
            nc_client_id: "id".into(),
            nc_client_secret: "secret".into(),
            nc_redirect_uri: "https://tasks.example/auth/callback".into(),
            allowed_users: vec!["user".into()],
        }),
        agent_token: Some(TOKEN.into()),
        reader_token: None,
    };
    routes::router(AppState::new(cfg, pool, reqwest::Client::new()))
}

/// The digest as a given session receives it.
async fn digest_as_session(app: &axum::Router, session: &str) -> String {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/digest")
                .method("GET")
                .header("Authorization", format!("Bearer {TOKEN}"))
                .header("X-Session-Id", session)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("the router answered");
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), 64 * 1024)
        .await
        .expect("a body");
    String::from_utf8_lossy(&body).to_string()
}

/// The digest as the user receives it, naming no session.
async fn digest_as_owner(app: &axum::Router) -> String {
    let cookie = create_session(
        SECRET,
        &UserSession {
            user_id: "user".into(),
            display_name: "User".into(),
        },
    );
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/digest")
                .method("GET")
                .header("Cookie", format!("session={cookie}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("the router answered");
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), 64 * 1024)
        .await
        .expect("a body");
    String::from_utf8_lossy(&body).to_string()
}

/// One task in each of the four holdings a digest has to tell apart.
async fn seed(pool: &MySqlPool) {
    for (id, name) in [("sess-1", "tasks"), ("sess-2", "memview")] {
        sessions::touch(pool, id, Some(name))
            .await
            .expect("recording a session");
    }
    for (subject, holder) in [
        (
            "MINE to do",
            Assignee {
                kind: AssigneeKind::Session,
                id: Some("sess-1".into()),
                name: None,
            },
        ),
        (
            "ANOTHER conversation has this",
            Assignee {
                kind: AssigneeKind::Session,
                id: Some("sess-2".into()),
                name: None,
            },
        ),
        (
            "HUMAN is holding this",
            Assignee {
                kind: AssigneeKind::Person,
                id: Some("user".into()),
                name: None,
            },
        ),
        ("PILE, for whoever picks it up", Assignee::nobody()),
    ] {
        repo::create(
            pool,
            NewTask {
                subject: subject.into(),
                checked: true,
                not_duplicate_of: Vec::new(),
                body: String::new(),
                priority: Ranking::Unassessed,
                due: None,
                blocked_on: Vec::new(),
                spare: (holder.kind == AssigneeKind::Nobody)
                    .then(|| "left for whoever picks it up".to_string()),
                assignee: Some(holder),
            },
            &Actor::Person("user".into()),
        )
        .await
        .expect("filing");
    }
}

#[tokio::test]
async fn the_route_hands_a_session_its_own_work_and_the_pile() {
    let pool = common::fresh_db().await;
    seed(&pool).await;
    let app = app(pool);

    let digest = digest_as_session(&app, "sess-1").await;
    assert!(digest.contains("MINE to do"), "own work missing:\n{digest}");
    assert!(
        digest.contains("PILE, for whoever picks it up"),
        "the pile fell out — it is the handover channel:\n{digest}"
    );
    assert!(
        !digest.contains("ANOTHER conversation"),
        "another session's work reached this prompt:\n{digest}"
    );
    assert!(
        !digest.contains("HUMAN is holding this"),
        "the person's own work reached a session's prompt:\n{digest}"
    );
}

#[tokio::test]
async fn the_route_selects_per_session_rather_than_once_for_everybody() {
    // Two sessions, one request each, from the same router and the same rows.
    // A route that had stopped filtering would give them identical bodies, and
    // both of the assertions above would still pass for `sess-1`.
    let pool = common::fresh_db().await;
    seed(&pool).await;
    let app = app(pool);

    let one = digest_as_session(&app, "sess-1").await;
    let two = digest_as_session(&app, "sess-2").await;
    assert_ne!(
        one, two,
        "two sessions received the same digest, so nothing is selecting per session"
    );
    assert!(
        two.contains("ANOTHER conversation"),
        "sess-2's own work:\n{two}"
    );
    assert!(
        !two.contains("MINE to do"),
        "sess-1's work reached sess-2:\n{two}"
    );
}

#[tokio::test]
async fn a_person_naming_no_session_still_sees_everything() {
    // `task digest` for measuring the cost, and the web app's own reading of it.
    // There is no "own" to narrow to, so narrowing would just hide rows.
    let pool = common::fresh_db().await;
    seed(&pool).await;
    let app = app(pool);

    let digest = digest_as_owner(&app).await;
    for subject in [
        "MINE to do",
        "ANOTHER conversation has this",
        "HUMAN is holding this",
        "PILE, for whoever picks it up",
    ] {
        assert!(digest.contains(subject), "{subject} missing:\n{digest}");
    }
}

/// The subjects `/api/tasks` answers with, for an arbitrary query string.
async fn list_as_session(app: &axum::Router, session: &str, query: &str) -> Vec<String> {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/tasks?{query}"))
                .method("GET")
                .header("Authorization", format!("Bearer {TOKEN}"))
                .header("X-Session-Id", session)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("the router answered");
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), 256 * 1024)
        .await
        .expect("a body");
    serde_json::from_slice::<Vec<serde_json::Value>>(&body)
        .expect("a list of tasks")
        .into_iter()
        .map(|t| t["subject"].as_str().expect("a subject").to_string())
        .collect()
}

#[tokio::test]
async fn the_list_route_honours_the_pile_parameter() {
    // What a bare `task list` sends. A route ignoring `pile` returns one task, not
    // two, and the shorter list reads as less work, not a broken query.
    let pool = common::fresh_db().await;
    seed(&pool).await;
    let app = app(pool);

    let mine_and_pile = list_as_session(&app, "sess-1", "session=sess-1&pile=true").await;
    assert!(mine_and_pile.iter().any(|s| s == "MINE to do"));
    assert!(
        mine_and_pile
            .iter()
            .any(|s| s == "PILE, for whoever picks it up"),
        "the pile fell out of a bare `task list`: {mine_and_pile:?}"
    );
    assert!(
        !mine_and_pile.iter().any(|s| s.contains("ANOTHER")),
        "another session's work: {mine_and_pile:?}"
    );
}

#[tokio::test]
async fn mine_stays_strictly_mine() {
    // The narrower question has to keep answering narrowly: `--mine` sends no
    // `pile`, and the default for the parameter is what enforces that.
    let pool = common::fresh_db().await;
    seed(&pool).await;
    let app = app(pool);

    let mine = list_as_session(&app, "sess-1", "session=sess-1").await;
    assert_eq!(mine, vec!["MINE to do".to_string()], "not strictly mine");
}

#[tokio::test]
async fn all_is_still_reachable() {
    // `--all` sends no session at all. It is the one way left to ask what the
    // fleet is doing, so it must not be narrowed by the credential — which
    // names a session on every request the CLI makes.
    let pool = common::fresh_db().await;
    seed(&pool).await;
    let app = app(pool);

    let everything = list_as_session(&app, "sess-1", "").await;
    assert_eq!(everything.len(), 4, "{everything:?}");
}

/// What one session filed and another carries: the half `tests/selection.rs`
/// can't reach. A route dropping `handed_out` would answer with the caller's own
/// plate, short and plausible.
mod handed_out {
    use super::*;

    /// Four tasks from two sessions, held four ways. Not `seed`, which files as the
    /// user, and `filed_by` is only recorded for sessions.
    async fn seed_filings(pool: &MySqlPool) {
        for (id, name) in [("sess-1", "tasks"), ("sess-2", "memview")] {
            sessions::touch(pool, id, Some(name))
                .await
                .expect("recording a session");
        }
        for (subject, filer, holder) in [
            (
                "I FILED this and memview holds it",
                Actor::Session("sess-1".into()),
                Assignee {
                    kind: AssigneeKind::Session,
                    id: Some("sess-2".into()),
                    name: None,
                },
            ),
            (
                "I FILED this and left it in the pile",
                Actor::Session("sess-1".into()),
                Assignee::nobody(),
            ),
            (
                "I FILED this and kept it",
                Actor::Session("sess-1".into()),
                Assignee {
                    kind: AssigneeKind::Session,
                    id: Some("sess-1".into()),
                    name: None,
                },
            ),
            (
                "MEMVIEW filed this and memview holds it",
                Actor::Session("sess-2".into()),
                Assignee {
                    kind: AssigneeKind::Session,
                    id: Some("sess-2".into()),
                    name: None,
                },
            ),
        ] {
            repo::create(
                pool,
                NewTask {
                    subject: subject.into(),
                    checked: true,
                    not_duplicate_of: Vec::new(),
                    body: String::new(),
                    priority: Ranking::Unassessed,
                    due: None,
                    blocked_on: Vec::new(),
                    spare: (holder.kind == AssigneeKind::Nobody)
                        .then(|| "left for whoever picks it up".to_string()),
                    assignee: Some(holder),
                },
                &filer,
            )
            .await
            .expect("filing");
        }
    }

    #[tokio::test]
    async fn the_route_answers_with_what_this_session_filed_and_does_not_hold() {
        let pool = common::fresh_db().await;
        seed_filings(&pool).await;
        let app = app(pool);

        let handed = list_as_session(&app, "sess-1", "handed_out=sess-1").await;
        assert!(
            handed
                .iter()
                .any(|s| s.contains("memview holds it") && s.starts_with("I FILED")),
            "the task it routed away is the whole point: {handed:?}"
        );
        assert!(
            !handed.iter().any(|s| s == "I FILED this and kept it"),
            "its own plate is not something it handed out: {handed:?}"
        );
        assert!(
            !handed.iter().any(|s| s.starts_with("MEMVIEW filed")),
            "filed elsewhere — this selects on the FILER: {handed:?}"
        );
    }

    #[tokio::test]
    async fn a_task_left_in_the_pile_was_handed_out_too() {
        // Out of this session's hands is the property, not "assigned to a
        // named holder": a task left for whoever picks it up is exactly as
        // invisible to its filer afterwards, and exactly as likely to rot.
        let pool = common::fresh_db().await;
        seed_filings(&pool).await;
        let app = app(pool);

        let handed = list_as_session(&app, "sess-1", "handed_out=sess-1").await;
        assert!(
            handed
                .iter()
                .any(|s| s == "I FILED this and left it in the pile"),
            "{handed:?}"
        );
        assert_eq!(handed.len(), 2, "{handed:?}");
    }

    #[tokio::test]
    async fn it_is_not_the_callers_own_plate() {
        // A route ignoring the parameter would show a routing session what it holds, not what it
        // handed out.
        let pool = common::fresh_db().await;
        seed_filings(&pool).await;
        let app = app(pool);

        let handed = list_as_session(&app, "sess-1", "handed_out=sess-1").await;
        let mine = list_as_session(&app, "sess-1", "session=sess-1").await;
        assert_eq!(mine, vec!["I FILED this and kept it".to_string()]);
        assert!(
            handed.iter().all(|s| !mine.contains(s)),
            "handed out {handed:?} overlaps the plate {mine:?}"
        );
    }

    #[tokio::test]
    async fn asking_about_another_session_asks_about_that_session() {
        // The parameter carries the subject rather than being a flag on the
        // caller, so the user can ask what any session has handed out. Sent by
        // `sess-1`, about `sess-2`.
        let pool = common::fresh_db().await;
        seed_filings(&pool).await;
        let app = app(pool);

        let theirs = list_as_session(&app, "sess-1", "handed_out=sess-2").await;
        assert!(theirs.is_empty(), "memview kept what it filed: {theirs:?}");
    }
}

/// A request names its session unprompted. Passing `None` to `sessions::touch`
/// still compiles and passes everything else, so this goes through HTTP.
mod naming {
    use super::*;

    async fn digest_called(app: &axum::Router, session: &str, called: Option<&str>) {
        let mut req = Request::builder()
            .uri("/api/digest")
            .method("GET")
            .header("Authorization", format!("Bearer {TOKEN}"))
            .header("X-Session-Id", session);
        if let Some(called) = called {
            req = req.header("X-Session-Name", called);
        }
        let res = app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .expect("the router answered");
        assert_eq!(res.status(), StatusCode::OK);
    }

    async fn stored_name(pool: &MySqlPool, session: &str) -> Option<String> {
        sessions::list(pool)
            .await
            .expect("the session list")
            .into_iter()
            .find(|s| s.id == session)
            .and_then(|s| s.name)
    }

    #[tokio::test]
    async fn a_session_is_named_by_the_request_it_sends() {
        let pool = common::fresh_db().await;
        let app = app(pool.clone());

        digest_called(&app, "sess-named", Some("memview")).await;
        assert_eq!(
            stored_name(&pool, "sess-named").await.as_deref(),
            Some("memview"),
            "the session stayed a uuid though its request said what it is called"
        );
    }

    #[tokio::test]
    async fn a_later_name_replaces_an_earlier_one() {
        // A conversation is renamed as its job changes, and the transcript's
        // newest line is the answer — so the service has to take the newer one
        // rather than keep the first thing it was ever told.
        let pool = common::fresh_db().await;
        let app = app(pool.clone());

        digest_called(&app, "sess-renamed", Some("scanner")).await;
        digest_called(&app, "sess-renamed", Some("observe")).await;
        assert_eq!(
            stored_name(&pool, "sess-renamed").await.as_deref(),
            Some("observe"),
            "a rename in Claude Code did not reach the service"
        );
    }

    #[tokio::test]
    async fn saying_nothing_keeps_the_name_a_session_has() {
        // The absent header is the common case, not an error: an older CLI, a
        // transcript that cannot be read, a session started outside Claude Code.
        // Blanking the name on those would empty the column on the next prompt.
        let pool = common::fresh_db().await;
        let app = app(pool.clone());

        digest_called(&app, "sess-quiet", Some("recall")).await;
        digest_called(&app, "sess-quiet", None).await;
        assert_eq!(
            stored_name(&pool, "sess-quiet").await.as_deref(),
            Some("recall"),
            "a request that said nothing erased the name"
        );
    }

    /// A one-shot `claude -p` reads one digest and never returns. Recorded, they
    /// were all but a few of the sessions there were.
    #[tokio::test]
    async fn a_reader_with_no_name_and_no_row_is_not_recorded() {
        let pool = common::fresh_db().await;
        let app = app(pool.clone());

        digest_called(&app, "11111111-2222-3333-4444-555555555555", None).await;
        let known = sessions::list(&pool).await.expect("listing");
        assert!(known.is_empty(), "{known:?}");
    }

    #[tokio::test]
    async fn a_recorded_session_reading_without_a_name_is_still_seen() {
        let pool = common::fresh_db().await;
        let app = app(pool.clone());
        sessions::touch(&pool, "sess-quiet", Some("recall"))
            .await
            .expect("a session");
        sqlx::query("UPDATE sessions SET last_seen = NOW() - INTERVAL 1 DAY")
            .execute(&pool)
            .await
            .expect("ageing it");

        digest_called(&app, "sess-quiet", None).await;
        let seen = sessions::list(&pool).await.expect("listing")[0].last_seen;
        assert!(
            chrono::Utc::now() - seen < chrono::Duration::minutes(5),
            "last seen {seen}"
        );
    }

    #[tokio::test]
    async fn a_name_beyond_ascii_is_recorded_as_written() {
        let pool = common::fresh_db().await;
        let app = app(pool.clone());
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/api/digest")
                    .header("Authorization", format!("Bearer {TOKEN}"))
                    .header("X-Session-Id", "sess-accent")
                    .header(
                        "X-Session-Name",
                        axum::http::HeaderValue::from_bytes("café".as_bytes()).unwrap(),
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("the router answered");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            stored_name(&pool, "sess-accent").await.as_deref(),
            Some("café")
        );
    }

    /// The refusal `sessions::touch` gives a wrong id is not lost by reading first.
    #[tokio::test]
    async fn an_id_that_is_a_conversations_name_is_refused_at_the_digest() {
        let pool = common::fresh_db().await;
        let app = app(pool.clone());
        sessions::touch(
            &pool,
            "d5c6955f-a76d-45af-b48e-f9ecc92225a0",
            Some("recall"),
        )
        .await
        .expect("the real one");
        let res = app
            .oneshot(
                Request::builder()
                    .uri("/api/digest")
                    .header("Authorization", format!("Bearer {TOKEN}"))
                    .header("X-Session-Id", "recall")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("the router answered");
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_person_reading_a_digest_cannot_name_the_session() {
        // The user's browser can pass `?session=`, and it is not that
        // conversation. Whatever header it carries is about itself.
        let pool = common::fresh_db().await;
        let app = app(pool.clone());
        sessions::touch(&pool, "sess-watched", Some("health"))
            .await
            .expect("a named session");

        let cookie = create_session(
            SECRET,
            &UserSession {
                user_id: "user".into(),
                display_name: "User".into(),
            },
        );
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/digest?session=sess-watched")
                    .method("GET")
                    .header("Cookie", format!("session={cookie}"))
                    .header("X-Session-Name", "not-its-name")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("the router answered");
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            stored_name(&pool, "sess-watched").await.as_deref(),
            Some("health"),
            "a reader renamed the session it was reading"
        );
    }
}

/// The pile alone, through its route, paired with `tests/selection.rs`: a route
/// dropping `unheld=true` would answer `--pile` with every task.
mod pile {
    use super::*;

    async fn pile_list(app: &axum::Router, query: &str) -> Vec<String> {
        pile_tasks(app, query)
            .await
            .into_iter()
            .map(|t| t["subject"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    /// **Ids are not predictable across the suite.** `fresh_db` does not reset
    /// the counter, so the fourth task filed here is `#4` only in whichever test
    /// runs first.
    async fn pile_tasks(app: &axum::Router, query: &str) -> Vec<serde_json::Value> {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/tasks?{query}"))
                    .method("GET")
                    .header("Authorization", format!("Bearer {TOKEN}"))
                    .header("X-Session-Id", "sess-1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .expect("the router answered");
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 256 * 1024)
            .await
            .expect("a body");
        serde_json::from_slice::<Vec<serde_json::Value>>(&body).expect("a task array")
    }

    #[tokio::test]
    async fn the_route_answers_with_the_unheld_and_nothing_else() {
        let pool = common::fresh_db().await;
        seed(&pool).await;
        let app = app(pool);

        let pile = pile_list(&app, "unheld=true").await;
        assert_eq!(
            pile,
            vec!["PILE, for whoever picks it up".to_string()],
            "the pile answer carried held work: {pile:?}"
        );
    }

    #[tokio::test]
    async fn a_session_id_does_not_narrow_the_pile_to_nothing() {
        // The CLI does not send one, but the parameter is public and a caller
        // may. Intersecting would answer with an empty list, which reads as an
        // empty pile — a wrong answer that looks like a fine one.
        let pool = common::fresh_db().await;
        seed(&pool).await;
        let app = app(pool);

        let pile = pile_list(&app, "unheld=true&session=sess-1").await;
        assert_eq!(
            pile,
            vec!["PILE, for whoever picks it up".to_string()],
            "a holder narrowed a question that has no holder: {pile:?}"
        );
    }

    #[tokio::test]
    async fn the_pile_is_not_what_a_bare_list_widens_to() {
        // `pile=true` widens to own-plus-unheld; `unheld=true` narrows to the
        // unheld. Confusing the two is exactly the miscount this closes.
        let pool = common::fresh_db().await;
        seed(&pool).await;
        let app = app(pool);

        let widened = pile_list(&app, "session=sess-1&pile=true").await;
        let narrowed = pile_list(&app, "unheld=true").await;
        assert!(widened.iter().any(|s| s == "MINE to do"), "{widened:?}");
        assert!(
            !narrowed.iter().any(|s| s == "MINE to do"),
            "the narrow question answered with the caller's own work: {narrowed:?}"
        );
    }

    /// The pile is open by construction: closing into it is refused, so `closed AND
    /// unheld` never exists and `--pile --done` equals `--pile`.
    #[tokio::test]
    async fn the_pile_never_holds_closed_work_however_it_is_asked() {
        let pool = common::fresh_db().await;
        seed(&pool).await;
        let app = app(pool.clone());
        let piled = pile_tasks(&app, "unheld=true").await;
        assert_eq!(piled.len(), 1, "the fixture");
        let id = piled[0]["id"].as_u64().expect("an id");

        // Closing it takes it on — the only way a pile task can close — so the
        // pile empties by the task gaining a holder rather than by hiding.
        repo::update(
            &pool,
            TaskId(id),
            repo::Change {
                status: Some(tasks::tasks::types::Status::Dropped),
                ..Default::default()
            },
            &Actor::Person("user".into()),
        )
        .await
        .expect("dropping it");

        assert!(
            pile_list(&app, "unheld=true").await.is_empty(),
            "a closed task stayed in the pile"
        );
        assert!(
            pile_list(&app, "unheld=true&done=true").await.is_empty(),
            "--done resurrected work that left the pile by being closed"
        );
    }
}

/// The hourly report through the real router: `tests/fleetwatch.rs` would keep
/// passing if this route stopped including the work tally.
mod reporting {
    use super::*;

    /// Record a command and hand back whatever the service said.
    async fn command_ran(app: &axum::Router, session: &str) -> serde_json::Value {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/commands")
                    .method("POST")
                    .header("Authorization", format!("Bearer {TOKEN}"))
                    .header("X-Session-Id", session)
                    .header("Content-Type", "application/json")
                    .body(Body::from(
                        r#"{"verb":"list","elapsed_ms":42,"outcome":"ok"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .expect("the router answered");
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 256 * 1024)
            .await
            .expect("a body");
        serde_json::from_slice(&body).expect("an answer")
    }

    #[tokio::test]
    async fn the_first_caller_of_the_hour_is_handed_the_work_as_well_as_the_timings() {
        let pool = common::fresh_db().await;
        seed(&pool).await;
        let app = app(pool);

        let carried = command_ran(&app, "sess-1").await;
        let report = carried
            .get("report")
            .filter(|r| !r.is_null())
            .expect("the first caller of the hour carries the report");

        assert!(report.get("commands").is_some(), "{report}");
        assert!(report.get("checks").is_some(), "{report}");
        // `seed` files four tasks, one of them unheld.
        let work = report.get("work").expect("the backlog is in the report");
        assert_eq!(work["open"], 4, "{work}");
        assert_eq!(work["unheld"], 1, "the pile is its own number: {work}");
        assert_eq!(work["sprawling"], 0, "{work}");
    }

    #[tokio::test]
    async fn a_part_that_cannot_be_read_is_left_out_and_never_zero() {
        let pool = common::fresh_db().await;
        seed(&pool).await;
        // An outcome this version does not know: `checks::recent` refuses the read.
        sqlx::query(
            "INSERT INTO check_run (ran_at, kind, session, input_chars, elapsed_ms, outcome) \
             VALUES (NOW(), 'filing', 'sess-0', 1, 1, 'pondered')",
        )
        .execute(&pool)
        .await
        .expect("a newer version's row");

        let report = command_ran(&app(pool), "sess-1").await["report"].clone();
        assert!(report.get("checks").is_none(), "{report}");
        assert_eq!(report["work"]["open"], 4, "the rest still goes: {report}");
    }

    #[tokio::test]
    async fn only_one_caller_an_hour_pays_for_it() {
        // The guard that keeps this off the hot path. Every command posts
        // here, so the second caller must get nothing.
        let pool = common::fresh_db().await;
        seed(&pool).await;
        let app = app(pool);

        assert!(command_ran(&app, "sess-1").await.get("report").is_some());
        let second = command_ran(&app, "sess-2").await;
        assert!(
            second.get("report").is_none() || second["report"].is_null(),
            "a second caller inside the hour was also handed the job: {second}"
        );
    }
}

/// Requests about a conversation the service has never seen.
mod strangers {
    use super::*;

    async fn answer(app: &axum::Router, req: Request<Body>) -> StatusCode {
        app.clone()
            .oneshot(req)
            .await
            .expect("the router answered")
            .status()
    }

    fn as_owner(method: &str, uri: &str) -> axum::http::request::Builder {
        let cookie = create_session(
            SECRET,
            &UserSession {
                user_id: "user".into(),
                display_name: "User".into(),
            },
        );
        Request::builder()
            .uri(uri)
            .method(method)
            .header("Cookie", format!("session={cookie}"))
            .header("Content-Type", "application/json")
    }

    fn focus(session: &str, task: TaskId, minutes: i64) -> Request<Body> {
        Request::builder()
            .uri("/api/focus")
            .method("POST")
            .header("Authorization", format!("Bearer {TOKEN}"))
            .header("X-Session-Id", session)
            .header("Content-Type", "application/json")
            .body(Body::from(format!(
                r#"{{"tasks":[{task}],"minutes":{minutes}}}"#
            )))
            .unwrap()
    }

    #[tokio::test]
    async fn a_person_cannot_bring_one_into_being() {
        let pool = common::fresh_db().await;
        let app = app(pool.clone());

        let read = as_owner("GET", "/api/digest?session=no-such-one")
            .body(Body::empty())
            .unwrap();
        assert_eq!(answer(&app, read).await, StatusCode::OK);
        let named = as_owner("PATCH", "/api/sessions/no-such-one")
            .body(Body::from(r#"{"name":"ghost"}"#))
            .unwrap();
        assert_eq!(answer(&app, named).await, StatusCode::FORBIDDEN);

        let known = sessions::list(&pool).await.expect("listing");
        assert!(known.is_empty(), "{known:?}");
    }

    #[tokio::test]
    async fn a_session_may_focus_before_anything_else() {
        let pool = common::fresh_db().await;
        seed(&pool).await;
        let task = repo::list(&pool, &repo::Filter::default())
            .await
            .expect("listing")[0]
            .id;
        let app = app(pool.clone());

        assert_eq!(
            answer(&app, focus("sess-new", task, 60)).await,
            StatusCode::OK
        );
        let now = tasks::tasks::focus::current(&pool, "sess-new")
            .await
            .expect("reading");
        assert!(now.is_some(), "the focus was accepted and lost");
    }

    #[tokio::test]
    async fn a_period_too_large_to_hold_is_refused() {
        let pool = common::fresh_db().await;
        let app = app(pool);
        assert_eq!(
            answer(&app, focus("sess-1", TaskId(1), i64::MAX)).await,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn a_verb_the_table_cannot_hold_is_the_callers_mistake() {
        let pool = common::fresh_db().await;
        let app = app(pool);
        let req = Request::builder()
            .uri("/api/commands")
            .method("POST")
            .header("Authorization", format!("Bearer {TOKEN}"))
            .header("X-Session-Id", "sess-1")
            .header("Content-Type", "application/json")
            .body(Body::from(
                serde_json::json!({"verb": "x".repeat(33), "elapsed_ms": 1, "outcome": "ok"})
                    .to_string(),
            ))
            .unwrap();
        assert_eq!(answer(&app, req).await, StatusCode::BAD_REQUEST);
    }
}
