//! Relevo: a small server that keeps and delivers notes between the people of one team, and the
//! clients (`relevo connect`, `relevo mcp`) that agents use to reach it.

pub mod api;
pub mod auth;
pub mod backup;
pub mod claude_command;
pub mod client;
pub mod config;
pub mod context;
pub mod crypto;
pub mod db;
pub mod dist;
pub mod error;
pub mod join;
pub mod link;
pub mod mcp;
pub mod mention;
pub mod page;
pub mod release;
pub mod render;
pub mod retention;
pub mod serve;
pub mod session;
pub mod setup;
pub mod share;
pub mod statusline;
pub mod timeline;
pub mod tls;
pub mod update;
pub mod waiting;
pub mod web;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use rusqlite::Connection;
use tokio::sync::watch;

/// Waiting `inbox` requests one token may hold at once.
pub const MAX_WAITS_PER_TOKEN: usize = 10;

/// Shared state of the HTTP server.
pub struct App {
    db: Mutex<Connection>,
    /// Seals and opens note text and thread titles (`crypto`).
    key: crypto::Key,
    pub clock: Clock,
    pub team_questions_per_day: u32,
    /// The clients this server hands out (`crate::dist`), if any.
    pub dist: Option<PathBuf>,
    /// One channel per person, bumped when something may have become new for one of their
    /// sessions, so that their waiting `inbox` requests look again.
    news: Mutex<HashMap<i64, watch::Sender<()>>>,
    /// Waiting `inbox` requests, per token id.
    waits: Mutex<HashMap<String, usize>>,
    /// The tries at invitation codes that do not exist (`crate::join`).
    join_tries: Mutex<join::Tries>,
    /// The tries at thread links that do not work, and the pages of links that do, by address
    /// (`crate::share`).
    link_tries: Mutex<join::Tries>,
    link_opens: Mutex<share::Opens>,
    /// The address thread links start with (`crate::link`), set once links are on; unset, they
    /// are off.
    links: OnceLock<String>,
    /// How old a thread's last note must be for the server to delete it (`crate::retention`), set
    /// by `serve --retain-days`; unset, nothing is ever deleted.
    retention: OnceLock<retention::Retention>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    /// The state over `conn` with a new random key, kept nowhere: for tests, over a database in
    /// memory. `serve` opens its database with its key (`db::open_migrating`), then `with_dist`.
    pub fn new(conn: Connection, clock: Clock, team_questions_per_day: u32) -> Arc<App> {
        App::with_dist(
            conn,
            clock,
            team_questions_per_day,
            None,
            crypto::Key::random(),
        )
    }

    /// The same, handing out the dist in `dist` (`GET /api/dist/...`), with `key`, the one that
    /// encrypted the database (`db::open_migrating` checked it).
    pub fn with_dist(
        conn: Connection,
        clock: Clock,
        team_questions_per_day: u32,
        dist: Option<PathBuf>,
        key: crypto::Key,
    ) -> Arc<App> {
        Arc::new(App {
            db: Mutex::new(conn),
            key,
            clock,
            team_questions_per_day,
            dist,
            news: Mutex::new(HashMap::new()),
            waits: Mutex::new(HashMap::new()),
            join_tries: Mutex::new(join::Tries::new("invitation codes")),
            link_tries: Mutex::new(join::Tries::new("thread links")),
            link_opens: Mutex::default(),
            links: OnceLock::new(),
            retention: OnceLock::new(),
        })
    }

    /// The key that seals and opens note text and thread titles.
    pub fn key(&self) -> &crypto::Key {
        &self.key
    }

    /// Turns thread links on, at `public_url` (the address of invitation links): `serve` does
    /// unless `--links false`. Only the first call counts.
    pub fn links_on(&self, public_url: &str) {
        let _ = self.links.set(public_url.trim_end_matches('/').to_string());
    }

    /// The address thread links start with, when they are on.
    pub fn links(&self) -> Option<&str> {
        self.links.get().map(String::as_str)
    }

    /// Turns retention on: a thread whose last note is older than `days` days is deleted, with
    /// everything the server keeps about it (`crate::retention`). `serve` does this once, for
    /// `--retain-days`; only the first call counts.
    pub fn retention_on(&self, days: i64) {
        let _ = self.retention.set(retention::Retention::new(days));
    }

    /// What retention is, when it is on.
    pub fn retention(&self) -> Option<&retention::Retention> {
        self.retention.get()
    }

    /// Tells about every bump of `person`'s channel from now on.
    pub fn news(&self, person: i64) -> watch::Receiver<()> {
        lock(&self.news)
            .entry(person)
            .or_insert_with(|| watch::channel(()).0)
            .subscribe()
    }

    /// Wakes the waiting `inbox` requests of these people. A woken request looks again under the
    /// database lock, so calling this before a commit, with the lock held, is as good as after.
    pub fn announce(&self, people: impl IntoIterator<Item = i64>) {
        let news = lock(&self.news);
        for person in people {
            if let Some(tx) = news.get(&person) {
                tx.send_modify(|_| {});
            }
        }
    }

    /// A place for one more waiting `inbox` request of this token, or `None` when it holds
    /// `MAX_WAITS_PER_TOKEN` already. The place is freed when the slot is dropped, which also
    /// happens when the client goes away mid-wait.
    pub fn wait_slot(self: &Arc<Self>, token: &str) -> Option<WaitSlot> {
        let mut waits = lock(&self.waits);
        let held = waits.entry(token.to_string()).or_default();
        if *held >= MAX_WAITS_PER_TOKEN {
            return None;
        }
        *held += 1;
        Some(WaitSlot {
            app: self.clone(),
            token: token.to_string(),
        })
    }

    /// How many `inbox` requests are waiting now, over all tokens.
    pub fn waiting(&self) -> usize {
        lock(&self.waits).values().sum()
    }

    /// The single connection. A panic elsewhere must not lock everyone out, so poison is ignored:
    /// every write runs in a transaction, which a panic rolls back.
    pub fn db(&self) -> MutexGuard<'_, Connection> {
        lock(&self.db)
    }
}

/// One waiting `inbox` request's place in its token's quota.
pub struct WaitSlot {
    app: Arc<App>,
    token: String,
}

impl Drop for WaitSlot {
    fn drop(&mut self) {
        let mut waits = lock(&self.app.waits);
        if let Some(held) = waits.get_mut(&self.token) {
            *held -= 1;
            if *held == 0 {
                waits.remove(&self.token);
            }
        }
    }
}

/// "Now" in unix seconds: the system clock, or a fixed time that tests move by hand.
pub struct Clock(Mutex<Option<i64>>);

impl Clock {
    pub fn system() -> Self {
        Clock(Mutex::new(None))
    }

    pub fn fixed(unix: i64) -> Self {
        Clock(Mutex::new(Some(unix)))
    }

    pub fn now(&self) -> i64 {
        let fixed = *self.0.lock().unwrap_or_else(|e| e.into_inner());
        fixed.unwrap_or_else(db::now_unix)
    }

    /// Moves a fixed clock forward (a system clock becomes fixed at now + `secs`).
    pub fn advance(&self, secs: i64) {
        let mut fixed = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *fixed = Some(fixed.unwrap_or_else(db::now_unix) + secs);
    }
}
