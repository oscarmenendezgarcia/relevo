//! The filter of secrets (docs/protocol.md, "Secrets"): `send` refuses a note that looks like it
//! carries a token, a key or a password (`SECRET_DETECTED`), before anything is written, so it
//! is never stored, delivered or shown on a thread's page. Refused, not masked: a masked note
//! would reach its readers changed without its writer knowing, maybe with half the secret left.
//!
//! It compares prefixes, characters and lengths by hand. What it finds is named by its kind and
//! line only: the secret itself is never answered or logged. Placeholders (`ghp_xxxx…`,
//! `<token>`, `${{ secrets.X }}`, `****`, `changeme`, `…EXAMPLE`) are no secrets.

/// What a note seems to carry, and on which line (from 1).
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: &'static str,
    pub line: usize,
}

/// A token known by how it starts: its prefix, the characters of what follows, how many at least
/// (and at most), and how many of upper case, lower case and digits must be among them.
struct Prefixed {
    prefix: &'static str,
    body: fn(char) -> bool,
    min: usize,
    max: usize,
    classes: usize,
    kind: &'static str,
}

const OPENAI_ANTHROPIC: &str = "OpenAI or Anthropic key";
const GITHUB: &str = "GitHub token";

const PREFIXED: &[Prefixed] = &[
    // `sk-`, `sk-proj-`, `sk-ant-api03-`: all three kinds of character, so that a long
    // kebab-case name (`sk-learn-…`) is none.
    prefixed("sk-", url_safe, 20, usize::MAX, 3, OPENAI_ANTHROPIC),
    prefixed("ghp_", alnum, 36, 36, 2, GITHUB),
    prefixed("gho_", alnum, 36, 36, 2, GITHUB),
    prefixed("ghu_", alnum, 36, 36, 2, GITHUB),
    prefixed("ghs_", alnum, 36, 36, 2, GITHUB),
    prefixed("ghr_", alnum, 36, 36, 2, GITHUB),
    prefixed("github_pat_", word, 22, usize::MAX, 2, GITHUB),
    prefixed("xoxa-", slack, 10, usize::MAX, 2, "Slack token"),
    prefixed("xoxb-", slack, 10, usize::MAX, 2, "Slack token"),
    prefixed("xoxp-", slack, 10, usize::MAX, 2, "Slack token"),
    prefixed("xoxr-", slack, 10, usize::MAX, 2, "Slack token"),
    prefixed("AKIA", upper_digit, 16, 16, 2, "AWS access key"),
    prefixed("ASIA", upper_digit, 16, 16, 2, "AWS access key"),
    prefixed("AIza", url_safe, 35, 35, 2, "Google API key"),
    prefixed("rlv_", url_safe, 40, usize::MAX, 2, "Relevo token"),
];

const fn prefixed(
    prefix: &'static str,
    body: fn(char) -> bool,
    min: usize,
    max: usize,
    classes: usize,
    kind: &'static str,
) -> Prefixed {
    Prefixed {
        prefix,
        body,
        min,
        max,
        classes,
        kind,
    }
}

fn alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn url_safe(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn slack(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-'
}

fn upper_digit(c: char) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

fn base64(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '='
}

/// How many of upper case, lower case and digits `s` has.
fn classes(s: &str) -> usize {
    [
        s.chars().any(|c| c.is_ascii_uppercase()),
        s.chars().any(|c| c.is_ascii_lowercase()),
        s.chars().any(|c| c.is_ascii_digit()),
    ]
    .into_iter()
    .filter(|&has| has)
    .count()
}

/// Whether `s` says it stands for a secret rather than being one.
fn placeholder(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    [
        "xxxx",
        "****",
        "example",
        "changeme",
        "placeholder",
        "redacted",
        "dummy",
    ]
    .iter()
    .any(|p| s.contains(p))
}

/// The first secret `text` seems to carry, if any.
pub fn find(text: &str) -> Option<Found> {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        let kind = token(line)
            .or_else(|| jwt(line))
            .or_else(|| private_key(line, &lines[i + 1..]))
            .or_else(|| assignment(line));
        if let Some(kind) = kind {
            return Some(Found { kind, line: i + 1 });
        }
    }
    None
}

/// Whether a token may start at byte `at` of `line`: at its start, or after a character that
/// could not be part of it.
fn starts_word(line: &str, at: usize) -> bool {
    line[..at]
        .chars()
        .next_back()
        .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
}

/// A known token on `line`.
fn token(line: &str) -> Option<&'static str> {
    for p in PREFIXED {
        for (at, _) in line.match_indices(p.prefix) {
            if !starts_word(line, at) {
                continue;
            }
            let rest = &line[at + p.prefix.len()..];
            let len = rest.chars().take_while(|&c| (p.body)(c)).count();
            let body = &rest[..len];
            if (p.min..=p.max).contains(&len) && classes(body) >= p.classes && !placeholder(body) {
                return Some(p.kind);
            }
        }
    }
    None
}

/// A JSON Web Token on `line`: `eyJ…` (a JSON header), a dot, `eyJ…` (a JSON payload), a dot,
/// a signature.
fn jwt(line: &str) -> Option<&'static str> {
    for (at, _) in line.match_indices("eyJ") {
        if !starts_word(line, at) {
            continue;
        }
        let mut parts = line[at..].splitn(3, '.');
        let (Some(header), Some(payload), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let signature: String = rest.chars().take_while(|&c| url_safe(c)).collect();
        if header.len() >= 10
            && header.chars().all(url_safe)
            && payload.starts_with("eyJ")
            && payload.len() >= 10
            && payload.chars().all(url_safe)
            && signature.len() >= 16
        {
            return Some("JWT");
        }
    }
    None
}

/// The first line of a PEM private key (`-----BEGIN … PRIVATE KEY-----`), followed, within
/// its next lines, by a line of its body: the line alone, as when talking about the format, is
/// none.
fn private_key(line: &str, after: &[&str]) -> Option<&'static str> {
    let line = line.trim();
    if !(line.starts_with("-----BEGIN ") && line.ends_with("PRIVATE KEY-----")) {
        return None;
    }
    let body = after.iter().take(4).any(|l| {
        let l = l.trim();
        l.len() >= 40 && l.chars().all(base64)
    });
    body.then_some("private key")
}

/// What a name says it holds: a password, a secret, a token or a key.
const SECRET_NAMES: [&str; 8] = [
    "PASSWORD",
    "PASSWD",
    "SECRET",
    "TOKEN",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "ACCESS_KEY",
];

/// Names that hold where a secret is or what it is called, not the secret.
const NOT_SECRET_NAMES: [&str; 7] = ["FILE", "PATH", "URL", "URI", "DIR", "NAME", "ENV"];

/// A line as an `.env`, a shell or a YAML file sets a secret (`GITHUB_TOKEN=…`, `export
/// DB_PASSWORD="…"`, `api_key: …`): a name that says it holds one, and a value of 16 characters
/// or more, without spaces, of at least two kinds of character and spread enough not to be a
/// word repeated. A value that names where to find it (`$VAR`, `${{ secrets.X }}`, `<token>`, a
/// path or an address) is none.
fn assignment(line: &str) -> Option<&'static str> {
    let line = line.trim_start_matches([' ', '\t', '-', '*', '•', '>', '`']);
    let line = line.strip_prefix("export ").unwrap_or(line);
    let end = line.find(['=', ':'])?;
    let name = line[..end].trim_end().trim_matches(['"', '\'']);
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    {
        return None;
    }
    let upper = name.to_ascii_uppercase().replace(['-', '.'], "_");
    if !SECRET_NAMES.iter().any(|n| upper.contains(n))
        || NOT_SECRET_NAMES.iter().any(|n| upper.contains(n))
    {
        return None;
    }
    let value = line[end + 1..]
        .trim()
        .trim_end_matches([',', ';', '`'])
        .trim_matches(['"', '\'']);
    let secret = value.chars().count() >= 16
        && !value.contains(char::is_whitespace)
        && !value.starts_with(['$', '<', '/', '~', '.', '{', '['])
        && !value.contains("://")
        && !placeholder(value)
        && classes(value) >= 2
        && entropy(value) >= 3.0;
    secret.then_some("password or key")
}

/// Shannon entropy of `s`, in bits per character.
fn entropy(s: &str) -> f64 {
    let mut counts = std::collections::HashMap::new();
    for c in s.chars() {
        *counts.entry(c).or_insert(0usize) += 1;
    }
    let n = s.chars().count() as f64;
    counts
        .values()
        .map(|&k| {
            let p = k as f64 / n;
            -p * p.log2()
        })
        .sum()
}
