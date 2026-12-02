//! Thread links (docs/protocol.md, "Links"): every thread has one secret link, `<public
//! url>/s/<secret>`, that lets whoever has it read the thread and nothing more. The secret is 16
//! random bytes (base64url, 22 characters), not the thread's id. The database keeps its SHA-256,
//! to find the thread by (`threads.link_hash`), and the secret sealed for the thread
//! (`threads.link_enc`, `crypto::link_aad`), so that the participants can be shown it again. A
//! participant replaces it with a new one, and the old one stops working at once.
//!
//! A secret is never logged: neither the link nor the body that carries it.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::App;
use crate::auth::Reader;
use crate::crypto::{Key, link_aad};
use crate::error::ApiError;

/// Random bytes in a secret: 128 bits.
const SECRET_BYTES: usize = 16;

/// The most a `POST /api/link` body may take.
pub const MAX_BODY: usize = 1024;

/// A new secret for `thread`: its SHA-256, the secret sealed with `key` for the thread, and the
/// secret as a link shows it.
pub fn new(key: &Key, thread: &str) -> (Vec<u8>, Vec<u8>, String) {
    let mut secret = [0u8; SECRET_BYTES];
    rand::fill(&mut secret);
    (
        hash(&secret),
        key.seal(&link_aad(thread), &secret),
        URL_SAFE_NO_PAD.encode(secret),
    )
}

fn hash(secret: &[u8]) -> Vec<u8> {
    Sha256::digest(secret).to_vec()
}

/// The link of `thread` whose secret `sealed` holds, at `base`.
pub fn url(base: &str, key: &Key, thread: &str, sealed: &[u8]) -> Result<String, ApiError> {
    let secret = key.open(&link_aad(thread), sealed).ok_or_else(|| {
        tracing::error!(
            thread,
            "a thread's link does not open with the server's key"
        );
        ApiError::internal()
    })?;
    Ok(format!("{base}/s/{}", URL_SAFE_NO_PAD.encode(secret)))
}

/// The link of `thread`, for one of its participants: `None` when links are off.
pub fn of(conn: &Connection, app: &App, thread: &str) -> Result<Option<String>, ApiError> {
    let Some(base) = app.links() else {
        return Ok(None);
    };
    let sealed: Option<Vec<u8>> = conn.query_row(
        "SELECT link_enc FROM threads WHERE id = ?1",
        [thread],
        |r| r.get(0),
    )?;
    sealed
        .map(|sealed| url(base, app.key(), thread, &sealed))
        .transpose()
}

/// The secret in `link`: what follows its last `/s/`, or the whole of it, which must be a
/// secret's 22 characters.
fn secret_of(link: &str) -> Option<Vec<u8>> {
    let link = link.trim();
    decode(link.rsplit_once("/s/").map_or(link, |(_, s)| s))
}

/// A secret as a link shows it (22 characters of base64url), as its 16 bytes.
pub(crate) fn decode(secret: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(secret)
        .ok()
        .filter(|s| s.len() == SECRET_BYTES)
}

/// The thread whose link has `secret`, found by its hash (so no secret is compared byte by byte).
pub(crate) fn thread_of(conn: &Connection, secret: &[u8]) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT id FROM threads WHERE link_hash = ?1",
        [hash(secret)],
        |r| r.get(0),
    )
    .optional()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadRequest {
    link: String,
}

/// `POST /api/link`: the thread a link is to, read only, as `GET /api/timeline/threads/:id` shows
/// it, with `participant` (whether the reader takes part in it). Nothing changes: no note is
/// delivered or handled, no session seen, and the reader does not join the thread.
pub async fn read(
    State(app): State<Arc<App>>,
    reader: Reader,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, ApiError> {
    if app.links().is_none() {
        return Err(ApiError::links_off());
    }
    let body = body.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::too_large(StatusCode::PAYLOAD_TOO_LARGE, "request body over 1 KiB")
        } else {
            ApiError::bad_request(e.body_text())
        }
    })?;
    // Not the error itself: it could quote the body.
    let req: ReadRequest = serde_json::from_slice(&body)
        .map_err(|_| ApiError::bad_request("the body must be {\"link\": \"…\"}"))?;
    let conn = app.db();
    let thread = match secret_of(&req.link) {
        Some(secret) => thread_of(&conn, &secret)?,
        None => None,
    };
    let unknown = || {
        ApiError::not_found(
            "no thread has this link: it was replaced by a new one, or never was a thread's",
        )
    };
    let thread = thread.ok_or_else(unknown)?;
    let (out, participant) =
        crate::timeline::full(&conn, &app, &reader, &thread, true)?.ok_or_else(unknown)?;
    tracing::info!(person = %reader.handle, %thread, participant, "link read");
    let mut out = serde_json::to_value(out).map_err(|_| ApiError::internal())?;
    out["participant"] = participant.into();
    Ok(Json(out))
}

/// `POST /api/threads/:id/link`: a participant replaces the thread's link with a new one. The old
/// one stops working at once.
pub async fn renew(
    State(app): State<Arc<App>>,
    reader: Reader,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<Value>, ApiError> {
    let Some(base) = app.links() else {
        return Err(ApiError::links_off());
    };
    let Path(id) = id.map_err(|_| ApiError::not_found("no such thread"))?;
    let conn = app.db();
    let (hash, sealed, secret) = new(app.key(), &id);
    let changed = conn.execute(
        "UPDATE threads SET link_hash = ?3, link_enc = ?4
         WHERE id = ?1
           AND EXISTS (SELECT 1 FROM participants WHERE thread_id = ?1 AND person_id = ?2)",
        params![id, reader.person_id, hash, sealed],
    )?;
    if changed == 0 {
        return Err(ApiError::not_found("no such thread"));
    }
    tracing::info!(person = %reader.handle, thread = %id, "link replaced");
    Ok(Json(json!({ "link": format!("{base}/s/{secret}") })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_16_random_bytes_kept_by_hash_and_sealed_for_its_thread() {
        let key = Key::random();
        let (h, sealed, secret) = new(&key, "r_aaaaaaaaaaaa");
        assert_eq!(secret.len(), 22);
        let raw = URL_SAFE_NO_PAD.decode(&secret).unwrap();
        assert_eq!(h, hash(&raw));
        assert_eq!(
            url("https://relevo.test", &key, "r_aaaaaaaaaaaa", &sealed).unwrap(),
            format!("https://relevo.test/s/{secret}")
        );
        // Sealed for its thread only, and not in the clear.
        assert!(url("https://relevo.test", &key, "r_bbbbbbbbbbbb", &sealed).is_err());
        assert!(!sealed.windows(raw.len()).any(|w| w == raw.as_slice()));
        assert_ne!(new(&key, "r_aaaaaaaaaaaa").2, secret);
    }

    #[test]
    fn a_link_is_read_from_its_url_or_its_secret_alone() {
        let (_, _, secret) = new(&Key::random(), "r_aaaaaaaaaaaa");
        let raw = URL_SAFE_NO_PAD.decode(&secret).unwrap();
        for link in [
            secret.clone(),
            format!("https://relevo.test:7878/s/{secret}"),
            format!("  http://10.0.0.5/s/{secret}\n"),
        ] {
            assert_eq!(secret_of(&link), Some(raw.clone()), "{link}");
        }
        for link in [
            String::new(),
            "/s/".to_string(),
            format!("{secret}/"),
            format!("{secret}x"),
            secret[..21].to_string(),
            format!("https://relevo.test/s/{secret}?x=1"),
            "r_aaaaaaaaaaaa".to_string(),
        ] {
            assert_eq!(secret_of(&link), None, "{link}");
        }
    }
}
