//! Thread links (docs/protocol.md, "Links"), through the HTTP router: who sees a thread's link,
//! reading a thread by it without taking part, replacing it, and `--links false`.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use relevo::{App, Clock, api, db};
use serde_json::{Value, json};
use tower::ServiceExt;

const T0: i64 = 1_794_134_460; // 2026-11-08T10:41:00Z
const BASE: &str = "https://relevo.test:7878";

struct Team {
    app: Arc<App>,
    tokens: HashMap<String, String>,
}

/// Ana, Bob and Carl on a database in memory, links on unless `links` is false.
fn team(links: bool) -> Team {
    let app = App::new(db::open(":memory:").unwrap(), Clock::fixed(T0), 5);
    if links {
        app.links_on(&format!("{BASE}/"));
    }
    with_people(app)
}

fn with_people(app: Arc<App>) -> Team {
    let mut tokens = HashMap::new();
    {
        let conn = app.db();
        for h in ["ana", "bob", "carl"] {
            let token = db::invite(&conn, h, &h.to_uppercase(), None, "laptop", T0)
                .map(|t| t.secret)
                .or_else(|_| db::add_token(&conn, h, "laptop", T0).map(|t| t.secret))
                .unwrap();
            tokens.insert(h.to_string(), token);
        }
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

    async fn send(&self, who: &str, body: Value) -> Value {
        let (status, v) = self.post(who, "/api/send", body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    async fn read(&self, who: &str, link: &str) -> (StatusCode, Value) {
        self.post(who, "/api/link", json!({ "link": link })).await
    }

    async fn renew(&self, who: &str, thread: &str) -> (StatusCode, Value) {
        self.post(who, &format!("/api/threads/{thread}/link"), json!({}))
            .await
    }

    /// Everything the database keeps about who has what of a thread: delivery, handling,
    /// claims, sessions.
    fn state(&self) -> Vec<String> {
        let conn = self.app.db();
        let mut out = Vec::new();
        for table in ["participants", "session_threads", "sessions", "threads"] {
            let mut stmt = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let n = stmt.column_count();
            let rows = stmt
                .query_map([], |r| {
                    (0..n)
                        .map(|i| {
                            r.get::<_, rusqlite::types::Value>(i)
                                .map(|v| format!("{v:?}"))
                        })
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .unwrap();
            for row in rows {
                out.push(format!("{table}: {}", row.unwrap().join(", ")));
            }
        }
        out
    }
}

fn code(v: &Value) -> &str {
    v["error"]["code"].as_str().unwrap_or("")
}

/// The thread's link, as its participant `who` sees it in `thread`.
async fn link_of(t: &Team, who: &str, thread: &str) -> String {
    let (status, v) = t.get(who, &format!("/api/threads/{thread}")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v["link"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn every_participant_sees_the_threads_link_in_send_thread_and_the_timeline() {
    let t = team(true);
    let sent = t
        .send("ana", json!({ "text": "@bob Deploy tonight?" }))
        .await;
    let id = sent["thread"].as_str().unwrap();
    let link = sent["link"].as_str().unwrap();
    // `<public url>/s/<22 characters>`, the address's trailing slash dropped.
    let secret = link.strip_prefix(&format!("{BASE}/s/")).unwrap();
    assert_eq!(secret.len(), 22);
    assert!(
        secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    );
    assert!(!link.contains(id));

    assert_eq!(link_of(&t, "bob", id).await, link);
    let (status, v) = t.get("ana", "/api/timeline?tab=threads").await;
    assert_eq!(v["threads"][0]["link"], link, "{status} {v}");
    let (_, v) = t.get("bob", &format!("/api/timeline/threads/{id}")).await;
    assert_eq!(v["link"], link);
    // A reply carries it too, and so does a replay of a send with a key.
    let reply = json!({ "thread": id, "text": "Yes.", "key": "k1" });
    assert_eq!(t.send("bob", reply.clone()).await["link"], link);
    assert_eq!(t.send("bob", reply).await["link"], link);
    // The inbox does not.
    let (_, v) = t.get("ana", "/api/inbox").await;
    assert_eq!(v["threads"][0]["id"], id);
    assert!(v["threads"][0].get("link").is_none());

    // Each thread has its own, the global board's too (the release notes': tests/release.rs).
    let board = t.send("carl", json!({ "text": "Lunch on Friday." })).await;
    assert!(board["link"].as_str().unwrap().starts_with(BASE));
    assert_ne!(board["link"], link);

    // Someone who takes no part in the thread is never shown it.
    let (status, v) = t.get("carl", &format!("/api/threads/{id}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    let (status, v) = t.get("carl", &format!("/api/timeline/threads/{id}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    for tab in ["threads", "board"] {
        let (status, v) = t.get("carl", &format!("/api/timeline?tab={tab}")).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert!(!v.to_string().contains(secret), "{v}");
    }
}

#[tokio::test]
async fn a_link_reads_the_thread_and_changes_nothing() {
    let t = team(true);
    let sent = t
        .send("ana", json!({ "text": "@bob Rotate the staging password" }))
        .await;
    let id = sent["thread"].as_str().unwrap().to_string();
    let link = sent["link"].as_str().unwrap().to_string();
    t.send("bob", json!({ "thread": id, "text": "Done." }))
        .await;
    t.send("ana", json!({ "thread": id, "text": "Thanks!" }))
        .await;
    let before = t.state();

    // Carl takes no part in it: he reads it whole, as the timeline shows a thread.
    let (status, v) = t.read("carl", &link).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["participant"], false);
    assert_eq!(v["id"], id);
    assert_eq!(v["kind"], "direct");
    assert_eq!(v["title"], "@bob Rotate the staging password");
    assert_eq!(v["participants"], json!(["ana", "bob"]));
    let texts: Vec<&str> = v["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        ["@bob Rotate the staging password", "Done.", "Thanks!"]
    );
    assert_eq!(v["names"]["ana"], "ANA");
    assert_eq!(v["names"]["carl"], "CARL");
    assert_eq!((&v["named"], &v["pending"]), (&json!(false), &json!(false)));
    assert_eq!(v["handled_by_you"], false);
    assert!(v.get("link").is_none(), "{v}");
    // The session headers are not read: a malformed one is no error.
    let req = Request::post("/api/link")
        .header("authorization", format!("Bearer {}", t.tokens["carl"]))
        .header("relevo-session", "no")
        .header("relevo-context", "Not A Context!")
        .body(Body::from(json!({ "link": link }).to_string()))
        .unwrap();
    let res = api::router(t.app.clone()).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    // The secret alone works too.
    let secret = link.rsplit_once("/s/").unwrap().1;
    let (status, _) = t.read("carl", secret).await;
    assert_eq!(status, StatusCode::OK);
    // Nothing changed: no delivery, no handling, no claim, no session, and Carl did not join.
    assert_eq!(t.state(), before);
    let (status, v) = t.get("carl", &format!("/api/threads/{id}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    let (_, v) = t.get("carl", "/api/inbox").await;
    assert_eq!(v["threads"], json!([]));

    // He cannot write in it, nor claim it or mark it seen.
    for body in [
        json!({ "thread": id, "text": "Me too." }),
        json!({ "thread": id, "claim": true }),
        json!({ "thread": id, "seen": true }),
    ] {
        let (status, v) = t.post("carl", "/api/send", body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    }

    // A participant reading by the link is told so, and shown the link; nothing changes either.
    let before = t.state();
    let (status, v) = t.read("bob", &link).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["participant"], true);
    assert_eq!(v["named"], true);
    assert_eq!(v["link"], link.as_str());
    assert_eq!(t.state(), before);
}

#[tokio::test]
async fn a_participant_replaces_the_link_and_the_old_one_stops_working_at_once() {
    let t = team(true);
    let sent = t
        .send("ana", json!({ "text": "@bob Deploy tonight?" }))
        .await;
    let id = sent["thread"].as_str().unwrap();
    let old = sent["link"].as_str().unwrap().to_string();

    // Not someone who takes no part in it, nor a thread that does not exist.
    for (who, thread) in [("carl", id), ("ana", "r_nonexistent0")] {
        let (status, v) = t.renew(who, thread).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
        assert_eq!(code(&v), "NOT_FOUND");
    }
    assert_eq!(link_of(&t, "ana", id).await, old);

    let (status, v) = t.renew("bob", id).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let new = v["link"].as_str().unwrap().to_string();
    assert_ne!(new, old);
    assert!(new.starts_with(&format!("{BASE}/s/")));
    assert_eq!(link_of(&t, "ana", id).await, new);
    let (status, v) = t.read("carl", &old).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(code(&v), "NOT_FOUND");
    let (status, v) = t.read("carl", &new).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    // Nothing is written in the thread.
    assert_eq!(v["notes"].as_array().unwrap().len(), 1);
    // A replay of the send that opened it, with its key, carries the link as it is now.
    let opened = json!({ "text": "@bob Lunch?", "key": "k-lunch" });
    let first = t.send("ana", opened.clone()).await;
    let lunch = first["thread"].as_str().unwrap();
    let (_, v) = t.renew("ana", lunch).await;
    let again = t.send("ana", opened).await;
    assert_eq!(again["thread"], lunch);
    assert_eq!(again["link"], v["link"]);
    assert_ne!(again["link"], first["link"]);
    // No body needed.
    let (status, v) = t
        .call(
            Some("ana"),
            "POST",
            &format!("/api/threads/{id}/link"),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_ne!(v["link"], new.as_str());
}

#[tokio::test]
async fn a_link_that_is_no_threads_and_a_wrong_body_are_refused() {
    let t = team(true);
    let sent = t
        .send("ana", json!({ "text": "@bob Deploy tonight?" }))
        .await;
    let link = sent["link"].as_str().unwrap();
    let secret = link.rsplit_once("/s/").unwrap().1;
    // A link that names no thread: one made up, cut short, changed, or no link at all.
    let mut changed = secret.as_bytes().to_vec();
    changed[0] = if changed[0] == b'A' { b'B' } else { b'A' };
    let changed = String::from_utf8(changed).unwrap();
    for bad in [
        format!("{BASE}/s/AAAAAAAAAAAAAAAAAAAAAA"),
        format!("{BASE}/s/{}", &secret[..21]),
        format!("{BASE}/s/{changed}"),
        sent["thread"].as_str().unwrap().to_string(),
        String::new(),
    ] {
        let (status, v) = t.read("carl", &bad).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}: {v}");
        assert_eq!(code(&v), "NOT_FOUND");
    }
    // A body that is not `{"link": "…"}`.
    for body in [
        "",
        "not json",
        "[]",
        "{}",
        r#"{"link": 7}"#,
        r#"{"link": "x", "thread": "r_x"}"#,
    ] {
        let (status, v) = t
            .call(Some("carl"), "POST", "/api/link", Body::from(body))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {v}");
        assert_eq!(code(&v), "BAD_REQUEST");
    }
    let huge = json!({ "link": "x".repeat(2000) }).to_string();
    let (status, v) = t
        .call(Some("carl"), "POST", "/api/link", Body::from(huge))
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{v}");
    assert_eq!(code(&v), "TOO_LARGE");
    // Without a token, nothing.
    let body = Body::from(json!({ "link": link }).to_string());
    let (status, v) = t.call(None, "POST", "/api/link", body).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{v}");
    let (status, _) = t
        .call(
            None,
            "POST",
            &format!("/api/threads/{}/link", sent["thread"].as_str().unwrap()),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Reading is POST only, and the page of a link is not served yet.
    let (status, _) = t.get("carl", "/api/link").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = t
        .call(None, "GET", &format!("/s/{secret}"), Body::empty())
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// The server's database and key in a directory of their own, opened as `serve` opens them.
struct Server(std::path::PathBuf);

impl Server {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(db::random_id("relevo-link-"));
        std::fs::create_dir(&dir).unwrap();
        Server(dir)
    }

    /// A start, with links on or off.
    fn start(&self, links: bool) -> Team {
        let db = self.0.join("relevo.db");
        let (conn, key) =
            db::open_migrating(db.to_str().unwrap(), &self.0.join("server.key")).unwrap();
        let app = App::with_dist(conn, Clock::fixed(T0), 5, None, key);
        if links {
            app.links_on(BASE);
        }
        with_people(app)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn with_links_off_no_thread_shows_one_and_on_again_the_same_ones_work() {
    let server = Server::new();
    let t = server.start(true);
    let sent = t
        .send("ana", json!({ "text": "@bob Deploy tonight?" }))
        .await;
    let id = sent["thread"].as_str().unwrap().to_string();
    let link = sent["link"].as_str().unwrap().to_string();
    drop(t);

    let t = server.start(false);
    let sent = t
        .send("ana", json!({ "thread": id, "text": "Or tomorrow?" }))
        .await;
    assert!(sent.get("link").is_none(), "{sent}");
    let opened = t.send("bob", json!({ "text": "@ana Lunch?" })).await;
    assert!(opened.get("link").is_none(), "{opened}");
    let (_, v) = t.get("bob", &format!("/api/threads/{id}")).await;
    assert!(v.get("link").is_none(), "{v}");
    let (_, v) = t.get("bob", &format!("/api/timeline/threads/{id}")).await;
    assert!(v.get("link").is_none(), "{v}");
    let (status, v) = t.get("bob", "/api/timeline?tab=threads").await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["threads"].as_array().unwrap().len(), 2);
    assert!(!v.to_string().contains("/s/"), "{v}");
    for (status, v) in [t.read("carl", &link).await, t.renew("bob", &id).await] {
        assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
        assert_eq!(code(&v), "LINKS_OFF");
    }
    // Off, every link is refused alike: a made-up one, a thread one takes no part in.
    let (_, v) = t.read("carl", "AAAAAAAAAAAAAAAAAAAAAA").await;
    assert_eq!(code(&v), "LINKS_OFF");
    let (_, v) = t.renew("carl", &id).await;
    assert_eq!(code(&v), "LINKS_OFF");
    let lunch = opened["thread"].as_str().unwrap().to_string();
    drop(t);

    // On again: the same link works, and the thread opened meanwhile has one too.
    let t = server.start(true);
    let (status, v) = t.read("carl", &link).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["notes"][1]["text"], "Or tomorrow?");
    assert!(link_of(&t, "bob", &lunch).await.starts_with(BASE));
}

/// What the server logs while it runs, as text.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_link_is_never_logged() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    // For the whole of this test binary: a subscriber of this thread's only would miss events
    // whose interest another test's thread cached meanwhile.
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let t = team(true);
    let sent = t
        .send("ana", json!({ "text": "@bob Deploy tonight?" }))
        .await;
    let id = sent["thread"].as_str().unwrap();
    let mut secrets = vec![sent["link"].as_str().unwrap().to_string()];
    t.get("bob", &format!("/api/threads/{id}")).await;
    t.get("bob", "/api/timeline?tab=threads").await;
    t.read("carl", &secrets[0]).await;
    let (_, v) = t.renew("bob", id).await;
    secrets.push(v["link"].as_str().unwrap().to_string());
    t.read("carl", &secrets[0]).await;
    t.read("carl", &secrets[1]).await;
    t.call(
        None,
        "GET",
        &format!("/s/{}", &secrets[1][BASE.len() + 3..]),
        Body::empty(),
    )
    .await;

    let logged = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("link read"), "{logged}");
    assert!(logged.contains("link replaced"), "{logged}");
    for link in &secrets {
        let secret = link.rsplit_once("/s/").unwrap().1;
        assert!(!logged.contains(secret), "{logged}");
    }
}
