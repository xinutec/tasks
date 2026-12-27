//! Application error type with an axum `IntoResponse` so handlers can `?`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use sqlx::error::DatabaseError;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// No usable credential, or one that doesn't say who it is; the message tells
    /// a correct token without an `X-Session-Id` apart from a bad one.
    #[error("{0}")]
    Unauthorized(&'static str),

    #[error("not authorized")]
    Forbidden,

    #[error("not found")]
    NotFound,

    /// A request that can't be honoured as asked; the message is for the caller to fix it.
    #[error("{0}")]
    BadRequest(String),

    /// Anything unexpected → 500; body is generic, detail is logged. Data the
    /// database refused is a 400, said in words: `refused`.
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        AppError::Other(e.into())
    }
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        AppError::Other(e.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, msg) = match &self {
            AppError::Unauthorized(_) => (StatusCode::UNAUTHORIZED, self.to_string()),
            AppError::Forbidden => (StatusCode::FORBIDDEN, self.to_string()),
            AppError::NotFound => (StatusCode::NOT_FOUND, self.to_string()),
            AppError::BadRequest(_) => (StatusCode::BAD_REQUEST, self.to_string()),
            AppError::Other(e) => match refused(e) {
                Some(why) => {
                    tracing::warn!("refused by the database: {e:#}");
                    (StatusCode::BAD_REQUEST, why.to_string())
                }
                None => {
                    tracing::error!("internal error: {e:#}");
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "internal error".to_string(),
                    )
                }
            },
        };
        (status, Json(json!({ "error": msg }))).into_response()
    }
}

/// What to tell whoever sent data the database will not hold, by the class of its SQLSTATE;
/// `None` where the data is not to blame. Not a 5xx: sent again, it is refused again.
fn refused(e: &anyhow::Error) -> Option<&'static str> {
    let mut causes = e.chain();
    let db = causes.find_map(|e| e.downcast_ref::<Box<dyn DatabaseError>>())?;
    let state = db.code()?;
    match state.get(..2)? {
        "22" if state == "22001" => Some("a text is too long for its field"),
        "01" | "22" => Some("a value does not fit its field"),
        "23" => Some("that conflicts with what is already stored"),
        _ => None,
    }
}
