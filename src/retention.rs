//! Retention (`serve --retain-days N`, docs/install.md, "Retention"): with it on, a thread whose
//! last note is older than N days is deleted, with everything the server keeps about it. Off by
//! default: a team's history is its own, and nothing disappears until its admin asks.
//!
//! The unit is the thread, not the note. A thread is retired when its *last* note is older than
//! N days, even if someone still owes an answer: a wait of 90 days is no longer a wait. A thread
//! that is still active keeps every one of its notes, however old, which is what makes the rule
//! easy to reason about: what you are working on stays, what nobody has written in is gone.
//!
//! The pass runs lazily, like the rest of Relevo's cleaning (the send keys `send` forgets, the
//! sessions that lapse): no timer of its own, at most once an hour, after a request is answered.
//! So a server that serves nothing deletes nothing, and a test can move the clock and ask. Writing
//! into a thread that had reached its retention is itself a request: it lands before the pass
//! looks, which is what keeps a thread someone is still using. The time of the last pass is kept
//! in `meta`, which is what makes the hour hold across restarts.
//!
//! Only counts are ever logged: the text of a deleted note never reaches the log.

use std::sync::atomic::{AtomicI64, Ordering};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

/// The shortest retention `serve` accepts. Below it a mistyped flag (`--retain-days 1`) would
/// erase a team's recent work, and a note a few days old is very often still a pending question.
pub const MIN_RETAIN_DAYS: i64 = 7;

/// `meta`: when the last pass ran. With it, a restart does not make a second pass an hour early.
const META_KEY: &str = "retention_at";

/// An hour between passes: enough for a day's worth of threads to go at once, and far enough
/// apart that the deleting costs nothing anyone notices.
const PASS_SECS: i64 = 3600;

/// The seconds of a day, as the cutoff is counted in them.
const DAY_SECS: i64 = 86_400;

/// What one server's retention is: how old a thread's last note must be to retire it, and when
/// the last pass ran. Made once by `serve` (`App::retention_on`); without it, nothing is deleted.
pub struct Retention {
    pub days: i64,
    /// When the last pass ran, in memory, so that the hour gate costs no database read on every
    /// request. `meta` holds the same for what comes after a restart.
    last: AtomicI64,
}

impl Retention {
    pub fn new(days: i64) -> Self {
        Self {
            days,
            last: AtomicI64::new(0),
        }
    }
}

/// What one pass removed, to log. Never any text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Removed {
    pub threads: usize,
    pub notes: usize,
}

/// The thread ids to retire: those whose last note is older than `days` days as of `now`. A thread
/// with no notes is kept: nothing opens a thread without writing its first note, and keeping what
/// cannot be explained is the safe way round.
fn retiring(conn: &Connection, now: i64, days: i64) -> rusqlite::Result<Vec<String>> {
    let cutoff = now - days * DAY_SECS;
    let mut rows = conn.prepare(
        "SELECT id FROM threads
         WHERE (SELECT max(created_at) FROM notes WHERE thread_id = threads.id) <= ?1
         ORDER BY id",
    )?;
    let ids = rows
        .query_map(params![cutoff], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

/// One pass now: deletes every thread whose last note is older than `days` days, with its notes
/// and with everything else the server keeps about it, in one transaction. Says what it removed.
///
/// The pages the rows leave behind are overwritten with zeros (`secure_delete`) and the database
/// is written again (`VACUUM`) when anything went, so a copy of the file does not keep what the
/// team asked to forget. Both are the price of a pass that runs at most once an hour.
pub fn sweep(conn: &mut Connection, now: i64, days: i64) -> Result<Removed> {
    let ids = retiring(conn, now, days)?;
    if ids.is_empty() {
        record(conn, now)?;
        return Ok(Removed::default());
    }
    // `secure_delete` only while these rows go: it writes zeros over every page a delete frees,
    // which is what nothing being recoverable from the file means, and it is not worth paying for
    // the ordinary deletes of `send` and of the session housekeeping.
    conn.execute_batch("PRAGMA secure_delete=ON")?;
    // In a closure, so that the pragma is turned off again whatever the deletes answer.
    let removed = (|| -> Result<Removed> {
        // The ids once, in a table of their own: every delete below is one statement over it, so
        // the set cannot shift between the sixth table and the seventh.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("CREATE TEMP TABLE retire (id TEXT PRIMARY KEY)")?;
        for id in &ids {
            tx.execute("INSERT INTO retire (id) VALUES (?1)", [id])?;
        }
        let notes: i64 = tx.query_row(
            "SELECT count(*) FROM notes WHERE thread_id IN (SELECT id FROM retire)",
            [],
            |r| r.get(0),
        )?;
        // Children first: the foreign keys are on and no table cascades.
        tx.execute(
            "DELETE FROM note_contexts WHERE seq IN
                 (SELECT seq FROM notes WHERE thread_id IN (SELECT id FROM retire))",
            [],
        )?;
        for table in [
            "notes",
            "participants",
            "session_threads",
            "thread_teams",
            "thread_closes",
            // `send_keys` by `thread_id` too: a replay of a keyed send whose thread is gone is a
            // new send, the only answer there can be.
            "send_keys",
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE thread_id IN (SELECT id FROM retire)"),
                [],
            )?;
        }
        tx.execute(
            "DELETE FROM threads WHERE id IN (SELECT id FROM retire)",
            [],
        )?;
        tx.execute("DROP TABLE temp.retire", [])?;
        record_in(&tx, now)?;
        tx.commit()?;
        Ok(Removed {
            threads: ids.len(),
            notes: notes as usize,
        })
    })();
    conn.execute_batch("PRAGMA secure_delete=OFF")?;
    let removed = removed?;
    // The rows are gone; the file still holds their pages until it is written again. Once an hour
    // at most, and only when something went, which is not a cost the team feels.
    vacuum(conn)?;
    Ok(removed)
}

/// Records that a pass ran at `now`, so the next one waits an hour (even across a restart).
fn record(conn: &Connection, now: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![META_KEY, now.to_string()],
    )?;
    Ok(())
}

/// `record`, inside a transaction: a pass that dies before its commit is tried again.
fn record_in(tx: &rusqlite::Transaction, now: i64) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![META_KEY, now.to_string()],
    )?;
    Ok(())
}

/// Rewrites the database so that no page of it keeps what was deleted, and empties the `-wal`.
fn vacuum(conn: &Connection) -> Result<()> {
    conn.execute_batch("VACUUM")?;
    // A database not in WAL mode (one in memory, a copy that no server has open) answers this
    // with no row at all: there is no log to empty.
    let blocked: Option<i64> = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .optional()?;
    if blocked == Some(1) {
        // Another connection is reading: the pages are zeroed all the same, and the next pass
        // checkpoints again. Nothing to fix.
        tracing::debug!("the write-ahead log could not be emptied now");
    }
    Ok(())
}

/// The lazy pass, from a request: does nothing when retention is off, when the last pass is less
/// than an hour old, or when the database says so (after a restart). It never fails a request: a
/// retention that could not run tries again in an hour and says so in the log.
pub fn maybe_sweep(app: &crate::App) {
    let Some(retention) = app.retention() else {
        return;
    };
    let now = app.clock.now();
    if now - retention.last.load(Ordering::Relaxed) < PASS_SECS {
        return;
    }
    let mut conn = app.db();
    match due(&conn, now) {
        Err(e) => {
            tracing::warn!(
                error = %format!("{e:#}"),
                "retention could not read when it last ran: trying again in an hour"
            );
            retention.last.store(now, Ordering::Relaxed);
            return;
        }
        // The database is ahead of memory (a restart): believe it, so the next hour costs no read.
        Ok(false) => {
            retention.last.store(now, Ordering::Relaxed);
            return;
        }
        Ok(true) => {}
    }
    match sweep(&mut conn, now, retention.days) {
        Ok(removed) if removed.threads > 0 => tracing::info!(
            threads = removed.threads,
            notes = removed.notes,
            days = retention.days,
            "retention: deleted the threads whose last note is older than the retention, with \
             their notes, and rewrote the database"
        ),
        Ok(_) => {}
        Err(e) => tracing::warn!(
            error = %format!("{e:#}"),
            days = retention.days,
            "retention could not run: trying again in an hour (nothing was deleted)"
        ),
    }
    retention.last.store(now, Ordering::Relaxed);
}

/// Has an hour gone since the last pass, as the database recorded it? A database where none ever
/// ran is due at once.
fn due(conn: &Connection, now: i64) -> rusqlite::Result<bool> {
    let last: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [META_KEY], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(match last {
        // A value that is not a time is not a pass: run again.
        Some(last) => match last.parse::<i64>() {
            Ok(last) => now - last >= PASS_SECS,
            Err(_) => true,
        },
        None => true,
    })
}
