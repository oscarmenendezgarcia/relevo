//! A thread's page, `GET /s/<secret>` (docs/protocol.md, "Links"), through the HTTP router: what
//! it shows and what it keeps out, its headers, one page for every link that does not work, the
//! limits by address, and `--links false`.

use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode};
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

/// Ana, Bob, Carl (a bot) and Dave, links on unless `links` is false.
fn team(links: bool) -> Team {
    let app = App::new(db::open(":memory:").unwrap(), Clock::fixed(T0), 5);
    if links {
        app.links_on(BASE);
    }
    let mut tokens = HashMap::new();
    {
        let conn = app.db();
        for h in ["ana", "bob", "carl", "dave"] {
            let token = db::invite(&conn, h, &h.to_uppercase(), None, "laptop", T0).unwrap();
            tokens.insert(h.to_string(), token.secret);
        }
        db::set_bot(&conn, "carl", true).unwrap();
    }
    Team { app, tokens }
}

struct Page {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Team {
    async fn send(&self, who: &str, body: Value) -> Value {
        let req = Request::post("/api/send")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {}", self.tokens[who]))
            .header("relevo-mentions", "1")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = api::router(self.app.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    /// The page at `path`, asked from `peer`.
    async fn open_as(&self, method: &str, path: &str, peer: &str) -> Page {
        self.open_through(method, path, peer, None).await
    }

    /// The page at `path`, asked from `peer` with `X-Forwarded-For: forwarded`.
    async fn open_through(
        &self,
        method: &str,
        path: &str,
        peer: &str,
        forwarded: Option<&str>,
    ) -> Page {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(forwarded) = forwarded {
            req = req.header("x-forwarded-for", forwarded);
        }
        let mut req = req.body(Body::empty()).unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
        let res = api::router(self.app.clone()).oneshot(req).await.unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        Page {
            status,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    async fn open(&self, link: &str) -> Page {
        self.open_as("GET", &path(link), "10.0.0.1:4000").await
    }

    /// Everything the database keeps about who has what of a thread.
    fn state(&self) -> Vec<String> {
        let conn = self.app.db();
        let mut out = Vec::new();
        for table in [
            "participants",
            "session_threads",
            "sessions",
            "threads",
            "notes",
        ] {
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

/// The path of a link.
fn path(link: &str) -> String {
    link.strip_prefix(BASE).unwrap_or(link).to_string()
}

/// A thread of Ana's with Bob, a note of Carl's (a bot) in it, and its link.
async fn thread(t: &Team) -> (String, String) {
    let sent = t
        .send(
            "ana",
            json!({ "text": "@bob Roadmap <script>alert(1)</script>\n\nThree candidates:\n- Invite links\n- **Retention**, *maybe*\n\n```\nlet x = \"<b>\";\n```" }),
        )
        .await;
    let id = sent["thread"].as_str().unwrap().to_string();
    t.send(
        "bob",
        json!({ "thread": id, "text": "@carl Rough: `/join` is there. <img src=x onerror=alert(2)>" }),
    )
    .await;
    t.send(
        "carl",
        json!({ "thread": id, "text": "@ana weekly digest: [x](javascript:alert(3)) \"quoted\" 'single'" }),
    )
    .await;
    let link = link_of(t, &id);
    (id, link)
}

/// The link of thread `id`, read from the database: with links off too.
fn link_of(t: &Team, id: &str) -> String {
    let conn = t.app.db();
    let sealed: Vec<u8> = conn
        .query_row("SELECT link_enc FROM threads WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .unwrap();
    relevo::link::url(BASE, t.app.key(), id, &sealed).unwrap()
}

#[tokio::test]
async fn the_page_shows_the_thread_escaped_with_strict_headers() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    let page = t.open(&link).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let h = |name: &str| page.headers[name].to_str().unwrap().to_string();
    assert_eq!(h("content-type"), "text/html; charset=utf-8");
    let csp = h("content-security-policy");
    assert!(
        csp.starts_with("default-src 'none'; style-src 'sha256-"),
        "{csp}"
    );
    assert!(
        csp.ends_with(
            "; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        ),
        "{csp}"
    );
    assert!(
        !csp.contains("script-src") && !csp.contains("unsafe"),
        "{csp}"
    );
    assert_eq!(h("cache-control"), "no-store");
    assert_eq!(h("referrer-policy"), "no-referrer");
    assert_eq!(h("x-frame-options"), "DENY");
    assert_eq!(h("x-content-type-options"), "nosniff");
    assert_eq!(h("x-robots-tag"), "noindex, nofollow");
    let body = &page.body;
    assert!(body.contains("<meta name=\"robots\" content=\"noindex, nofollow\">"));
    assert!(body.contains("<meta name=\"referrer\" content=\"no-referrer\">"));

    // The thread: its title (for the tab and screen readers), who takes part, every note with
    // its author, `via` and time, and one line that says it is read-only and when it was made.
    // People by handle, as the mentions in the text name them, with the avatar's letter of it;
    // their names (what an admin typed: ANA, BOB…) are not shown.
    assert!(
        body.contains("<title>@bob Roadmap &lt;script&gt;alert(1)&lt;/script&gt; · Relevo</title>")
    );
    assert!(
        body.contains("<h1 class=\"sr\">@bob Roadmap &lt;script&gt;alert(1)&lt;/script&gt;</h1>")
    );
    assert!(
        body.contains("<span class=\"people\">@ana, @bob and a bot</span>"),
        "{body}"
    );
    assert!(body.contains("<b title=\"@carl\">@carl</b><span class=\"bot\">bot</span>"));
    assert!(body.contains("<b title=\"@ana\">@ana</b><span title=\"via laptop\">"));
    assert!(body.contains("<span class=\"av c"));
    assert!(body.contains("aria-hidden=\"true\">A</span>"));
    for name in ["ANA", "BOB", "CARL"] {
        assert!(!body.contains(name), "{name} in {body}");
    }
    assert!(body.contains("datetime=\"2026-11-08T10:41:00Z\""));
    // Each time's full date in a tooltip, the hour-only ones too.
    assert_eq!(
        body.matches("title=\"Sunday 8 November 2026, ").count(),
        3,
        "{body}"
    );
    assert!(body.contains(">8 Nov, "));
    assert_eq!(body.matches("Read-only").count(), 1, "{body}");
    assert!(body.contains("<b>Read-only</b> <span>Current as of 8 Nov, "));
    assert!(body.contains("Reload to see newer notes."));
    // The notes, as relevo web renders them, and every tag in them escaped.
    assert!(body.contains(
        "<ul><li>Invite links</li><li><strong>Retention</strong>, <em>maybe</em></li></ul>"
    ));
    assert!(body.contains("<pre><code>let x = &quot;&lt;b&gt;&quot;;</code></pre>"));
    assert!(body.contains("<code>/join</code> is there. &lt;img src=x onerror=alert(2)&gt;"));
    assert!(body.contains("[x](javascript:alert(3)) &quot;quoted&quot; &#39;single&#39;"));
    assert!(body.contains("<span class=\"mention\">@ana</span>"));
    // Nothing runs, nothing links out, no attribute is made from a note.
    for bad in [
        "<script",
        "<img",
        "<a ",
        "<iframe",
        "onerror=\"",
        " href=\"",
        " src=\"",
    ] {
        assert!(!body.contains(bad), "{bad} in {body}");
    }
}

#[tokio::test]
async fn the_page_shows_nothing_else_and_changes_nothing() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    // Another thread, Ana's with Dave, and a global one.
    t.send("ana", json!({ "text": "@dave Salary review, just us" }))
        .await;
    let global = t
        .send("ana", json!({ "text": "Office closed Friday" }))
        .await;
    t.send(
        "bob",
        json!({ "thread": global["thread"], "text": "Thanks" }),
    )
    .await;

    let before = t.state();
    let page = t.open(&link).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("Salary") && !page.body.contains("dave"));
    // Opening it delivers, claims and handles nothing, and writes nothing in the thread.
    assert_eq!(t.state(), before);

    // A global thread names those who wrote in it, not everyone it reached.
    let page = t.open(global["link"].as_str().unwrap()).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body
            .contains("<span class=\"people\">@ana and @bob</span>")
    );
    assert!(!page.body.contains("carl") && !page.body.contains("dave"));
}

#[tokio::test]
async fn past_three_people_two_and_how_many_more_with_the_rest_in_a_tooltip() {
    let t = team(true);
    {
        let conn = t.app.db();
        db::invite(&conn, "eve", "Eve \"<i>\"", None, "laptop", T0).unwrap();
    }
    let sent = t
        .send(
            "ana",
            json!({ "text": "@bob @carl @dave @eve the plan for Friday" }),
        )
        .await;
    let page = t.open(sent["link"].as_str().unwrap()).await;
    assert!(
        page.body.contains(
            "<span class=\"people\" title=\"@ana, @bob, @dave, @eve and a bot\">\
             @ana, @bob and 3 more</span>"
        ),
        "{}",
        page.body
    );
    // Not their names, whatever an admin typed.
    assert!(!page.body.contains("Eve") && !page.body.contains("<i>"));
}

#[tokio::test]
async fn every_link_that_does_not_work_gets_the_same_page() {
    let t = team(true);
    let (id, link) = thread(&t).await;
    let renewed = {
        let req = Request::post(format!("/api/threads/{id}/link"))
            .header("authorization", format!("Bearer {}", t.tokens["ana"]))
            .body(Body::empty())
            .unwrap();
        let res = api::router(t.app.clone()).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        v["link"].as_str().unwrap().to_string()
    };
    assert_eq!(t.open(&renewed).await.status, StatusCode::OK);

    let made_up = "/s/AAAAAAAAAAAAAAAAAAAAAA";
    let pages = [
        t.open(&link).await, // replaced
        t.open(made_up).await,
        t.open("/s/not-a-secret").await,
        t.open(&format!("/s/{id}")).await, // the thread's id is no secret
        t.open("/s/%FF%FE").await,
    ];
    let off = team(false);
    let (_, off_link) = thread(&off).await;
    let off_page = off.open(&off_link).await;
    for page in pages.iter().chain([&off_page]) {
        assert_eq!(page.status, StatusCode::NOT_FOUND);
        assert_eq!(page.body, pages[0].body);
        assert_eq!(
            page.headers["content-security-policy"],
            pages[0].headers["content-security-policy"]
        );
        assert_eq!(page.headers["x-robots-tag"], "noindex, nofollow");
        assert_eq!(page.headers["cache-control"], "no-store");
    }
    let body = &pages[0].body;
    assert!(body.contains("<h1>This link no longer works</h1>"));
    assert!(body.contains("Ask whoever sent it for a new one."));
    assert!(!body.contains("Roadmap") && !body.contains("@ana") && !body.contains("Read-only"));
}

#[tokio::test]
async fn ten_failures_refuse_the_address_for_an_hour_and_no_one_else() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    // Links that work do not count.
    for _ in 0..12 {
        assert_eq!(t.open(&link).await.status, StatusCode::OK);
    }
    for i in 0..10 {
        let page = t
            .open_as(
                "GET",
                &format!("/s/AAAAAAAAAAAAAAAAAAAAA{i}"),
                "10.0.0.1:4000",
            )
            .await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "try {i}");
    }
    // The 11th try is refused, even with a link that works; the page names no thread.
    let refused = t.open(&link).await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.body.contains("Too many tries") && !refused.body.contains("Roadmap"));
    assert_eq!(refused.headers["cache-control"], "no-store");
    // Another address is counted on its own.
    let other = t.open_as("GET", &path(&link), "10.0.0.2:4000").await;
    assert_eq!(other.status, StatusCode::OK);
    // Invitations keep their own count.
    let join = t.open_as("GET", "/join/AAAA-AAAA", "10.0.0.1:4000").await;
    assert_eq!(join.status, StatusCode::NOT_FOUND);
    // An hour later, the address may try again.
    t.app.clock.advance(3600);
    assert_eq!(t.open(&link).await.status, StatusCode::OK);
}

/// Behind a proxy on this machine, every request comes from loopback: the client is the address
/// the proxy wrote last in `X-Forwarded-For`. From anywhere else the header is not read.
#[tokio::test]
async fn behind_a_proxy_on_loopback_each_visitor_counts_on_its_own() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    let bad = |i: usize| format!("/s/AAAAAAAAAAAAAAAAAAAAA{i}");
    let open = |path: String, peer: &'static str, forwarded: Option<&'static str>| {
        let t = &t;
        async move { t.open_through("GET", &path, peer, forwarded).await.status }
    };
    // A visitor behind the proxy fails 10 times, through IPv4 and IPv6 loopback alike; what they
    // wrote themselves stays to the left of the proxy's entry, and changes nothing.
    for i in 0..10 {
        let (peer, forwarded) = if i % 2 == 0 {
            ("127.0.0.1:1", "203.0.113.7")
        } else {
            ("[::1]:1", "198.51.100.99, 203.0.113.7")
        };
        assert_eq!(
            open(bad(i), peer, Some(forwarded)).await,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        open(path(&link), "127.0.0.1:1", Some("203.0.113.7")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Another visitor through the same proxy is not refused; nor is loopback with no header.
    assert_eq!(
        open(path(&link), "127.0.0.1:1", Some("203.0.113.8")).await,
        StatusCode::OK
    );
    assert_eq!(open(path(&link), "127.0.0.1:1", None).await, StatusCode::OK);
    // An IPv6 visitor counts by its /64: a neighbour in it shares the refusal.
    for i in 0..10 {
        let forwarded = Some("2001:db8:1:2::1");
        assert_eq!(
            open(bad(i), "127.0.0.1:1", forwarded).await,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        open(path(&link), "[::1]:1", Some("[2001:db8:1:2::ffff]:443")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        open(path(&link), "[::1]:1", Some("2001:db8:1:3::1")).await,
        StatusCode::OK
    );
    // A header that names no address counts as loopback itself, which shares one count.
    for i in 0..10 {
        let forwarded = ["unknown", "203.0.113.9, nope", ""][i % 3];
        assert_eq!(
            open(bad(i), "127.0.0.1:1", Some(forwarded)).await,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        open(path(&link), "127.0.0.1:1", None).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        open(path(&link), "127.0.0.1:1", Some("203.0.113.8")).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn from_another_address_a_forwarded_header_is_ignored() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    // Someone reaching the server directly names a new address with every try: still one.
    for i in 0..10 {
        let forwarded = format!("203.0.113.{i}");
        let page = t
            .open_through(
                "GET",
                &format!("/s/AAAAAAAAAAAAAAAAAAAAA{i}"),
                "10.0.0.1:4000",
                Some(&forwarded),
            )
            .await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "try {i}");
    }
    for forwarded in [None, Some("203.0.113.50"), Some("127.0.0.1")] {
        let page = t
            .open_through("GET", &path(&link), "10.0.0.1:4000", forwarded)
            .await;
        assert_eq!(page.status, StatusCode::TOO_MANY_REQUESTS, "{forwarded:?}");
    }
    // Nor can it take the count of the address it names.
    let page = t
        .open_through("GET", &path(&link), "203.0.113.3:4000", None)
        .await;
    assert_eq!(page.status, StatusCode::OK);
}

#[tokio::test]
async fn an_address_gets_60_pages_a_minute() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    for i in 0..60 {
        assert_eq!(t.open(&link).await.status, StatusCode::OK, "page {i}");
    }
    assert_eq!(t.open(&link).await.status, StatusCode::TOO_MANY_REQUESTS);
    let other = t.open_as("GET", &path(&link), "10.0.0.2:4000").await;
    assert_eq!(other.status, StatusCode::OK);
    t.app.clock.advance(60);
    assert_eq!(t.open(&link).await.status, StatusCode::OK);
}

#[tokio::test]
async fn behind_a_proxy_on_loopback_each_visitor_gets_60_pages_a_minute() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    let open = |forwarded: &'static str| {
        let (t, path) = (&t, path(&link));
        async move {
            t.open_through("GET", &path, "127.0.0.1:1", Some(forwarded))
                .await
                .status
        }
    };
    for i in 0..60 {
        assert_eq!(open("203.0.113.7").await, StatusCode::OK, "page {i}");
    }
    assert_eq!(open("203.0.113.7").await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(open("203.0.113.8").await, StatusCode::OK);
}

#[tokio::test]
async fn links_off_count_no_tries() {
    let t = team(false);
    let (_, link) = thread(&t).await;
    for _ in 0..15 {
        assert_eq!(t.open(&link).await.status, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn head_answers_as_get_without_a_body() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    let page = t.open_as("HEAD", &path(&link), "10.0.0.1:4000").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.is_empty());
    assert_eq!(page.headers["x-robots-tag"], "noindex, nofollow");
    let gone = t
        .open_as("HEAD", "/s/AAAAAAAAAAAAAAAAAAAAAA", "10.0.0.1:4000")
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn geist_is_served_beside_the_page() {
    let t = team(true);
    for path in ["/s/geist.woff2", "/s/geist-italic.woff2"] {
        let font = t.open_as("GET", path, "10.0.0.1:4000").await;
        assert_eq!(font.status, StatusCode::OK);
        assert_eq!(font.headers["content-type"], "font/woff2");
        assert_eq!(font.headers["x-content-type-options"], "nosniff");
    }
    // The page's style names them by a relative address, so a proxy's path prefix keeps working.
    let (_, link) = thread(&t).await;
    let page = t.open(&link).await;
    assert!(
        page.body
            .contains("src: url(geist.woff2) format(\"woff2\")")
    );
}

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
async fn a_secret_is_never_logged() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    // For the whole of this test binary (the other tests' lines only add to what is checked).
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let t = team(true);
    let (_, link) = thread(&t).await;
    let secret = path(&link).trim_start_matches("/s/").to_string();
    assert_eq!(t.open(&link).await.status, StatusCode::OK);
    let made_up = "BBBBBBBBBBBBBBBBBBBBBB";
    assert_eq!(
        t.open(&format!("/s/{made_up}")).await.status,
        StatusCode::NOT_FOUND
    );
    let logs = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("thread page"), "{logs}");
    assert!(!logs.contains(&secret) && !logs.contains(made_up), "{logs}");
    assert!(!logs.contains("Roadmap"), "{logs}");
}

#[tokio::test]
async fn the_first_note_is_whole_and_release_notes_carry_the_mark() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    let page = t.open(&link).await;
    // No heading on screen: the title is the first note's first line, which the note shows.
    assert!(page.body.contains(
        "<div class=\"text md\"><p><span class=\"mention\">@bob</span> Roadmap \
         &lt;script&gt;alert(1)&lt;/script&gt;</p><p>Three candidates:</p>"
    ));
    assert!(!page.body.contains("<h1>"));

    let id = {
        let conn = t.app.db();
        conn.execute("DELETE FROM meta WHERE key = 'announced'", [])
            .unwrap();
        let changelog = "# Changelog\n\n## 0.5.0 (13-nov-2026)\n\n- Notes of 0.5.0.\n";
        let posted =
            relevo::release::announce(&conn, t.app.key(), "0.5.0", changelog, true, T0).unwrap();
        let relevo::release::Outcome::Posted(id) = posted else {
            panic!("{posted:?}");
        };
        id
    };
    let page = t.open(&link_of(&t, &id)).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(
        page.body.contains("<h1 class=\"sr\">Relevo 0.5.0</h1>"),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("class=\"av system\" aria-hidden=\"true\"")
    );
    assert!(page.body.contains("<ul><li>Notes of 0.5.0.</li></ul>"));
    assert!(!page.body.contains("<span class=\"bot\">"));
    // The server signs as Relevo, not by its handle.
    assert!(page.body.contains("<b title=\"Relevo\">Relevo</b>"));
    assert!(!page.body.contains("@relevo"));
    // The server, who wrote it, is not named beside the mark.
    assert!(!page.body.contains("class=\"people\""));
}

/// Headings, on the first line or any other, are quiet titles: bold, the size of the text.
#[tokio::test]
async fn headings_are_quiet_titles() {
    let t = team(true);
    let sent = t
        .send(
            "ana",
            json!({ "text": "# Relevo 0.5.0\n\n@bob #431 is open\n## Plan ##\n- a" }),
        )
        .await;
    let page = t.open(sent["link"].as_str().unwrap()).await;
    assert!(page.body.contains(
        "<div class=\"text md\"><h3>Relevo 0.5.0</h3><p><span class=\"mention\">\
         @bob</span> #431 is open</p><h4>Plan</h4><ul><li>a</li></ul></div>"
    ));
    assert!(page.body.contains("<title>Relevo 0.5.0 · Relevo</title>"));
}

/// Tables, quotes, separators and links, as relevo web shows them; a link only to an http(s) or
/// mailto address, which the page's `no-referrer` keeps from learning the link it came from.
#[tokio::test]
async fn tables_quotes_separators_and_links() {
    let t = team(true);
    let sent = t
        .send(
            "ana",
            json!({ "text": "## 2. Status\n\n| Tool | PR |\n|---|--:|\n| `link` @bob | [#63](https://x.y/63) |\n\n> quoted\n\n---\n[no](javascript:alert(1))" }),
        )
        .await;
    let page = t.open(sent["link"].as_str().unwrap()).await;
    assert!(
        page.body.contains(
            "<div class=\"text md\"><h4>2. Status</h4><div class=\"table\"><table><thead><tr>\
             <th>Tool</th><th class=\"r\">PR</th></tr></thead><tbody><tr><td><code>link</code> \
             <span class=\"mention\">@bob</span></td><td class=\"r\"><a href=\"https://x.y/63\" \
             rel=\"noopener noreferrer nofollow\" target=\"_blank\">#63</a></td></tr></tbody>\
             </table></div><blockquote><p>quoted</p></blockquote><hr>\
             <p>[no](javascript:alert(1))</p></div>"
        ),
        "{}",
        page.body
    );
    assert_eq!(page.headers["referrer-policy"], "no-referrer");
    assert!(page.body.contains("<title>2. Status · Relevo</title>"));
}

#[tokio::test]
async fn a_notes_time_names_its_day_once() {
    let t = team(true);
    let (id, _) = thread(&t).await;
    t.app.clock.advance(86_400);
    t.send("bob", json!({ "thread": id, "text": "@ana next day" }))
        .await;
    let page = t.open(&link_of(&t, &id)).await;
    let pieces: Vec<&str> = page.body.split("</time>").collect();
    let times: Vec<&str> = pieces[..pieces.len() - 1]
        .iter()
        .map(|s| s.rsplit('>').next().unwrap())
        .collect();
    // The server's zone is the test's: only the shape of each is checked.
    assert_eq!(times.len(), 4, "{times:?}");
    assert!(
        times[0].contains(" Nov, ") && times[3].contains(" Nov, "),
        "{times:?}"
    );
    assert!(times[1].len() == 5 && times[2].len() == 5, "{times:?}");
    assert_ne!(times[0], times[3]);
}

#[tokio::test]
async fn a_trailing_slash_is_the_same_link_and_other_paths_get_the_page_uncounted() {
    let t = team(true);
    let (_, link) = thread(&t).await;
    let page = t.open(&format!("{link}/")).await;
    assert_eq!(page.status, StatusCode::OK);
    let gone = t.open("/s/AAAAAAAAAAAAAAAAAAAAAA").await;
    for path in ["/s", "/s/", &format!("{}/x", path(&link)), "/s/a/b/c"] {
        for _ in 0..6 {
            let page = t.open(path).await;
            assert_eq!(page.status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(page.body, gone.body, "{path}");
        }
    }
    // None of those 24 counted as a try: the link still opens.
    assert_eq!(t.open(&link).await.status, StatusCode::OK);
}
