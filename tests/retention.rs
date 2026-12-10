//! Retention (`serve --retain-days N`, `crate::retention`), through the HTTP router: what a pass
//! deletes, what it leaves alone, and the hour between passes.

use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use relevo::{App, Clock, api, db};
use serde_json::{Value, json};
use tower::ServiceExt;

const T0: i64 = 1_794_134_460; // 2026-11-08T10:41:00Z
const DAY: i64 = 86_400;
const BASE: &str = "https://relevo.test:7878";

struct Team {
    app: Arc<App>,
    tokens: HashMap<String, String>,
}

/// Ana and Bob on a database in memory, on a fixed clock, with thread links on. With `days`, the
/// server deletes the threads whose last note is older than that many days.
fn team(days: Option<i64>) -> Team {
    let app = App::new(db::open(":memory:").unwrap(), Clock::fixed(T0), 5);
    app.links_on(BASE);
    if let Some(days) = days {
        app.retention_on(days);
    }
    let mut tokens = HashMap::new();
    {
        let conn = app.db();
        for h in ["ana", "bob"] {
            let token = db::invite(&conn, h, &h.to_uppercase(), None, "laptop", T0).unwrap();
            tokens.insert(h.to_string(), token.secret);
        }
        db::add_team(&conn, "backend", Some("BACKEND"), T0).unwrap();
        let members = vec!["ana".to_string(), "bob".to_string()];
        db::join_team(&conn, "backend", &members).unwrap();
    }
    Team { app, tokens }
}

impl Team {
    async fn call(
        &self,
        who: Option<&str>,
        method: &str,
        uri: &str,
        body: Body,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json");
        if let Some(who) = who {
            req = req.header("authorization", format!("Bearer {}", self.tokens[who]));
        }
        let res = api::router(self.app.clone())
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn get(&self, who: &str, uri: &str) -> (StatusCode, Value) {
        self.call(Some(who), "GET", uri, Body::empty()).await
    }

    async fn post(&self, who: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        self.call(Some(who), "POST", uri, Body::from(body.to_string()))
            .await
    }

    async fn send(&self, who: &str, body: Value) -> (StatusCode, Value) {
        self.post(who, "/api/send", body).await
    }

    /// Sends and expects success; returns the thread id.
    async fn ok(&self, who: &str, body: Value) -> String {
        let (status, v) = self.send(who, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["thread"].as_str().unwrap().to_string()
    }

    async fn inbox(&self, who: &str) -> Value {
        let (status, v) = self.get(who, "/api/inbox").await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    /// The ids of `who`'s inbox, in order.
    async fn inbox_ids(&self, who: &str) -> Vec<String> {
        self.inbox(who).await["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap().to_string())
            .collect()
    }

    /// One number from the database, as the tests see it.
    fn count(&self, sql: &str) -> i64 {
        self.app.db().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// What `meta` says for `key`.
    fn meta(&self, key: &str) -> Option<String> {
        self.app
            .db()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .ok()
    }

    fn advance(&self, secs: i64) {
        self.app.clock.advance(secs);
    }
}

#[tokio::test]
async fn nothing_is_deleted_while_retention_is_off() {
    let t = team(None);
    let asked = t
        .ok("ana", json!({"text": "@bob me debes la revisión"}))
        .await;
    t.advance(400 * DAY);
    // Every request runs a pass when retention is on; with it off, the oldest thread stays.
    assert_eq!(t.inbox_ids("bob").await, vec![asked.clone()]);
    let (status, _) = t.get("bob", &format!("/api/threads/{asked}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t.count("SELECT count(*) FROM notes"), 1);
}

#[tokio::test]
async fn a_thread_whose_last_note_is_old_enough_goes_with_everything_kept_about_it() {
    let t = team(Some(90));
    let old = t
        .ok("ana", json!({"text": "@backend la migración de la 0.8"}))
        .await;
    let kept = t.ok("ana", json!({"text": "@bob esto es de hoy"})).await;
    t.advance(100 * DAY);
    // Bob writes today: the request is what runs the pass, after answering him.
    t.ok("bob", json!({"thread": kept, "text": "hoy también"}))
        .await;

    assert_eq!(t.inbox_ids("ana").await, vec![kept.clone()]);
    let (status, v) = t.get("ana", &format!("/api/threads/{old}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    for table in [
        "notes",
        "participants",
        "session_threads",
        "thread_teams",
        "thread_closes",
        "send_keys",
    ] {
        assert_eq!(
            t.count(&format!(
                "SELECT count(*) FROM {table} WHERE thread_id = '{old}'"
            )),
            0,
            "{table} kept rows of a retired thread"
        );
    }
    assert_eq!(
        t.count(&format!("SELECT count(*) FROM threads WHERE id = '{old}'")),
        0
    );
    // The thread still in use keeps every one of its notes, however old the first is.
    assert_eq!(
        t.count(&format!(
            "SELECT count(*) FROM notes WHERE thread_id = '{kept}'"
        )),
        2
    );
    // And the timeline does not offer what is gone.
    let (status, v) = t.get("ana", "/api/timeline?tab=threads").await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(
        v["threads"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["id"] != old)
    );
}

#[tokio::test]
async fn a_thread_still_in_use_keeps_every_one_of_its_notes() {
    let t = team(Some(90));
    let thread = t
        .ok("ana", json!({"text": "@bob primero, hace 200 días"}))
        .await;
    t.ok("bob", json!({"thread": thread.clone(), "text": "segundo"}))
        .await;
    t.advance(200 * DAY);
    // The reply that rescues the thread is itself the request that runs the pass: it lands first,
    // so the thread is not old any more when the pass looks.
    let (status, v) = t
        .send(
            "ana",
            json!({"thread": thread.clone(), "text": "tercero, hoy"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        t.count(&format!(
            "SELECT count(*) FROM notes WHERE thread_id = '{thread}'"
        )),
        3
    );
}

#[tokio::test]
async fn a_wait_of_more_than_the_retention_is_not_a_wait() {
    let t = team(Some(90));
    let asked = t
        .ok("ana", json!({"text": "@bob me debes la revisión"}))
        .await;
    t.advance(100 * DAY);
    // Any request runs the pass, after it is answered; Bob never answers, so the next inbox is
    // already without it.
    t.inbox("bob").await;
    let board = t.inbox("bob").await;
    assert_eq!(board["threads"], json!([]), "{board}");
    assert_eq!(
        t.count(&format!(
            "SELECT count(*) FROM threads WHERE id = '{asked}'"
        )),
        0
    );
    assert_eq!(
        t.count("SELECT count(*) FROM participants WHERE waiting = 1"),
        0,
        "a pending note of a retired thread is no longer pending"
    );
}

#[tokio::test]
async fn the_board_ages_out_like_any_other_thread() {
    let t = team(Some(90));
    let board = t
        .ok("ana", json!({"text": "nota del tablero, hace 100 días"}))
        .await;
    t.advance(100 * DAY);
    t.inbox("ana").await;
    assert_eq!(
        t.count(&format!(
            "SELECT count(*) FROM threads WHERE id = '{board}'"
        )),
        0
    );
    let (status, v) = t.get("ana", "/api/timeline?tab=board").await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["threads"], json!([]));
}

#[tokio::test]
async fn a_retired_threads_link_stops_working() {
    let t = team(Some(90));
    let (status, sent) = t.send("ana", json!({"text": "@bob algo de ayer"})).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let link = sent["link"].as_str().unwrap().to_string();
    let thread = sent["thread"].as_str().unwrap().to_string();
    t.advance(100 * DAY);
    t.inbox("bob").await;
    assert_eq!(
        t.count(&format!(
            "SELECT count(*) FROM threads WHERE id = '{thread}'"
        )),
        0
    );
    let (status, v) = t.post("ana", "/api/link", json!({ "link": link })).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
}

#[tokio::test]
async fn the_replay_of_a_keyed_send_whose_thread_is_gone_is_a_new_send() {
    let t = team(Some(90));
    let (status, first) = t
        .send("ana", json!({"text": "@bob con clave", "key": "k1"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let thread = first["thread"].as_str().unwrap().to_string();
    t.advance(100 * DAY);
    t.inbox("bob").await;
    // The thread is gone, so there is no first result to replay: the send is refused as one to a
    // thread that does not exist.
    let (status, v) = t
        .send(
            "ana",
            json!({"thread": thread, "text": "otra vez", "key": "k1"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"]["code"], "NOT_FOUND");
}

#[tokio::test]
async fn the_context_of_a_retired_note_goes_with_it() {
    let t = team(Some(90));
    // A note from a session with a context: `note_contexts` keeps it, by the note's `seq`.
    let res = api::router(t.app.clone())
        .oneshot(
            Request::post("/api/send")
                .header("authorization", format!("Bearer {}", t.tokens["ana"]))
                .header("relevo-session", "term-0001")
                .header("relevo-context", "pagos-api")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "text": "@backend contexto de hace 100 días" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v.get("thread").is_some(), "{v}");
    assert_eq!(t.count("SELECT count(*) FROM note_contexts"), 1);
    t.advance(100 * DAY);
    t.inbox("ana").await;
    assert_eq!(t.count("SELECT count(*) FROM notes"), 0);
    assert_eq!(
        t.count("SELECT count(*) FROM note_contexts"),
        0,
        "no context may outlive the note it belongs to"
    );
}

#[tokio::test]
async fn a_pass_runs_at_most_once_an_hour() {
    let t = team(Some(90));
    t.ok("ana", json!({"text": "@bob de ayer"})).await;
    t.advance(100 * DAY);
    t.inbox("ana").await;
    let first = t
        .meta("retention_at")
        .expect("the pass recorded when it ran");
    // Within the hour, a request does not make another pass.
    t.advance(3600 - 1);
    t.inbox("bob").await;
    assert_eq!(t.meta("retention_at").unwrap(), first);
    // An hour after the last one, it does.
    t.advance(1);
    t.inbox("bob").await;
    assert_ne!(t.meta("retention_at").unwrap(), first);
}

#[tokio::test]
async fn a_pass_survives_a_restart() {
    // The hour is kept in the database, so a server that starts again does not pass twice.
    let dir = std::env::temp_dir().join(db::random_id("relevo-retention-"));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("relevo.db");
    let path = path.to_str().unwrap();
    let conn = db::open(path).unwrap();
    let ana = db::invite(&conn, "ana", "Ana", None, "laptop", T0).unwrap();
    let bob = db::invite(&conn, "bob", "Bob", None, "laptop", T0).unwrap();
    let app = App::new(conn, Clock::fixed(T0), 5);
    let send = |app: &Arc<App>, token: &str, body: Value| {
        let app = app.clone();
        let token = token.to_string();
        async move {
            let res = api::router(app)
                .oneshot(
                    Request::post("/api/send")
                        .header("authorization", format!("Bearer {token}"))
                        .header("content-type", "application/json")
                        .body(Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = res.status();
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        }
    };
    app.retention_on(90);
    let (status, v) = send(&app, &ana.secret, json!({"text": "@bob de hace 100 días"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let thread = v["thread"].as_str().unwrap().to_string();
    app.clock.advance(100 * DAY);
    // A request now: the pass deletes it, and the file is written again (`VACUUM`).
    let (status, _) = send(&app, &bob.secret, json!({"text": "@ana hoy"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        app.db()
            .query_row(
                "SELECT count(*) FROM threads WHERE id = ?1",
                [&thread],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let sound: String = app
        .db()
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sound, "ok");
    drop(app);
    // The same database opens again, with the thread gone and the hour still recorded.
    let conn = db::open(path).unwrap();
    assert_eq!(
        conn.query_row("SELECT count(*) FROM threads", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    let last: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'retention_at'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(last, (T0 + 100 * DAY).to_string());
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_retention_shorter_than_a_week_is_refused() {
    let out = Command::new(env!("CARGO_BIN_EXE_relevo"))
        .arg("--db")
        .arg(":memory:")
        .args(["serve", "--retain-days", "6"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("at least 7"), "the refusal says why: {err}");
}
