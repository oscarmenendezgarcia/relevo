//! A thread's page (docs/protocol.md, "Links"): `GET /s/<secret>` shows whoever opens a thread's
//! link the thread as it is then, read only, with no token. The page is made here, in full: no
//! script, and a Content-Security-Policy that lets it load nothing but its own style and Geist,
//! from this server. Note text is rendered with the rules of `relevo web` (`render`), escaped.
//!
//! Every link that does not work (made up, replaced, or links off) gets one page, the same for
//! all, that does not say whether the thread exists. Tries at such links count against the
//! address as tries at invitation codes do (`join::Tries`, a limiter of its own); the pages of
//! links that work have a limit of their own, `MAX_OPENS` a minute. The secret is never logged.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rusqlite::{Connection, params};

use crate::crypto::{note_aad, title_aad};
use crate::db::SYSTEM_PERSON_SQL;
use crate::join::Client;
use crate::page::{self, csp_hash, escape};
use crate::{App, link, lock, waiting, web};

/// Pages of links that work one address may get in a minute.
pub const MAX_OPENS: u32 = 60;

const STYLE: &str = include_str!("share/page.css");
const MARK: &str = include_str!("../assets/brand/relevo-mark.svg");
const MARK_SMALL: &str = include_str!("../assets/brand/relevo-mark-small.svg");

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/s/{secret}", get(show))
        // A trailing slash, as chat apps sometimes add, is the same link; any other path under
        // /s/ is none, and gets the page of a link that does not work, without counting a try.
        .route("/s/{secret}/", get(show))
        .route("/s", get(gone))
        .route("/s/", get(gone))
        .route("/s/{secret}/{*rest}", get(gone))
        // Beside the page, so that its style names them by a relative address.
        .route("/s/geist.woff2", get(|| async { font(web::FONT) }))
        .route(
            "/s/geist-italic.woff2",
            get(|| async { font(web::FONT_ITALIC) }),
        )
}

fn font(bytes: &'static [u8]) -> Response {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::HeaderName::from_static("cross-origin-resource-policy"),
                "same-origin",
            ),
        ],
        bytes,
    )
        .into_response()
}

/// The pages of links that work each address got this minute, in memory only.
#[derive(Default)]
pub(crate) struct Opens {
    minute: i64,
    by_address: HashMap<IpAddr, u32>,
}

impl Opens {
    /// Counts a page for `addr` at `now`; `false` when it had `MAX_OPENS` this minute already.
    fn take(&mut self, addr: IpAddr, now: i64) -> bool {
        let minute = now.div_euclid(60);
        if minute != self.minute {
            self.minute = minute;
            self.by_address.clear();
        }
        let n = self.by_address.entry(addr).or_default();
        if *n >= MAX_OPENS {
            return false;
        }
        *n += 1;
        true
    }
}

/// Why there is no thread to show.
enum Refusal {
    /// The link does not work, whatever the reason: one answer for all.
    Gone,
    Limited,
    Internal,
}

/// `GET /s/<secret>`: the thread, or the page of a link that does not work.
async fn show(
    State(app): State<Arc<App>>,
    client: Client,
    secret: Result<Path<String>, PathRejection>,
) -> Response {
    match find(&app, &client, secret.ok().map(|Path(s)| s)) {
        Ok(page) => page,
        Err(Refusal::Gone) => gone().await,
        Err(Refusal::Limited) => refused(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many tries",
            "Wait a while and try again.",
        ),
        Err(Refusal::Internal) => refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Something went wrong",
            "Try again in a moment.",
        ),
    }
}

/// The page of the thread `secret` is the link of, when links are on, it is one and the address
/// may have it.
fn find(app: &App, client: &Client, secret: Option<String>) -> Result<Response, Refusal> {
    // Off, nothing is looked up, so there is nothing to guess: no try counts.
    if app.links().is_none() {
        return Err(Refusal::Gone);
    }
    let addr = client.0;
    let now = app.clock.now();
    // A try counts from the moment it starts, so tries made at once cannot pass the limit
    // together; it is taken back once the link turns out to work.
    let at = lock(&app.link_tries)
        .start(addr, now)
        .ok_or(Refusal::Limited)?;
    let conn = app.db();
    let thread = match secret.as_deref().and_then(link::decode) {
        Some(secret) => link::thread_of(&conn, &secret).map_err(internal)?,
        None => None,
    };
    let Some(thread) = thread else {
        return Err(Refusal::Gone);
    };
    lock(&app.link_tries).forget(addr, at);
    if !lock(&app.link_opens).take(addr, now) {
        return Err(Refusal::Limited);
    }
    let shown = read(&conn, app, &thread).map_err(internal)?;
    drop(conn);
    tracing::info!(%thread, notes = shown.notes.len(), "thread page");
    Ok(thread_page(&shown, now))
}

fn internal(e: rusqlite::Error) -> Refusal {
    tracing::error!(error = %e, "reading a thread for its page");
    Refusal::Internal
}

// ---------- what the page shows ----------

/// A person as the page names them: by handle, as the notes' mentions do. Their name is not
/// read: it is what an admin typed when inviting them, and may say little.
#[derive(Clone)]
struct Person {
    handle: String,
    bot: bool,
    /// The server's own person (the release notes).
    system: bool,
}

struct Note {
    author: Person,
    via: String,
    created_at: i64,
    text: String,
}

/// A thread, as its page shows it: nothing else is read.
struct Shown {
    title: String,
    /// Who takes part: in a `global` thread, which would list everyone, those who wrote in it.
    people: Vec<Person>,
    notes: Vec<Note>,
}

/// The columns `person` reads, of `people pe`.
fn person_columns() -> String {
    format!(
        "pe.handle, EXISTS (SELECT 1 FROM bots b WHERE b.person_id = pe.id),
         pe.id IS {SYSTEM_PERSON_SQL}"
    )
}

fn person(r: &rusqlite::Row, from: usize) -> rusqlite::Result<Person> {
    Ok(Person {
        handle: r.get(from)?,
        bot: r.get(from + 1)?,
        system: r.get(from + 2)?,
    })
}

impl Person {
    /// "@pedro"; the server's own person, author of the release notes, is "Relevo".
    fn shown(&self) -> String {
        if self.system {
            "Relevo".into()
        } else {
            format!("@{}", self.handle)
        }
    }
}

fn read(conn: &Connection, app: &App, thread: &str) -> rusqlite::Result<Shown> {
    let key = app.key();
    let columns = person_columns();
    let (kind, title): (String, String) = conn.query_row(
        "SELECT kind, title FROM threads WHERE id = ?1",
        [thread],
        |r| Ok((r.get(0)?, key.text(r, 1, &title_aad(thread))?)),
    )?;
    let notes: Vec<Note> = conn
        .prepare(&format!(
            "SELECT n.id, n.via, n.created_at, n.text, {columns}
             FROM notes n JOIN people pe ON pe.id = n.author_id
             WHERE n.thread_id = ?1 ORDER BY n.seq"
        ))?
        .query_map([thread], |r| {
            let id: String = r.get(0)?;
            Ok(Note {
                via: r.get(1)?,
                created_at: r.get(2)?,
                text: key.text(r, 3, &note_aad(thread, &id))?,
                author: person(r, 4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let people = if kind == "global" {
        let mut people: Vec<Person> = Vec::new();
        for n in &notes {
            if !people.iter().any(|p| p.handle == n.author.handle) {
                people.push(n.author.clone());
            }
        }
        people
    } else {
        conn.prepare(&format!(
            "SELECT {columns} FROM participants p JOIN people pe ON pe.id = p.person_id
             WHERE p.thread_id = ?1 ORDER BY p.rowid"
        ))?
        .query_map(params![thread], |r| person(r, 0))?
        .collect::<rusqlite::Result<_>>()?
    };
    Ok(Shown {
        title,
        people,
        notes,
    })
}

/// What a note shows of its text. A filter of secrets (a later version, not written yet) would go
/// here: it would hide what looks like a key or a password before the page renders the note.
fn shown_text(text: &str) -> &str {
    text
}

// ---------- the page ----------

/// A whole page, with `main` inside: no script, nothing loaded but its style and Geist. The
/// header is relevo web's (the mark and the name); `header_end` takes the place of its tabs.
fn document(status: StatusCode, title: &str, header_end: &str, main: &str) -> Response {
    let csp = format!(
        "default-src 'none'; style-src {}; font-src 'self'; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'",
        csp_hash(STYLE)
    );
    let page = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"referrer\" content=\"no-referrer\">\n\
         <meta name=\"robots\" content=\"noindex, nofollow\">\n\
         <title>{title}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<div class=\"page\">\n\
         <header>{mark}<span class=\"brand\">relevo</span>{header_end}</header>\n\
         <main>\n{main}</main>\n</div>\n</body>\n</html>\n",
        title = escape(title),
        mark = MARK.replace("role=\"img\" aria-label=\"Relevo\"", "aria-hidden=\"true\""),
    );
    page::html(status, csp, page)
}

async fn gone() -> Response {
    refused(
        StatusCode::NOT_FOUND,
        "This link no longer works",
        "Ask whoever sent it for a new one.",
    )
}

/// The page of a link that does not work (or of an address refused): no title, no names.
fn refused(status: StatusCode, title: &str, line: &str) -> Response {
    let main = format!(
        "<div class=\"gone\"><h1>{}</h1><p>{}</p></div>\n",
        escape(title),
        escape(line)
    );
    document(status, &format!("{title} · Relevo"), "", &main)
}

/// An open eye, drawn: the seat at the end of the thread, where the reader cannot write.
const EYE: &str = "<svg viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" \
    stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\">\
    <path d=\"M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8Z\"/>\
    <circle cx=\"8\" cy=\"8\" r=\"2\"/></svg>";

/// The thread as relevo web shows it open, and nothing else: no heading on screen (the title is
/// the first note's first line, which the note shows), who takes part beside the mark, and,
/// where a reply would go, one line that says the page is read-only and when it was made.
fn thread_page(t: &Shown, now: i64) -> Response {
    let mut main = format!(
        "<h1 class=\"sr\">{}</h1>\n<div class=\"convo\">\n",
        escape(&t.title)
    );
    let mut last_day = String::new();
    for (i, n) in t.notes.iter().enumerate() {
        let avatar = if n.author.system {
            MARK_SMALL
                .replace("relevo-tile-small", &format!("relevo-tile-{i}"))
                .replace(
                    "role=\"img\" aria-label=\"Relevo\"",
                    "class=\"av system\" aria-hidden=\"true\"",
                )
        } else {
            format!(
                "<span class=\"av c{}\" aria-hidden=\"true\">{}</span>",
                colour(&n.author.handle),
                escape(&initial(&n.author.handle))
            )
        };
        let bot = if n.author.bot {
            "<span class=\"bot\">bot</span>"
        } else {
            ""
        };
        let text = shown_text(&n.text);
        let body = if text.trim().is_empty() {
            String::new()
        } else {
            format!("<div class=\"text md\">{}</div>", render::html(text))
        };
        let offset = waiting::local_offset(n.created_at);
        // The day once, on the first note of each: the times after it say only the hour.
        let day = day(n.created_at, now, offset);
        let when = if day == last_day {
            hour(n.created_at, offset)
        } else {
            day_time(n.created_at, now, offset)
        };
        last_day = day;
        main.push_str(&format!(
            "<div class=\"msg\">\n<div class=\"av-col\">{avatar}<span class=\"line\"></span></div>\n\
             <div class=\"msg-body\">\n<div class=\"who\"><b title=\"{name}\">{name}</b>{bot}\
             <span title=\"via {via}\">via {via}</span><time datetime=\"{iso}\" title=\"{full}\">{when}</time></div>\n\
             {body}\n</div>\n</div>\n",
            name = escape(&n.author.shown()),
            via = escape(&n.via),
            iso = crate::db::rfc3339(n.created_at),
            full = escape(&full_time(n.created_at, offset)),
            when = escape(&when),
        ));
    }
    main.push_str(&format!(
        "<div class=\"msg end\">\n<div class=\"av-col\"><span class=\"av seat\">{EYE}</span></div>\n\
         <p class=\"msg-body\"><b>Read-only</b> <span>Current as of {} ({}). Reload to see newer \
         notes.</span></p>\n</div>\n</div>\n",
        escape(&day_time(now, now, waiting::local_offset(now))),
        zone(waiting::local_offset(now)),
    ));
    let header_end = match people_line(&t.people) {
        (line, _) if line.is_empty() => String::new(),
        (line, None) => format!("<span class=\"people\">{}</span>", escape(&line)),
        (line, Some(all)) => format!(
            "<span class=\"people\" title=\"{}\">{}</span>",
            escape(&all),
            escape(&line)
        ),
    };
    document(
        StatusCode::OK,
        &format!("{} · Relevo", t.title),
        &header_end,
        &main,
    )
}

/// Who takes part, in words, short enough for a phone: up to three, "@oscar, @pedro and a bot"
/// (bots counted, not named: those that wrote are named on their notes); past that, the first two
/// people "and 4 more", with the whole line for a tooltip. The release notes' author (the server itself) is not named:
/// the mark beside it says Relevo already.
fn people_line(people: &[Person]) -> (String, Option<String>) {
    let people: Vec<&Person> = people.iter().filter(|p| !p.system).collect();
    let humans: Vec<String> = people
        .iter()
        .filter(|p| !p.bot)
        .map(|p| p.shown())
        .collect();
    let mut parts: Vec<String> = humans.clone();
    match people.len() - humans.len() {
        0 => {}
        1 => parts.push("a bot".into()),
        n => parts.push(format!("{n} bots")),
    }
    let and = |parts: &[String]| match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    };
    if parts.len() > 3 {
        let mut short: Vec<String> = humans[..2].to_vec();
        short.push(format!("{} more", people.len() - 2));
        return (and(&short), Some(and(&parts)));
    }
    (and(&parts), None)
}

/// The colour of a handle's avatar, as `relevo web` picks it (`c0` to `c7`).
fn colour(handle: &str) -> u32 {
    handle
        .chars()
        .fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32))
        % 8
}

/// An avatar's letter: the handle's first, in capitals (a handle is ASCII, and never empty).
fn initial(handle: &str) -> String {
    handle
        .chars()
        .next()
        .map_or('?', |c| c.to_ascii_uppercase())
        .into()
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `at` in the server's time, `offset` seconds from UTC.
fn local(at: i64, offset: i64) -> time::PrimitiveDateTime {
    let t = time::OffsetDateTime::from_unix_timestamp(at + offset)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    time::PrimitiveDateTime::new(t.date(), t.time())
}

/// "28 Nov", with the year when it is not `now`'s.
fn day(at: i64, now: i64, offset: i64) -> String {
    let t = local(at, offset);
    let d = format!("{} {}", t.day(), MONTHS[t.month() as usize - 1]);
    if t.year() == local(now, offset).year() {
        d
    } else {
        format!("{d} {}", t.year())
    }
}

/// "28 Nov, 10:12".
fn day_time(at: i64, now: i64, offset: i64) -> String {
    format!("{}, {}", day(at, now, offset), hour(at, offset))
}

/// "10:12".
fn hour(at: i64, offset: i64) -> String {
    let t = local(at, offset);
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// "Saturday 28 November 2026, 10:12 UTC+1", for a time's tooltip.
fn full_time(at: i64, offset: i64) -> String {
    let t = local(at, offset);
    format!(
        "{} {} {} {}, {:02}:{:02} {}",
        t.weekday(),
        t.day(),
        t.month(),
        t.year(),
        t.hour(),
        t.minute(),
        zone(offset)
    )
}

/// "UTC", "UTC+1", "UTC-3:30".
fn zone(offset: i64) -> String {
    if offset == 0 {
        return "UTC".into();
    }
    let sign = if offset < 0 { '-' } else { '+' };
    let (h, m) = (offset.abs() / 3600, offset.abs() % 3600 / 60);
    if m == 0 {
        format!("UTC{sign}{h}")
    } else {
        format!("UTC{sign}{h}:{m:02}")
    }
}

/// Note text as HTML, with the rules of `relevo web` (`parseNote` and `parseInline` in
/// src/web/app.js, which this follows step by step): paragraphs and line breaks, headings,
/// fenced code, lists, separators, quotes, tables, inline code, bold, italic, mentions and links
/// to http(s) and mailto addresses. Everything else is text, escaped.
pub(crate) mod render {
    use std::collections::HashMap;

    use super::escape;

    /// JavaScript's `\s`.
    fn space(c: char) -> bool {
        (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
    }

    fn trim(s: &str) -> &str {
        s.trim_matches(space)
    }

    fn handle_char(c: char) -> bool {
        c.is_ascii_alphanumeric() || c == '_' || c == '-'
    }

    /// `^ {0,3}(`{3,}|~{3,})`: the fence's character and length.
    fn fence(line: &str) -> Option<(char, usize)> {
        let rest = line.trim_start_matches(' ');
        if line.len() - rest.len() > 3 {
            return None;
        }
        let c = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
        let n = rest.chars().take_while(|&x| x == c).count();
        (n >= 3).then_some((c, n))
    }

    /// `^ {0,3}<c>{n,}\s*$`.
    fn closes(line: &str, (c, n): (char, usize)) -> bool {
        let rest = line.trim_start_matches(' ');
        if line.len() - rest.len() > 3 {
            return false;
        }
        let run = rest.chars().take_while(|&x| x == c).count();
        run >= n && rest[run..].chars().all(space)
    }

    /// `^ {0,3}(#{1,6})([ \t][\s\S]*)?$`: a heading's number of marks, and its text without
    /// them, the closing ones (`## Plan ##`) and the spaces around (`heading` in app.js).
    fn heading(line: &str) -> Option<(usize, &str)> {
        let rest = line.trim_start_matches(' ');
        if line.len() - rest.len() > 3 {
            return None;
        }
        let marks = rest.chars().take_while(|&c| c == '#').count();
        let after = &rest[marks..];
        if !(1..=6).contains(&marks) || !(after.is_empty() || after.starts_with([' ', '\t'])) {
            return None;
        }
        let mut text = after.trim_end_matches([' ', '\t']);
        let open = text.trim_end_matches('#');
        if open.is_empty() || open.ends_with([' ', '\t']) {
            text = open;
        }
        Some((marks, text.trim_matches([' ', '\t'])))
    }

    /// `^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$`: a separator.
    fn rule(line: &str) -> bool {
        let rest = line.trim_start_matches(' ');
        if line.len() - rest.len() > 3 {
            return false;
        }
        let Some(c) = rest.chars().next().filter(|c| "-*_".contains(*c)) else {
            return false;
        };
        rest.chars().all(|x| x == c || x == ' ' || x == '\t')
            && rest.chars().filter(|&x| x == c).count() >= 3
    }

    /// `^ {0,3}> ?`: a quote's line, without its marker.
    fn quote(line: &str) -> Option<&str> {
        let rest = line.trim_start_matches(' ');
        if line.len() - rest.len() > 3 {
            return None;
        }
        let rest = rest.strip_prefix('>')?;
        Some(rest.strip_prefix(' ').unwrap_or(rest))
    }

    /// Quotes inside quotes, at most this deep; past it, `>` is text.
    const QUOTE_DEPTH: usize = 3;

    /// A table line's cells, trimmed (`cells` in app.js).
    fn cells(line: &str) -> Vec<String> {
        let mut s = trim(line);
        s = s.strip_prefix('|').unwrap_or(s);
        if s.ends_with('|') && !s.ends_with("\\|") {
            s = &s[..s.len() - 1];
        }
        let mut out = Vec::new();
        let mut cell = String::new();
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' && chars.peek() == Some(&'|') {
                cell.push('|');
                chars.next();
            } else if c == '|' {
                out.push(trim(&cell).to_string());
                cell.clear();
            } else {
                cell.push(c);
            }
        }
        out.push(trim(&cell).to_string());
        out
    }

    /// The alignment of each column of the table whose header is line `i` (`""`, `"c"` or `"r"`),
    /// if one starts there (`tableAt` in app.js).
    fn table_at(lines: &[&str], i: usize) -> Option<Vec<&'static str>> {
        if !lines[i].contains('|') || i + 1 >= lines.len() || !lines[i + 1].contains('|') {
            return None;
        }
        let marks = cells(lines[i + 1]);
        // `^:?-+:?$`
        let dashes = |m: &str| {
            let m = m.strip_prefix(':').unwrap_or(m);
            let m = m.strip_suffix(':').unwrap_or(m);
            !m.is_empty() && m.chars().all(|c| c == '-')
        };
        if !marks.iter().all(|m| dashes(m)) || marks.len() != cells(lines[i]).len() {
            return None;
        }
        Some(
            marks
                .iter()
                .map(|m| match (m.starts_with(':'), m.ends_with(':')) {
                    (true, true) => "c",
                    (false, true) => "r",
                    _ => "",
                })
                .collect(),
        )
    }

    /// `^(?:https?:\/\/|mailto:)[^\s(]+$`, any case: an address a link may have (it ends at the
    /// first `)`, so one with a `(` would be cut short).
    fn safe_url(s: &[char]) -> bool {
        let start: String = s.iter().take(8).collect::<String>().to_ascii_lowercase();
        let Some(scheme) = ["https://", "http://", "mailto:"]
            .into_iter()
            .find(|p| start.starts_with(p))
        else {
            return false;
        };
        s.len() > scheme.len() && !s.iter().any(|&c| space(c) || c == '(')
    }

    /// `^ {0,3}[-*•] +(\S.*)$`: the item's text.
    fn item(line: &str) -> Option<&str> {
        let rest = line.trim_start_matches(' ');
        if line.len() - rest.len() > 3 {
            return None;
        }
        let rest = rest
            .strip_prefix(['-', '*', '•'])?
            .strip_prefix(' ')?
            .trim_start_matches(' ');
        let first = rest.chars().next()?;
        // `.` matches neither line separator.
        (!space(first) && !rest.contains(['\u{2028}', '\u{2029}'])).then_some(rest)
    }

    /// A note as HTML.
    pub fn html(text: &str) -> String {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut out = String::new();
        blocks(&text, 0, &mut out);
        out
    }

    /// The blocks of `text`, inside `depth` quotes.
    fn blocks(text: &str, depth: usize, out: &mut String) {
        let lines: Vec<&str> = text.split('\n').collect();
        let mut para = Para::default();
        let mut closers = Closers {
            lines: &lines,
            found: HashMap::new(),
        };
        let mut i = 0;
        while i < lines.len() {
            if let Some(mark) = fence(lines[i]) {
                para.end(out);
                let mut code = Vec::new();
                i += 1;
                while i < lines.len() && !closes(lines[i], mark) {
                    code.push(lines[i]);
                    i += 1;
                }
                out.push_str("<pre><code>");
                out.push_str(&escape(&code.join("\n")));
                out.push_str("</code></pre>");
                i += 1;
                continue;
            }
            // Neither a heading nor an item inside an inline code span the paragraph opened and
            // a later line of it closes.
            if let Some((marks, head)) = heading(lines[i])
                && !(para.open > 0 && closers.closes(i, para.open))
            {
                para.end(out);
                if !head.is_empty() {
                    let tag = format!("h{}", marks.min(3) + 2);
                    out.push_str(&format!("<{tag}>"));
                    inline(&head.chars().collect::<Vec<_>>(), false, out);
                    out.push_str(&format!("</{tag}>"));
                }
                i += 1;
                continue;
            }
            if rule(lines[i]) && !(para.open > 0 && closers.closes(i, para.open)) {
                para.end(out);
                out.push_str("<hr>");
                i += 1;
                continue;
            }
            if let Some(align) = table_at(&lines, i)
                && !(para.open > 0 && closers.closes(i, para.open))
            {
                para.end(out);
                // A row's own cells, those past the header's dropped; none added, so that a row
                // of a few bytes is never drawn as thousands of empty cells.
                let row = |line: &str, cell: &str, out: &mut String| {
                    out.push_str("<tr>");
                    for (text, a) in cells(line).iter().zip(&align) {
                        if a.is_empty() {
                            out.push_str(&format!("<{cell}>"));
                        } else {
                            out.push_str(&format!("<{cell} class=\"{a}\">"));
                        }
                        inline(&text.chars().collect::<Vec<_>>(), false, out);
                        out.push_str(&format!("</{cell}>"));
                    }
                    out.push_str("</tr>");
                };
                out.push_str("<div class=\"table\"><table><thead>");
                row(lines[i], "th", out);
                out.push_str("</thead>");
                i += 2;
                let mut body = String::new();
                while i < lines.len() && !trim(lines[i]).is_empty() && lines[i].contains('|') {
                    row(lines[i], "td", &mut body);
                    i += 1;
                }
                if !body.is_empty() {
                    out.push_str("<tbody>");
                    out.push_str(&body);
                    out.push_str("</tbody>");
                }
                out.push_str("</table></div>");
                continue;
            }
            if depth < QUOTE_DEPTH
                && quote(lines[i]).is_some()
                && !(para.open > 0 && closers.closes(i, para.open))
            {
                para.end(out);
                let mut quoted = Vec::new();
                while let Some(line) = lines.get(i).and_then(|l| quote(l)) {
                    quoted.push(line);
                    i += 1;
                }
                let mut inner = String::new();
                blocks(&quoted.join("\n"), depth + 1, &mut inner);
                if !inner.is_empty() {
                    out.push_str("<blockquote>");
                    out.push_str(&inner);
                    out.push_str("</blockquote>");
                }
                continue;
            }
            if item(lines[i]).is_some() && !(para.open > 0 && closers.closes(i, para.open)) {
                para.end(out);
                let mut items: Vec<Vec<&str>> = Vec::new();
                while i < lines.len() {
                    if let Some(text) = item(lines[i]) {
                        items.push(vec![text]);
                    } else if let Some(last) = items.last_mut()
                        && lines[i].starts_with(space)
                        && !trim(lines[i]).is_empty()
                    {
                        // An indented line goes on with the item above.
                        last.push(trim(lines[i]));
                    } else {
                        break;
                    }
                    i += 1;
                }
                out.push_str("<ul>");
                for item in items {
                    out.push_str("<li>");
                    inline(&item.join("\n").chars().collect::<Vec<_>>(), false, out);
                    out.push_str("</li>");
                }
                out.push_str("</ul>");
                continue;
            }
            if trim(lines[i]).is_empty() {
                para.end(out);
            } else {
                para.push(lines[i]);
            }
            i += 1;
        }
        para.end(out);
    }

    /// The paragraph so far, and the run of backticks it opened and has not closed (`open`, its
    /// length; 0 if none), as `inCodeSpan` in app.js finds it. Kept as lines come, not found again
    /// for each line: a note's time grows with its length, not with its square.
    #[derive(Default)]
    struct Para {
        text: Vec<char>,
        /// Where scanning goes on from: the text before it is read.
        at: usize,
        open: usize,
    }

    impl Para {
        fn push(&mut self, line: &str) {
            if !self.text.is_empty() {
                self.text.push('\n');
            }
            let from = self.text.len();
            self.text.extend(line.chars());
            if self.open > 0 {
                // Runs never span lines: the run left open can only close in the new one.
                match closing_ticks(&self.text, from, self.open) {
                    Some(close) => (self.at, self.open) = (close + self.open, 0),
                    None => return,
                }
            }
            while self.at < self.text.len() {
                if self.text[self.at] != '`' {
                    self.at += 1;
                    continue;
                }
                let n = run(&self.text, self.at, '`');
                match closing_ticks(&self.text, self.at + n, n) {
                    Some(close) => self.at = close + n,
                    None => {
                        (self.at, self.open) = (self.text.len(), n);
                        return;
                    }
                }
            }
        }

        fn end(&mut self, out: &mut String) {
            if !self.text.is_empty() {
                out.push_str("<p>");
                inline(&self.text, false, out);
                out.push_str("</p>");
            }
            *self = Para::default();
        }
    }

    /// Whether a run of exactly `n` backticks closes a span from line `i` on, before a blank
    /// line. Lines are asked in order, so what a search found holds for the later ones up to it:
    /// each line is searched at most once for each `n`.
    struct Closers<'a> {
        lines: &'a [&'a str],
        /// For each `n`, the line the last search stopped at, and whether it holds such a run (or
        /// is blank, or the end).
        found: HashMap<usize, (usize, bool)>,
    }

    impl Closers<'_> {
        fn closes(&mut self, i: usize, n: usize) -> bool {
            if let Some(&(at, found)) = self.found.get(&n)
                && (i < at || (found && i == at))
            {
                return found;
            }
            for j in i..self.lines.len() {
                let line = self.lines[j];
                if trim(line).is_empty() {
                    self.found.insert(n, (j, false));
                    return false;
                }
                let chars: Vec<char> = line.chars().collect();
                if closing_ticks(&chars, 0, n).is_some() {
                    self.found.insert(n, (j, true));
                    return true;
                }
            }
            self.found.insert(n, (self.lines.len(), false));
            false
        }
    }

    fn run(s: &[char], from: usize, c: char) -> usize {
        s[from..].iter().take_while(|&&x| x == c).count()
    }

    /// Where a run of exactly `n` backticks starts, from `from` on.
    fn closing_ticks(s: &[char], from: usize, n: usize) -> Option<usize> {
        let mut j = from;
        while j < s.len() {
            if s[j] != '`' {
                j += 1;
                continue;
            }
            let m = run(s, j, '`');
            if m == n {
                return Some(j);
            }
            j += m;
        }
        None
    }

    /// The `*` that closes an emphasis opened before `from` (not part of `**`).
    fn closing_star(s: &[char], from: usize) -> Option<usize> {
        for j in from..s.len() {
            if s[j] == '\n' && s.get(j + 1) == Some(&'\n') {
                return None;
            }
            if s[j] == '*' && s.get(j + 1) != Some(&'*') && s[j - 1] != '*' {
                return Some(j);
            }
        }
        None
    }

    fn find(s: &[char], from: usize, what: &[char]) -> Option<usize> {
        (from..s.len().saturating_sub(what.len() - 1)).find(|&j| s[j..].starts_with(what))
    }

    /// The mention at the start of `s` (which starts with `@`), as the server reads one: its
    /// length in characters.
    fn mention(s: &[char]) -> Option<usize> {
        // ^@([A-Za-z0-9][A-Za-z0-9_-]{1,31})(\/[A-Za-z0-9._@/-]*)?
        if !s.get(1).is_some_and(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let name = 1 + s[2..]
            .iter()
            .take(31)
            .take_while(|&&c| handle_char(c))
            .count();
        if name < 2 {
            return None;
        }
        let mut end = 1 + name;
        if s.get(end) == Some(&'/') {
            end += 1 + s[end + 1..]
                .iter()
                .take_while(|&&c| c.is_ascii_alphanumeric() || "._@/-".contains(c))
                .count();
        }
        // Without trailing punctuation (`[.,;:!?)\-/']+$`).
        while end > 0 && ".,;:!?)-/'".contains(s[end - 1]) {
            end -= 1;
        }
        // Still `^@[A-Za-z0-9][A-Za-z0-9_-]{1,31}`.
        let kept = s[2..end].iter().take_while(|&&c| handle_char(c)).count();
        (end >= 3 && s[1].is_ascii_alphanumeric() && kept >= 1).then_some(end)
    }

    /// The first `c` in `s` from `from` on; `usize::MAX` if none.
    fn next(s: &[char], c: char, from: usize) -> usize {
        s.get(from..)
            .and_then(|rest| rest.iter().position(|&x| x == c))
            .map_or(usize::MAX, |at| from + at)
    }

    /// One paragraph's inline HTML: text, line breaks, code, bold, italic, mentions and links
    /// (none inside another: `in_link`).
    fn inline(s: &[char], in_link: bool, out: &mut String) {
        let mut buf = String::new();
        let flush = |buf: &mut String, out: &mut String| {
            out.push_str(&escape(buf));
            buf.clear();
        };
        // The next `]` and `)` from where the last search began (`usize::MAX`: none), as in
        // app.js: a long text full of `[` is not read again from each.
        let (mut bracket, mut paren) = (0, 0);
        let mut i = 0;
        while i < s.len() {
            let c = s[i];
            if c == '`' {
                let n = run(s, i, '`');
                if let Some(close) = closing_ticks(s, i + n, n) {
                    flush(&mut buf, out);
                    let mut code: Vec<char> = s[i + n..close]
                        .iter()
                        .map(|&c| if c == '\n' { ' ' } else { c })
                        .collect();
                    let len = code.len();
                    if len > 2
                        && code[0] == ' '
                        && code[len - 1] == ' '
                        && code.iter().any(|&c| !space(c))
                    {
                        code = code[1..len - 1].to_vec();
                    }
                    out.push_str("<code>");
                    out.push_str(&escape(&code.iter().collect::<String>()));
                    out.push_str("</code>");
                    i = close + n;
                } else {
                    buf.extend(&s[i..i + n]);
                    i += n;
                }
                continue;
            }
            if c == '*'
                && s.get(i + 1) == Some(&'*')
                && let Some(close) = find(s, i + 2, &['*', '*'])
                && close > i + 2
                && !space(s[i + 2])
                && !space(s[close - 1])
            {
                flush(&mut buf, out);
                out.push_str("<strong>");
                inline(&s[i + 2..close], in_link, out);
                out.push_str("</strong>");
                i = close + 2;
                continue;
            }
            if c == '*'
                && s.get(i + 1) != Some(&'*')
                && !(i > 0 && (s[i - 1].is_ascii_alphanumeric() || s[i - 1] == '*'))
                && let Some(close) = closing_star(s, i + 1)
                && close > i + 1
                && !space(s[i + 1])
                && !space(s[close - 1])
            {
                flush(&mut buf, out);
                out.push_str("<em>");
                inline(&s[i + 1..close], in_link, out);
                out.push_str("</em>");
                i = close + 1;
                continue;
            }
            if c == '@'
                && (i == 0 || !(s[i - 1].is_ascii_alphanumeric() || "._-+/@`".contains(s[i - 1])))
                && let Some(len) = mention(&s[i..])
            {
                flush(&mut buf, out);
                out.push_str("<span class=\"mention\">");
                out.push_str(&escape(&s[i..i + len].iter().collect::<String>()));
                out.push_str("</span>");
                i += len;
                continue;
            }
            if c == '[' && !in_link {
                let open = next(s, '[', i + 1);
                if bracket <= i {
                    bracket = next(s, ']', i + 1);
                }
                if bracket != usize::MAX
                    && bracket > i + 1
                    && bracket < open
                    && s.get(bracket + 1) == Some(&'(')
                {
                    if paren <= bracket {
                        paren = next(s, ')', bracket + 2);
                    }
                    if paren != usize::MAX && safe_url(&s[bracket + 2..paren]) {
                        flush(&mut buf, out);
                        out.push_str(&format!(
                            "<a href=\"{}\" rel=\"noopener noreferrer nofollow\" target=\"_blank\">",
                            escape(&s[bracket + 2..paren].iter().collect::<String>())
                        ));
                        inline(&s[i + 1..bracket], true, out);
                        out.push_str("</a>");
                        i = paren + 1;
                        continue;
                    }
                }
            }
            if c == '\n' {
                flush(&mut buf, out);
                out.push_str("<br>");
                i += 1;
                continue;
            }
            buf.push(c);
            i += 1;
        }
        flush(&mut buf, out);
    }
}

#[cfg(test)]
mod tests {
    use super::render::html;
    use super::*;

    #[test]
    fn opens_count_per_address_and_minute() {
        let mut o = Opens::default();
        let (a, b): (IpAddr, IpAddr) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        for _ in 0..MAX_OPENS {
            assert!(o.take(a, 120));
        }
        assert!(!o.take(a, 179));
        assert!(o.take(b, 179));
        assert!(o.take(a, 180));
    }

    #[test]
    fn times_in_words() {
        // 2 Dec 2026, 18:40 UTC.
        let at = 1_796_169_600 + 18 * 3600 + 40 * 60;
        assert_eq!(day_time(at, at, 0), "2 Dec, 18:40");
        assert_eq!(day_time(at, at, 3600), "2 Dec, 19:40");
        assert_eq!(day_time(at - 365 * 86400, at, 0), "2 Dec 2025, 18:40");
        assert_eq!(
            full_time(at, 3600),
            "Wednesday 2 December 2026, 19:40 UTC+1"
        );
        assert_eq!(zone(0), "UTC");
        assert_eq!(zone(-(3 * 3600 + 1800)), "UTC-3:30");
    }

    fn person(handle: &str, bot: bool) -> Person {
        Person {
            handle: handle.into(),
            bot,
            system: false,
        }
    }

    #[test]
    fn who_takes_part_in_words() {
        let line = |people: &[Person]| people_line(people);
        assert_eq!(
            line(&[
                person("oscar", false),
                person("pedro", false),
                person("digest", true),
            ]),
            ("@oscar, @pedro and a bot".into(), None)
        );
        assert_eq!(line(&[person("oscar", false)]), ("@oscar".into(), None));
        assert_eq!(
            line(&[person("aa", true), person("bb", true)]),
            ("2 bots".into(), None)
        );
        assert_eq!(
            line(&[
                person("aa", false),
                person("bb", false),
                person("cc", false)
            ]),
            ("@aa, @bb and @cc".into(), None)
        );
        // Past three, two people and how many more, everyone in the tooltip.
        let many: Vec<Person> = ["aa", "bb", "cc"]
            .map(|n| person(n, false))
            .into_iter()
            .chain([person("bot", true)])
            .collect();
        assert_eq!(
            line(&many),
            (
                "@aa, @bb and 2 more".into(),
                Some("@aa, @bb, @cc and a bot".into())
            )
        );
        let bots: Vec<Person> = ["aa", "bb", "cc", "dd"].map(|n| person(n, true)).into();
        assert_eq!(line(&bots), ("4 bots".into(), None));
        // The server itself, the release notes' author, is not named here; on its notes it is
        // "Relevo", not "@relevo".
        let mut relevo = person("relevo", false);
        relevo.system = true;
        assert_eq!(line(std::slice::from_ref(&relevo)), (String::new(), None));
        assert_eq!(relevo.shown(), "Relevo");
        assert_eq!(person("pedro", true).shown(), "@pedro");
    }

    #[test]
    fn times_say_the_hour_alone_within_a_day() {
        let at = 1_796_169_600 + 9 * 3600;
        assert_eq!(hour(at, 0), "09:00");
        assert_eq!(hour(at, -3600), "08:00");
    }

    #[test]
    fn avatars_as_relevo_web_draws_them() {
        // The handle's letter, as the note is signed.
        assert_eq!(initial("pedro"), "P");
        assert_eq!(initial("9lives"), "9");
        assert_eq!(initial(""), "?");
        // h = h * 31 + c over the handle, as app.js's `colour`.
        assert_eq!(colour("ana"), (((97 * 31 + 110) * 31 + 97) % 8) as u32);
    }

    // The cases of tests/web/render.test.js, for the same output as relevo web (its `show` keeps
    // `>` and quotes; this escapes them too, and writes `<br>` for `<br></br>`).
    #[test]
    fn script_tags_and_html_stay_text() {
        assert_eq!(
            html("Hi <script>alert(1)</script> <img src=x onerror=alert(2)> &amp;"),
            "<p>Hi &lt;script&gt;alert(1)&lt;/script&gt; &lt;img src=x onerror=alert(2)&gt; &amp;amp;</p>"
        );
        assert_eq!(
            html("\"><svg onload=alert(1)> ' <!-- x -->"),
            "<p>&quot;&gt;&lt;svg onload=alert(1)&gt; &#39; &lt;!-- x --&gt;</p>"
        );
    }

    #[test]
    fn paragraphs_and_line_breaks() {
        assert_eq!(html("one\ntwo\n\n\nthree"), "<p>one<br>two</p><p>three</p>");
        assert_eq!(html("a\r\nb"), "<p>a<br>b</p>");
        assert_eq!(html("\n\n"), "");
    }

    #[test]
    fn fenced_code_blocks() {
        assert_eq!(
            html("Look:\n```js\n<script>x()</script>\n  **not bold**\n```\nafter"),
            "<p>Look:</p><pre><code>&lt;script&gt;x()&lt;/script&gt;\n  **not bold**</code></pre><p>after</p>"
        );
        assert_eq!(
            html("~~~~\na\n~~~\nb\n~~~~"),
            "<pre><code>a\n~~~\nb</code></pre>"
        );
        assert_eq!(
            html("```\n@ana <b>"),
            "<pre><code>@ana &lt;b&gt;</code></pre>"
        );
        assert_eq!(html("```\na\n~~~\n```"), "<pre><code>a\n~~~</code></pre>");
        assert_eq!(
            html("```\n</code></pre><script>"),
            "<pre><code>&lt;/code&gt;&lt;/pre&gt;&lt;script&gt;</code></pre>"
        );
    }

    #[test]
    fn inline_code_bold_italic() {
        assert_eq!(
            html("use `a <b> c` now"),
            "<p>use <code>a &lt;b&gt; c</code> now</p>"
        );
        assert_eq!(html("``a ` b``"), "<p><code>a ` b</code></p>");
        assert_eq!(html("a ` lone"), "<p>a ` lone</p>");
        assert_eq!(
            html("**bold** and *it*"),
            "<p><strong>bold</strong> and <em>it</em></p>"
        );
        assert_eq!(
            html("**bold *in* it**"),
            "<p><strong>bold <em>in</em> it</strong></p>"
        );
        assert_eq!(html("2*3*4 and * not *"), "<p>2*3*4 and * not *</p>");
        assert_eq!(html("** no **"), "<p>** no **</p>");
        assert_eq!(html("**<b>**"), "<p><strong>&lt;b&gt;</strong></p>");
    }

    #[test]
    fn mentions_as_the_server_reads_them() {
        assert_eq!(
            html("@ana look"),
            "<p><span class=\"mention\">@ana</span> look</p>"
        );
        assert_eq!(
            html("(@ana)."),
            "<p>(<span class=\"mention\">@ana</span>).</p>"
        );
        assert_eq!(
            html("ask @ana/pagos-api@feat/refunds."),
            "<p>ask <span class=\"mention\">@ana/pagos-api@feat/refunds</span>.</p>"
        );
        for text in [
            "pedro@empresa.com",
            "https://x.com/@ana",
            "@@ana",
            "`@ana`",
            "@a",
            "@ alone",
            "@<script>",
        ] {
            assert!(!html(text).contains("mention"), "{text}");
        }
    }

    /// A link is an `<a>` to an http(s) or mailto address, opened apart and told nothing of the
    /// page; any other address, a bare one included, stays text. `links()` in
    /// tests/web/render.test.js has these cases.
    #[test]
    fn links() {
        let a = |href: &str, text: &str| {
            format!(
                "<a href=\"{href}\" rel=\"noopener noreferrer nofollow\" target=\"_blank\">{text}</a>"
            )
        };
        for (text, out) in [
            (
                "see [the PR](https://github.com/o/r/pull/69).".to_string(),
                format!(
                    "<p>see {}.</p>",
                    a("https://github.com/o/r/pull/69", "the PR")
                ),
            ),
            (
                "[**Docs** `x` @ana](HTTP://x.y/a?b=1&c=2)".to_string(),
                format!(
                    "<p>{}</p>",
                    a(
                        "HTTP://x.y/a?b=1&amp;c=2",
                        "<strong>Docs</strong> <code>x</code> <span class=\"mention\">@ana</span>"
                    )
                ),
            ),
            (
                "[mail](mailto:ana@x.y)".to_string(),
                format!("<p>{}</p>", a("mailto:ana@x.y", "mail")),
            ),
            // The address is an attribute, escaped: no way out of its quotes.
            (
                "[x](https://x.y/\"onmouseover='alert`1`'<b>)".to_string(),
                format!(
                    "<p>{}</p>",
                    a(
                        "https://x.y/&quot;onmouseover=&#39;alert`1`&#39;&lt;b&gt;",
                        "x"
                    )
                ),
            ),
            // No link inside a link: the inner one stays text.
            (
                "[a [b](https://b.c) c](https://d.e)".to_string(),
                "<p>[a <a href=\"https://b.c\" rel=\"noopener noreferrer nofollow\" \
                 target=\"_blank\">b</a> c](https://d.e)</p>"
                    .to_string(),
            ),
        ] {
            assert_eq!(html(&text), out, "{text:?}");
        }
        // Text, all of them: other schemes, however written; spaces; nothing after the scheme;
        // empty text; a bare address.
        for text in [
            "[x](javascript:alert(1))",
            "[x](JavaScript:alert(1))",
            "[x]( https://x.y)",
            "[x](\u{1}javascript:alert(1))",
            "[x](data:text/html,<script>alert(1)</script>)",
            "[x](vbscript:msgbox(1))",
            "[x](//evil.example)",
            "[x](/relative)",
            "[x](https://x.y z)",
            "[Rust](https://w.org/Rust_(language))",
            "[x](https://)",
            "[](https://x.y)",
            "[x] (https://x.y)",
            "see https://evil.example/?a=<x>",
        ] {
            let out = html(text);
            assert!(!out.contains("<a"), "{text:?}: {out}");
            assert!(
                !out.contains("<script") && !out.contains("<x>"),
                "{text:?}: {out}"
            );
        }
    }

    /// `#` to `######` and a space, a tab or the end of the line: a heading, without the marks,
    /// the closing ones or the spaces around; `#` an h3, `##` an h4, the rest an h5.
    /// `heading()` in tests/web/render.test.js has these cases.
    #[test]
    fn headings() {
        for (text, out) in [
            ("# Relevo 0.5.0", "<h3>Relevo 0.5.0</h3>"),
            ("## Plan", "<h4>Plan</h4>"),
            ("   ### Plan ###  ", "<h5>Plan</h5>"),
            ("#\tTabbed", "<h3>Tabbed</h3>"),
            ("###### six", "<h5>six</h5>"),
            ("# C# #", "<h3>C#</h3>"),
            (
                "# **a** `b` @ana",
                "<h3><strong>a</strong> <code>b</code> <span class=\"mention\">@ana</span></h3>",
            ),
            ("#", ""),
            ("# #", ""),
            ("a\n# b\nc", "<p>a</p><h3>b</h3><p>c</p>"),
            ("# - a\n- b", "<h3>- a</h3><ul><li>b</li></ul>"),
            ("<b>\n## <i>", "<p>&lt;b&gt;</p><h4>&lt;i&gt;</h4>"),
            // No heading: a word that starts with #, seven marks, four spaces in, inside an open
            // code span, inside a fenced block.
            ("#431 is open", "<p>#431 is open</p>"),
            ("####### x", "<p>####### x</p>"),
            ("    # code", "<p>    # code</p>"),
            (
                "Run `make\n# all` now",
                "<p>Run <code>make # all</code> now</p>",
            ),
            ("```\n# x\n```", "<pre><code># x</code></pre>"),
        ] {
            assert_eq!(html(text), out, "{text:?}");
        }
    }

    /// GFM tables: a header, a line of `-` (`:` for the alignment) with as many cells, rows
    /// until a blank line or one with no `|`. `tables()` in tests/web/render.test.js has these
    /// cases.
    #[test]
    fn tables() {
        assert_eq!(
            html(
                "| Tool | Does | PR |\n|---|:-:|--:|\n| `link` | gives a link | #63 |\n| @ana | <b> | |\nafter"
            ),
            "<div class=\"table\"><table><thead><tr><th>Tool</th><th class=\"c\">Does</th>\
             <th class=\"r\">PR</th></tr></thead><tbody><tr><td><code>link</code></td>\
             <td class=\"c\">gives a link</td><td class=\"r\">#63</td></tr><tr><td>\
             <span class=\"mention\">@ana</span></td><td class=\"c\">&lt;b&gt;</td>\
             <td class=\"r\"></td></tr></tbody></table></div><p>after</p>"
        );
        // Without the outer pipes; `\|` inside a cell, in code too; cells past the header
        // dropped, missing ones empty; a header alone.
        assert_eq!(
            html("a | b\n--|--\n`x \\| y` | 2 | 3\nonly"),
            "<div class=\"table\"><table><thead><tr><th>a</th><th>b</th></tr></thead><tbody>\
             <tr><td><code>x | y</code></td><td>2</td></tr></tbody></table></div><p>only</p>"
        );
        // A short row is not filled in: its own cells only.
        assert_eq!(
            html("| a | b |\n|---|---|\n| 1 |"),
            "<div class=\"table\"><table><thead><tr><th>a</th><th>b</th></tr></thead><tbody>\
             <tr><td>1</td></tr></tbody></table></div>"
        );
        assert_eq!(
            html("|a|\n|-|"),
            "<div class=\"table\"><table><thead><tr><th>a</th></tr></thead></table></div>"
        );
        // Not a table: no line of `-` under it, cells that do not match, a line of `-` without
        // `|` (a separator), inside an open code span.
        for (text, out) in [
            ("| a | b |\n| c | d |", "<p>| a | b |<br>| c | d |</p>"),
            ("| a | b |\n|---|", "<p>| a | b |<br>|---|</p>"),
            ("| a |\n|-x-|", "<p>| a |<br>|-x-|</p>"),
            ("a | b\n---", "<p>a | b</p><hr>"),
            (
                "Run `a\n| b |\n|---|\nc`",
                "<p>Run <code>a | b | |---| c</code></p>",
            ),
        ] {
            assert_eq!(html(text), out, "{text:?}");
        }
    }

    /// `>` lines: a quote, its text read as a note of its own, up to three deep.
    #[test]
    fn quotes_and_separators() {
        assert_eq!(
            html("> **said**\n>- one\n>\n> > deeper\nafter"),
            "<blockquote><p><strong>said</strong></p><ul><li>one</li></ul>\
             <blockquote><p>deeper</p></blockquote></blockquote><p>after</p>"
        );
        assert_eq!(html(">"), "");
        assert_eq!(
            html(">>>> four"),
            "<blockquote><blockquote><blockquote><p>&gt; four</p></blockquote></blockquote></blockquote>"
        );
        assert_eq!(
            html("> <script>"),
            "<blockquote><p>&lt;script&gt;</p></blockquote>"
        );
        for text in ["---", "***", "___", " - - -", "*\t*\t*  "] {
            assert_eq!(html(text), "<hr>", "{text:?}");
        }
        assert_eq!(html("a\n---\nb"), "<p>a</p><hr><p>b</p>");
        for (text, out) in [
            ("--", "<p>--</p>"),
            ("-*-", "<p>-*-</p>"),
            ("    ---", "<p>    ---</p>"),
            ("Run `a\n---\nb`", "<p>Run <code>a --- b</code></p>"),
        ] {
            assert_eq!(html(text), out, "{text:?}");
        }
    }

    #[test]
    fn lists() {
        assert_eq!(
            html("Changes:\n- one **bold**\n* two `code` <b>\n• three @ana\nafter"),
            "<p>Changes:</p><ul><li>one <strong>bold</strong></li><li>two <code>code</code> \
             &lt;b&gt;</li><li>three <span class=\"mention\">@ana</span></li></ul><p>after</p>"
        );
        assert_eq!(
            html("-1 degrees\nnot - an item"),
            "<p>-1 degrees<br>not - an item</p>"
        );
        assert_eq!(
            html("Run `make\n- all` now"),
            "<p>Run <code>make - all</code> now</p>"
        );
        assert_eq!(
            html("Run `make\n- all"),
            "<p>Run `make</p><ul><li>all</li></ul>"
        );
        assert_eq!(
            html("Run `make` then\n- all"),
            "<p>Run <code>make</code> then</p><ul><li>all</li></ul>"
        );
        assert_eq!(
            html("- one long\n  item\n- two"),
            "<ul><li>one long<br>item</li><li>two</li></ul>"
        );
        assert_eq!(
            html("- one\n  - sub\n- two"),
            "<ul><li>one</li><li>sub</li><li>two</li></ul>"
        );
        assert_eq!(
            html("- one\n    - deep\n- two"),
            "<ul><li>one<br>- deep</li><li>two</li></ul>"
        );
        assert_eq!(
            html("- one\n\n  later"),
            "<ul><li>one</li></ul><p>  later</p>"
        );
    }

    /// A note of 64 KiB that makes every line ask whether it sits in a code span renders in
    /// a time that grows with its length, not its square (it took seconds).
    #[test]
    fn a_long_note_renders_in_linear_time() {
        let note = format!("`\n{}`", "- a\n".repeat(16 * 1024));
        let started = std::time::Instant::now();
        let out = html(&note);
        assert!(out.starts_with("<p><code>"), "{}", &out[..40]);
        html(&"`` x\n- a\n".repeat(6 * 1024));
        html(&"[".repeat(64 * 1024));
        html(&"[a](".repeat(16 * 1024));
        html(&"[a](https://x ".repeat(5 * 1024));
        html(&"| a |\n".repeat(16 * 1024));
        // A wide header and rows of a single `|`: the HTML stays the size of the note, not of
        // its columns times its rows.
        let wide = format!(
            "{}\n{}\n{}",
            "|".repeat(10_001),
            "-|".repeat(10_000),
            "|\n".repeat(16_000)
        );
        assert!(html(&wide).len() < 20 * wide.len());
        assert!(started.elapsed() < std::time::Duration::from_millis(500));
    }

    #[test]
    fn only_allowed_elements_whatever_the_text() {
        let allowed = [
            "p",
            "br",
            "code",
            "pre",
            "ul",
            "li",
            "strong",
            "em",
            "span",
            "h3",
            "h4",
            "h5",
            "hr",
            "blockquote",
            "a",
            "div",
            "table",
            "thead",
            "tbody",
            "tr",
            "th",
            "td",
        ];
        for text in [
            "<iframe src=x>",
            "```\n</code></pre><script>",
            "**<b>**",
            "*<i>*",
            "`</code>`",
            "@<script>",
            "\u{0}\u{202e} text",
            "<!-- x -->",
            "<svg onload=alert(1)>",
            "*a\n\nb*",
            "**",
            "*",
            "`",
            "@",
            "- ",
            "[<b>](https://x.y/<b>)",
            "| <i> | `</td>` |\n|---|---|\n| <script> | [x](javascript:1) |",
            "> <iframe>\n> > <img src=x>",
            "# <svg>\n---\n## <style>",
        ] {
            let out = html(text);
            for tag in out.split('<').skip(1) {
                let name = tag
                    .trim_start_matches('/')
                    .split(['>', ' '])
                    .next()
                    .unwrap();
                assert!(allowed.contains(&name), "{text:?}: {out}");
            }
        }
    }

    /// Random notes, made of the pieces the renderers look for, come out the same here and in
    /// relevo web, whose renderer node runs (tests/web/parity.js). Skipped, and said so, where
    /// node is not installed. `RELEVO_PARITY_NOTES` asks for more notes than 20,000, and
    /// `RELEVO_PARITY_SEED` for the notes of a run that failed.
    #[test]
    fn renders_every_note_as_relevo_web_does() {
        const PIECES: &[&str] = &[
            "\n",
            "\n",
            "\n",
            "\n\n",
            "\r\n",
            "\r",
            "# ",
            "## ",
            "### ",
            "#### ",
            "#",
            " #",
            "| ",
            " | ",
            "|",
            "|",
            "|---|",
            "---",
            "|:-:|",
            ":--",
            "--:",
            "-",
            "- ",
            "* ",
            "*",
            "**",
            "_",
            "___",
            "* * *",
            "`",
            "``",
            "```",
            "~~~",
            "\n```\n",
            "> ",
            ">",
            ">>",
            "> > ",
            "[",
            "]",
            "(",
            ")",
            "](",
            "[a](",
            "[a](https://x.y/a?b=1&c=<d>\")",
            "[**b** @ana](mailto:a@b.c)",
            "https://",
            "http://x",
            "mailto:",
            "HTTPS://X",
            "javascript:alert(1)",
            "@ana",
            "@ana/x",
            " ",
            "  ",
            "    ",
            "\t",
            "a",
            "word",
            "<b>",
            "&",
            "\"",
            "'",
            "\\",
            "\\|",
            "•",
            "é",
            "😀",
            "\u{2028}",
            "\u{a0}",
            "\u{feff}",
        ];
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/web/parity.js");
        let count: usize = std::env::var("RELEVO_PARITY_NOTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20_000);
        let first = std::env::var("RELEVO_PARITY_SEED")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos() as u64 | 1);
        let mut seed = first;
        let mut rand = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize
        };
        let notes: Vec<String> = (0..count)
            .map(|_| {
                (0..rand() % 40)
                    .map(|_| PIECES[rand() % PIECES.len()])
                    .collect()
            })
            .collect();
        let file = std::env::temp_dir().join(crate::db::random_id("relevo-parity-"));
        std::fs::write(&file, serde_json::to_string(&notes).unwrap()).unwrap();
        let out = std::process::Command::new("node")
            .arg(script)
            .arg(&file)
            .output();
        std::fs::remove_file(&file).unwrap();
        let out = match out {
            Err(e) => {
                return eprintln!("node is not installed ({e}): the renderers were not compared");
            }
            Ok(out) => out,
        };
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let web: Vec<String> = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(web.len(), notes.len());
        for (note, web) in notes.iter().zip(web) {
            assert_eq!(html(note), web, "{note:?} (RELEVO_PARITY_SEED={first})");
        }
    }
}
