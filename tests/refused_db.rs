//! What the database refuses it refuses again, however often it is sent. So the answer is
//! not a 5xx, which a program that keeps its work for later sends again for ever.

mod common;

use axum::response::IntoResponse;
use tasks::error::AppError;

#[tokio::test]
async fn data_the_database_refuses_is_the_senders_to_change() {
    let pool = common::fresh_db().await;
    let mut conn = pool.acquire().await.unwrap();
    sqlx::raw_sql(
        "CREATE TEMPORARY TABLE kept (id INT PRIMARY KEY, name VARCHAR(5), kind ENUM('a'), n TINYINT)",
    )
    .execute(&mut *conn)
    .await
    .unwrap();
    for (sql, status, says) in [
        (
            "INSERT INTO kept (id, name) VALUES (1, 'longer')",
            400,
            "a text is too long for its field",
        ),
        (
            "INSERT INTO kept (id, n) VALUES (1, 999)",
            400,
            "a value does not fit its field",
        ),
        (
            "INSERT INTO kept (id, kind) VALUES (1, 'b')",
            400,
            "a value does not fit its field",
        ),
        (
            "INSERT INTO kept (id) VALUES (1), (1)",
            400,
            "that conflicts with what is already stored",
        ),
        // The statement is wrong here, and not the data.
        ("INSERT INTO kept (id) VALUES (1, 2)", 500, "internal error"),
    ] {
        let e = sqlx::raw_sql(sql).execute(&mut *conn).await.expect_err(sql);
        let e = anyhow::Error::from(e).context("saving");
        let answer = AppError::from(e).into_response();
        assert_eq!(answer.status().as_u16(), status, "{sql}");
        let body = axum::body::to_bytes(answer.into_body(), 1024)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["error"], says, "{sql}");
    }
}
