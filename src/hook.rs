//! The prompt hook, `task hook`: Claude Code's `UserPromptSubmit` runs it on
//! every prompt, and what it prints joins the conversation: this session's
//! digest. That stays in the context and is re-sent with every turn after it,
//! so it prints only what is news.
//!
//! It asks the service across the VPN, so a digest younger than [`TTL`] is
//! served from a cache, and when the service cannot be reached the last one is
//! the answer: stale beats blocking, and both beat failing. A write drops the
//! cache ([`outdates`]): a session not shown the task it just filed may file it
//! again.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long a cached digest is served without asking. The list changes a few
/// times an hour, and a write drops the cache anyway.
pub const TTL: Duration = Duration::from_secs(60);

/// When a cache served because the service could not be reached is old enough
/// to say so. Under it, a line on every prompt would be the cost this refuses.
pub const STALE_AFTER: Duration = Duration::from_secs(3600);

/// How long an unchanged list may go unrepeated. Compaction removes the earlier
/// copies and cannot be seen from here. Replayed over real prompts, this halves
/// what printing every time costs; printing on change alone saves a little more,
/// and leaves some sessions hours without their list.
pub const REPRINT_AFTER: Duration = Duration::from_secs(1200);

/// Where the hook keeps its last answer for a session.
pub fn digest_cache_path(home: &Path, session: &str) -> PathBuf {
    home.join(".cache")
        .join("claude-tasks")
        .join(format!("{session}.txt"))
}

/// The last text actually printed to a session.
pub fn printed_path(home: &Path, session: &str) -> PathBuf {
    home.join(".cache")
        .join("claude-tasks")
        .join(format!("{session}.printed"))
}

/// Whether a request may have changed what a digest says. Not the report of a
/// command's own timing, which follows every command, reads included.
pub fn outdates(method: &reqwest::Method, path: &str) -> bool {
    method != reqwest::Method::GET && path != "/api/commands"
}

/// Drop a session's cached digest. Silent on failure: the write has happened,
/// and the cost is a briefly stale prompt.
pub fn forget_digest(home: &Path, session: &str) {
    let _ = std::fs::remove_file(digest_cache_path(home, session));
}

/// A file's text and age, or `None`.
fn aged(path: &Path) -> Option<(String, Duration)> {
    let text = std::fs::read_to_string(path).ok()?;
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let age = SystemTime::now()
        .duration_since(modified)
        .unwrap_or(Duration::ZERO);
    Some((text, age))
}

/// A failure costs a refetch or a repeat, never the prompt.
fn keep(path: &Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

/// The cached digest when it is young enough to serve without asking.
pub fn fresh(home: &Path, session: &str) -> Option<String> {
    aged(&digest_cache_path(home, session))
        .filter(|(_, age)| *age < TTL)
        .map(|(text, _)| text)
}

/// What to print once the service has been asked: its answer, kept for the
/// next prompt, or else the cache, said to be old past [`STALE_AFTER`], or
/// else nothing. Silence rather than "unreachable" on every prompt: a session
/// told that each time learns to ignore the one line this may spend.
pub fn settle(home: &Path, session: &str, fetched: Option<String>, service: &str) -> String {
    if let Some(text) = fetched {
        keep(&digest_cache_path(home, session), &text);
        return text;
    }
    match aged(&digest_cache_path(home, session)) {
        None => String::new(),
        Some((text, age)) if age > STALE_AFTER => {
            let hours = age.as_secs() / 3600;
            format!("{text}\n⚠ {service} could not be reached; this list is {hours}h old.")
        }
        Some((text, _)) => text,
    }
}

/// Is `body` news: different from what was last printed, or that copy old
/// enough that a compaction may have taken it? Records it when it is.
pub fn worth_printing(home: &Path, session: &str, body: &str) -> bool {
    if body.is_empty() {
        return false;
    }
    let path = printed_path(home, session);
    let news = match aged(&path) {
        Some((text, age)) => text != body || age >= REPRINT_AFTER,
        None => true,
    };
    if news {
        keep(&path, body);
    }
    news
}
