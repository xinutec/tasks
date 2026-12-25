//! An edit made from text that has since been rewritten is refused. A page shows
//! a body for minutes before its edit arrives, and written blind it would undo
//! whatever a session wrote in between.

mod common;

use std::cell::Cell;
use std::collections::BTreeMap;

use tasks::error::AppError;
use tasks::tasks::repo::{self, Change, NewTask};
use tasks::tasks::types::{Actor, EventId, Priority, Ranking, Status, TaskId};

fn me() -> Actor {
    Actor::Person("user".into())
}

fn them() -> Actor {
    Actor::Person("someone-else".into())
}

async fn file(pool: &sqlx::MySqlPool) -> TaskId {
    repo::create(
        pool,
        NewTask {
            subject: "as filed".into(),
            checked: true,
            not_duplicate_of: Vec::new(),
            body: "the first body".into(),
            priority: Ranking::At(Priority::P2),
            due: None,
            blocked_on: Vec::new(),
            assignee: None,
            spare: None,
        },
        &me(),
    )
    .await
    .expect("filing")
    .id
}

async fn version(pool: &sqlx::MySqlPool, id: TaskId) -> EventId {
    repo::get(pool, id)
        .await
        .expect("reading")
        .expect("there")
        .text_version
}

fn body_from(text: &str, version: EventId) -> Change {
    Change {
        body: Some(text.into()),
        text_version: Some(version),
        ..Change::default()
    }
}

#[tokio::test]
async fn an_edit_made_from_the_text_as_it_stands_lands() {
    let pool = common::fresh_db().await;
    let id = file(&pool).await;
    let opened = version(&pool, id).await;

    repo::update(&pool, id, body_from("mine", opened), &me())
        .await
        .expect("editing the text that was read");

    assert_ne!(version(&pool, id).await, opened, "an edit is a new version");
}

#[tokio::test]
async fn an_edit_made_from_text_since_rewritten_is_refused_and_says_by_whom() {
    let pool = common::fresh_db().await;
    let id = file(&pool).await;
    let opened = version(&pool, id).await;
    repo::update(
        &pool,
        id,
        Change {
            body: Some("their rewrite".into()),
            ..Change::default()
        },
        &them(),
    )
    .await
    .expect("their edit");

    let refused = repo::update(&pool, id, body_from("mine", opened), &me()).await;
    let Err(AppError::BadRequest(said)) = refused else {
        panic!("a stale edit was not refused: {refused:?}");
    };
    assert!(said.contains("someone-else"), "{said}");
    let now = repo::get(&pool, id).await.expect("reading").expect("there");
    assert_eq!(now.body, "their rewrite", "the stale edit landed anyway");
}

/// A rename is a write of the text too: the subject and body are one version.
#[tokio::test]
async fn a_rename_in_between_refuses_it_as_well() {
    let pool = common::fresh_db().await;
    let id = file(&pool).await;
    let opened = version(&pool, id).await;
    repo::update(
        &pool,
        id,
        Change {
            subject: Some("renamed".into()),
            ..Change::default()
        },
        &them(),
    )
    .await
    .expect("their rename");

    let refused = repo::update(&pool, id, body_from("mine", opened), &me()).await;
    assert!(
        matches!(refused, Err(AppError::BadRequest(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_change_that_moves_no_text_is_no_new_version() {
    let pool = common::fresh_db().await;
    let id = file(&pool).await;
    let opened = version(&pool, id).await;
    repo::update(
        &pool,
        id,
        Change {
            status: Some(Status::Doing),
            priority: Some(Priority::P1),
            ..Change::default()
        },
        &them(),
    )
    .await
    .expect("starting and ranking");

    assert_eq!(version(&pool, id).await, opened);
    repo::update(&pool, id, body_from("mine", opened), &me())
        .await
        .expect("the text had not moved");
}

/// Old text given with a newer version would let an edit made from it through, over
/// the text in between. New text with an older one costs only a refusal too many.
#[tokio::test]
async fn a_text_read_while_it_is_rewritten_is_never_older_than_its_version() {
    let pool = common::fresh_db().await;
    let id = file(&pool).await;
    let mut version_of = BTreeMap::from([("the first body".into(), version(&pool, id).await.0)]);
    let written = Cell::new(false);
    let rewriting = async {
        for n in 0..40 {
            let text = format!("rewrite {n}");
            let change = Change {
                body: Some(text.clone()),
                ..Change::default()
            };
            repo::update(&pool, id, change, &them())
                .await
                .expect("rewriting");
            version_of.insert(text, version(&pool, id).await.0);
        }
        written.set(true);
    };
    let reading = async {
        let mut read = Vec::new();
        while !written.get() {
            let seen = repo::get(&pool, id).await.expect("reading").expect("there");
            read.push((seen.body, seen.text_version.0));
        }
        read
    };

    let ((), read) = tokio::join!(rewriting, reading);
    for (text, version) in &read {
        assert!(
            version_of[text] >= *version,
            "{text:?}, version {}, was given as version {version}",
            version_of[text]
        );
    }
}

/// The CLI's path: `--prepend` and `--body` say no version and are not checked.
#[tokio::test]
async fn an_edit_that_names_no_version_is_not_checked() {
    let pool = common::fresh_db().await;
    let id = file(&pool).await;
    for text in ["one", "two"] {
        repo::update(
            &pool,
            id,
            Change {
                body: Some(text.into()),
                ..Change::default()
            },
            &them(),
        )
        .await
        .expect("an unchecked edit");
    }
}
