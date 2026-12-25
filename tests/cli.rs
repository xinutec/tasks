//! The `task` binary against a real service, for what only the two together
//! show: what is refused before a model is asked, and what a command leaves
//! behind.
//!
//! `PATH` holds a stand-in `claude` and nothing else. That also hides
//! `security`, whose token would send a test's timings to the live fleetwatch.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use sqlx::MySqlPool;
use tasks::config::{AuthConfig, Config};
use tasks::routes;
use tasks::sessions;
use tasks::state::AppState;
use tasks::tasks::checks::{self, Outcome};
use tasks::tasks::repo::{self, Filter, NewTask};
use tasks::tasks::types::{Actor, Ranking, Status, TaskDetail, TaskId};

const TOKEN: &str = "test-agent-token";
const SESSION: &str = "11111111-1111-1111-1111-111111111111";

struct Machine {
    home: PathBuf,
    url: String,
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

struct Said {
    ok: bool,
    err: String,
}

impl Machine {
    /// A service on `pool`, and a home whose `claude` runs `answer` (shell).
    async fn with(name: &str, pool: &MySqlPool, answer: &str) -> Self {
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
            agent_token: Some(TOKEN.into()),
            reader_token: None,
        };
        let app = routes::router(AppState::new(cfg, pool.clone(), reqwest::Client::new()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serving") });

        let home = std::env::temp_dir().join(format!("tasks-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("bin")).expect("a home");
        let claude = home.join("bin").join("claude");
        std::fs::write(
            &claude,
            format!(
                "#!/bin/sh\nwhile read -r _; do :; done\necho asked >> \"$HOME/asked\"\n{answer}\n"
            ),
        )
        .expect("a stand-in claude");
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755))
            .expect("made executable");
        sessions::touch(pool, SESSION, Some("tasks"))
            .await
            .expect("a session");
        Self { home, url }
    }

    async fn task(&self, args: &[&str]) -> Said {
        let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_task"))
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", self.home.join("bin"))
            .env("TASKS_URL", &self.url)
            .env("TASKS_TOKEN", TOKEN)
            .env("CLAUDE_CODE_SESSION_ID", SESSION)
            .output()
            .await
            .expect("running the CLI");
        Said {
            ok: out.status.success(),
            err: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    /// The prompt hook, as Claude Code runs it for `session`.
    async fn hook(&self, session: &str) {
        use tokio::io::AsyncWriteExt;
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_task"))
            .arg("hook")
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", self.home.join("bin"))
            .env("TASKS_URL", &self.url)
            .env("TASKS_TOKEN", TOKEN)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("running the hook");
        let payload = serde_json::json!({ "session_id": session }).to_string();
        let mut stdin = child.stdin.take().expect("a stdin");
        stdin
            .write_all(payload.as_bytes())
            .await
            .expect("a payload");
        drop(stdin);
        assert!(child.wait().await.expect("the hook ended").success());
    }

    /// A transcript in which Claude Code has named `session`.
    fn named(&self, session: &str, name: &str) {
        let dir = self.home.join(".claude").join("projects").join("-work");
        std::fs::create_dir_all(&dir).expect("a projects directory");
        // Byte for byte as Claude Code writes it: the reader matches the line's opening.
        let line =
            format!(r#"{{"type":"agent-name","agentName":"{name}","sessionId":"{session}"}}"#);
        std::fs::write(dir.join(format!("{session}.jsonl")), line).expect("a transcript");
    }

    fn asked_a_model(&self) -> bool {
        self.home.join("asked").exists()
    }

    fn home(&self) -> &Path {
        &self.home
    }
}

async fn filed(pool: &MySqlPool, subject: &str) -> TaskId {
    repo::create(
        pool,
        NewTask {
            subject: subject.into(),
            checked: true,
            not_duplicate_of: Vec::new(),
            body: "the filing".into(),
            priority: Ranking::Unassessed,
            due: None,
            blocked_on: Vec::new(),
            assignee: None,
            spare: None,
        },
        &Actor::Person("user".into()),
    )
    .await
    .expect("filing")
    .id
}

async fn read(pool: &MySqlPool, id: TaskId) -> TaskDetail {
    repo::get(pool, id).await.expect("reading").expect("there")
}

async fn how_many(pool: &MySqlPool) -> usize {
    repo::list(pool, &Filter::default())
        .await
        .expect("listing")
        .len()
}

#[tokio::test]
async fn a_filing_the_service_would_refuse_never_asks_a_model() {
    let pool = common::fresh_db().await;
    filed(&pool, "something to compare against").await;
    let mac = Machine::with("early", &pool, "echo NONE").await;

    let long = "x".repeat(201);
    for args in [
        &["add", "a new thing", "--priority", "P2", "--to", "nosuch"][..],
        &["add", &long, "--priority", "P2"][..],
    ] {
        let said = mac.task(args).await;
        assert!(!said.ok, "{args:?} was filed");
        assert!(!mac.asked_a_model(), "asked first: {}", said.err);
    }
    assert_eq!(how_many(&pool).await, 1);
}

#[tokio::test]
async fn a_close_that_is_refused_writes_no_note() {
    // Written first, the note would be there twice after the corrected re-run.
    let pool = common::fresh_db().await;
    let id = filed(&pool, "to be closed").await;
    let mac = Machine::with("close", &pool, "echo NONE").await;
    let id_arg = id.to_string();

    let said = mac
        .task(&["done", &id_arg, "--note", "it works", "--to", "nosuch"])
        .await;
    assert!(!said.ok);
    assert_eq!(read(&pool, id).await.body, "the filing");

    let said = mac.task(&["done", &id_arg, "--note", "it works"]).await;
    assert!(said.ok, "{}", said.err);
    let now = read(&pool, id).await;
    assert_eq!(now.body, "it works\n\nthe filing");
    assert_eq!(now.task.status, Status::Done);
}

#[tokio::test]
async fn a_check_whose_claude_failed_is_an_error_not_a_quiet_one() {
    let pool = common::fresh_db().await;
    filed(&pool, "something to compare against").await;
    let mac = Machine::with("failed", &pool, "echo 'Credit balance is too low'; exit 1").await;

    let said = mac.task(&["add", "a new thing", "--priority", "P2"]).await;
    assert!(said.ok, "a check that cannot run files: {}", said.err);
    assert!(mac.asked_a_model(), "the check was skipped");
    assert!(
        said.err.contains("duplicate check did not run"),
        "{}",
        said.err
    );
    assert_eq!(how_many(&pool).await, 2);
    let outcomes: Vec<Outcome> = checks::recent(&pool, 1)
        .await
        .expect("reading back")
        .iter()
        .map(|run| run.outcome)
        .collect();
    assert_eq!(outcomes, vec![Outcome::Error]);
}

#[tokio::test]
async fn reading_keeps_the_cached_digest_and_a_write_drops_it() {
    let pool = common::fresh_db().await;
    let id = filed(&pool, "to be started").await;
    let mac = Machine::with("cache", &pool, "echo NONE").await;
    let cached = tasks::hook::digest_cache_path(mac.home(), SESSION);
    std::fs::create_dir_all(cached.parent().expect("a directory")).expect("a cache");
    std::fs::write(&cached, "1 open task(s)").expect("a cached digest");

    assert!(mac.task(&["list"]).await.ok);
    assert!(cached.exists(), "a read dropped the cache");
    assert!(mac.task(&["start", &id.to_string()]).await.ok);
    assert!(!cached.exists(), "a write left a stale digest");
}

/// Its name is all that tells a conversation from a one-shot run, so the hook
/// has to say it: a new conversation is handed work by name before it has
/// written anything.
#[tokio::test]
async fn the_hook_records_a_named_conversation_and_no_one_shot_run() {
    let pool = common::fresh_db().await;
    let mac = Machine::with("hook", &pool, "echo NONE").await;
    let (named, one_shot) = (
        "22222222-2222-2222-2222-222222222222",
        "33333333-3333-3333-3333-333333333333",
    );
    mac.named(named, "phonos");

    mac.hook(named).await;
    mac.hook(one_shot).await;

    let known: Vec<(String, Option<String>)> = sessions::list(&pool)
        .await
        .expect("listing")
        .into_iter()
        .map(|s| (s.id, s.name))
        .filter(|(id, _)| id != SESSION)
        .collect();
    assert_eq!(known, [(named.to_string(), Some("phonos".to_string()))]);
}
