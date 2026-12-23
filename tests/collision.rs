//! Two conversations changing one task at the same moment.
//!
//! The later update has to compare against what the earlier one committed, not
//! against what it saw on arrival: a stale comparison skips a write, records a
//! move that did not happen, or takes a task somebody just started.
//!
//! Driven by hand, as in `body_add.rs`: `tokio::join!` rarely overlaps the part
//! that matters.

mod common;

use tasks::error::AppError;
use tasks::tasks::repo::{self, Change, NewTask};
use tasks::tasks::types::{
    Actor, Assignee, AssigneeKind, Priority, Ranking, Status, TaskDetail, TaskId, Updated,
};

fn me() -> Actor {
    Actor::Person("me".into())
}

async fn in_the_pile(pool: &sqlx::MySqlPool) -> TaskId {
    repo::create(
        pool,
        NewTask {
            subject: "a task two conversations reach for".into(),
            checked: true,
            not_duplicate_of: Vec::new(),
            body: "the filing".into(),
            priority: Ranking::At(Priority::P2),
            due: None,
            blocked_on: Vec::new(),
            assignee: Some(Assignee::nobody()),
            spare: Some("whoever is free".into()),
        },
        &Actor::Person("filer".into()),
    )
    .await
    .expect("filing")
    .id
}

/// What the other conversation commits first.
enum Theirs {
    Starts,
    Closes,
    RanksUrgent,
}

/// Hold the row, start `mine`, commit `theirs` while it waits, and return what
/// `mine` came back with.
async fn after_theirs(
    pool: &sqlx::MySqlPool,
    id: TaskId,
    theirs: Theirs,
    mine: Change,
) -> Result<Updated, AppError> {
    let mut tx = pool.begin().await.expect("their transaction");
    sqlx::query("SELECT id FROM tasks WHERE id = ? FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await
        .expect("their lock");

    let waiting = tokio::spawn({
        let pool = pool.clone();
        async move { repo::update(&pool, id, mine, &me()).await }
    });
    // Asserted, or a finished update would make this the sequential case.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!waiting.is_finished(), "the update did not wait");

    let write = match theirs {
        Theirs::Starts => sqlx::query(
            "UPDATE tasks SET status = 'doing', assignee_kind = 'person', \
             assignee_person = 'them' WHERE id = ?",
        ),
        Theirs::Closes => sqlx::query(
            "UPDATE tasks SET status = 'done', closed_at = NOW(), assignee_kind = 'person', \
             assignee_person = 'them' WHERE id = ?",
        ),
        Theirs::RanksUrgent => sqlx::query("UPDATE tasks SET priority = 'P0' WHERE id = ?"),
    };
    write.bind(id).execute(&mut *tx).await.expect("their write");
    tx.commit().await.expect("their commit");
    waiting.await.expect("joining")
}

async fn read(pool: &sqlx::MySqlPool, id: TaskId) -> TaskDetail {
    repo::get(pool, id).await.expect("reading").expect("there")
}

fn to(status: Status) -> Change {
    Change {
        status: Some(status),
        ..Change::default()
    }
}

#[tokio::test]
async fn starting_a_task_somebody_just_started_does_not_take_it() {
    let pool = common::fresh_db().await;
    let id = in_the_pile(&pool).await;

    after_theirs(&pool, id, Theirs::Starts, to(Status::Doing))
        .await
        .expect("starting");

    let now = read(&pool, id).await;
    assert_eq!(now.task.assignee.id.as_deref(), Some("them"));
}

#[tokio::test]
async fn closing_a_task_somebody_just_closed_keeps_their_credit() {
    let pool = common::fresh_db().await;
    let id = in_the_pile(&pool).await;

    after_theirs(&pool, id, Theirs::Closes, to(Status::Done))
        .await
        .expect("closing");

    let now = read(&pool, id).await;
    assert_eq!(now.task.assignee.id.as_deref(), Some("them"));
    assert!(
        now.events.iter().all(|event| event.kind != "status"),
        "a close that changed nothing was recorded: {:?}",
        now.events
    );
}

#[tokio::test]
async fn a_status_is_compared_with_what_was_just_committed() {
    // Open on arrival, closed by the time it writes: `open` is a real change.
    let pool = common::fresh_db().await;
    let id = in_the_pile(&pool).await;

    after_theirs(&pool, id, Theirs::Closes, to(Status::Open))
        .await
        .expect("reopening");

    assert_eq!(read(&pool, id).await.task.status, Status::Open);
}

#[tokio::test]
async fn a_rank_is_compared_with_what_was_just_committed() {
    let pool = common::fresh_db().await;
    let id = in_the_pile(&pool).await;

    after_theirs(
        &pool,
        id,
        Theirs::RanksUrgent,
        Change {
            priority: Some(Priority::P2),
            ..Change::default()
        },
    )
    .await
    .expect("ranking");

    let now = read(&pool, id).await;
    assert_eq!(now.task.priority, Some(Priority::P2));
    let ranked = now.events.iter().find(|event| event.kind == "ranked");
    assert_eq!(
        ranked.and_then(|event| event.detail.as_deref()),
        Some("P0 → P2")
    );
}

#[tokio::test]
async fn a_task_closed_meanwhile_cannot_be_handed_to_the_pile() {
    let pool = common::fresh_db().await;
    let id = in_the_pile(&pool).await;

    let refused = after_theirs(
        &pool,
        id,
        Theirs::Closes,
        Change {
            assignee: Some(Assignee::nobody()),
            ..Change::default()
        },
    )
    .await;

    assert!(matches!(refused, Err(AppError::BadRequest(_))));
    assert_eq!(
        read(&pool, id).await.task.assignee.kind,
        AssigneeKind::Person
    );
}

#[tokio::test]
async fn changing_a_task_that_is_not_there_is_not_found() {
    let pool = common::fresh_db().await;
    let id = in_the_pile(&pool).await;
    sqlx::query("DELETE FROM task_events WHERE task_id = ?")
        .bind(id)
        .execute(&pool)
        .await
        .expect("clearing its history");
    sqlx::query("DELETE FROM tasks WHERE id = ?")
        .bind(id)
        .execute(&pool)
        .await
        .expect("deleting it");

    let gone = repo::update(&pool, id, to(Status::Doing), &me()).await;
    assert!(matches!(gone, Err(AppError::NotFound)));
}

/// Rows two updates both reach only after their checks have passed.
enum Held {
    Tasks([TaskId; 2]),
    Session(&'static str),
}

/// Run both updates while `held` is locked, so each has made its checks before
/// either can commit, then let go.
async fn both(
    pool: &sqlx::MySqlPool,
    held: Held,
    first: (TaskId, Change),
    second: (TaskId, Change),
) -> [Result<Updated, AppError>; 2] {
    let mut tx = pool.begin().await.expect("a transaction");
    match held {
        Held::Tasks([one, two]) => {
            sqlx::query("SELECT id FROM tasks WHERE id IN (?, ?) FOR UPDATE")
                .bind(one)
                .bind(two)
                .execute(&mut *tx)
                .await
                .expect("locking tasks")
        }
        Held::Session(session) => sqlx::query("SELECT id FROM sessions WHERE id = ? FOR UPDATE")
            .bind(session)
            .execute(&mut *tx)
            .await
            .expect("locking a session"),
    };
    let start = |(id, change): (TaskId, Change)| {
        let pool = pool.clone();
        tokio::spawn(async move { repo::update(&pool, id, change, &me()).await })
    };
    let (first, second) = (start(first), start(second));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(
        !first.is_finished() && !second.is_finished(),
        "an update did not wait"
    );
    tx.rollback().await.expect("letting go");
    [
        first.await.expect("joining"),
        second.await.expect("joining"),
    ]
}

fn waits_for(blockers: &[TaskId]) -> Change {
    Change {
        blocked_on: Some(blockers.to_vec()),
        ..Change::default()
    }
}

/// One went through and the other was refused with a reason, not an error.
fn one_refused(outcomes: &[Result<Updated, AppError>; 2]) {
    let landed = outcomes.iter().filter(|o| o.is_ok()).count();
    let refused = outcomes
        .iter()
        .filter(|o| matches!(o, Err(AppError::BadRequest(_))))
        .count();
    let errors: Vec<_> = outcomes.iter().filter_map(|o| o.as_ref().err()).collect();
    assert_eq!((landed, refused), (1, 1), "{errors:?}");
}

#[tokio::test]
async fn two_links_made_at_once_cannot_close_a_loop() {
    // b waits for c and d waits for a; a → b and c → d together make the loop,
    // and share no row that would make either wait for the other.
    let pool = common::fresh_db().await;
    let a = in_the_pile(&pool).await;
    let b = in_the_pile(&pool).await;
    let c = in_the_pile(&pool).await;
    let d = in_the_pile(&pool).await;
    for (id, blocker) in [(b, c), (d, a)] {
        repo::update(&pool, id, waits_for(&[blocker]), &me())
            .await
            .expect("linking");
    }

    let outcomes = both(
        &pool,
        Held::Tasks([b, d]),
        (a, waits_for(&[b])),
        (c, waits_for(&[d])),
    )
    .await;
    one_refused(&outcomes);
}

#[tokio::test]
async fn two_tasks_told_to_wait_for_each_other_at_once_get_a_reason() {
    // Each link needs the other task's row, so without an order this deadlocks.
    // `shared` sorts first, which is where both are held.
    let pool = common::fresh_db().await;
    let shared = in_the_pile(&pool).await;
    let a = in_the_pile(&pool).await;
    let b = in_the_pile(&pool).await;

    let outcomes = both(
        &pool,
        Held::Tasks([shared, shared]),
        (a, waits_for(&[shared, b])),
        (b, waits_for(&[shared, a])),
    )
    .await;
    one_refused(&outcomes);
}

#[tokio::test]
async fn a_task_cannot_outrank_a_blocker_lowered_at_the_same_moment() {
    // Both end on the session, which is written after the ranks are checked.
    const SESSION: &str = "11111111-1111-1111-1111-111111111111";
    let pool = common::fresh_db().await;
    sqlx::query("INSERT INTO sessions (id) VALUES (?)")
        .bind(SESSION)
        .execute(&pool)
        .await
        .expect("a session");
    let blocker = in_the_pile(&pool).await;
    let waiting = in_the_pile(&pool).await;
    let ranked = |priority| Change {
        priority: Some(priority),
        assignee: Some(Assignee {
            kind: AssigneeKind::Session,
            id: Some(SESSION.into()),
            name: None,
        }),
        ..Change::default()
    };
    repo::update(
        &pool,
        blocker,
        Change {
            priority: Some(Priority::P1),
            ..Change::default()
        },
        &me(),
    )
    .await
    .expect("ranking the blocker");
    repo::update(&pool, waiting, waits_for(&[blocker]), &me())
        .await
        .expect("linking");

    let outcomes = both(
        &pool,
        Held::Session(SESSION),
        (waiting, ranked(Priority::P1)),
        (blocker, ranked(Priority::P2)),
    )
    .await;
    one_refused(&outcomes);
}
