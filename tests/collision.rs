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
