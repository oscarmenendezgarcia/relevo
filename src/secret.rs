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
    prefixed("sk_live_", alnum, 20, usize::MAX, 2, "Stripe key"),
    prefixed("sk_test_", alnum, 20, usize::MAX, 2, "Stripe key"),
    prefixed("rk_live_", alnum, 20, usize::MAX, 2, "Stripe key"),
    prefixed("rk_test_", alnum, 20, usize::MAX, 2, "Stripe key"),
    prefixed("glpat-", url_safe, 20, usize::MAX, 2, "GitLab token"),
    prefixed("npm_", alnum, 36, 36, 2, "npm token"),
    prefixed("hf_", alnum, 30, usize::MAX, 2, "Hugging Face token"),
    prefixed(
        "hooks.slack.com/services/",
        slack_hook,
        30,
        usize::MAX,
        2,
        "Slack webhook",
    ),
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

fn slack_hook(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '/'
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

/// A PEM private key: a line `-----BEGIN … PRIVATE KEY-----` followed, within its next lines,
/// by a line of its body (the line alone, as when talking about the format, is none); or all on
/// one line with `\n` written out, as in a JSON string (a Google service account's file).
fn private_key(line: &str, after: &[&str]) -> Option<&'static str> {
    const MARK: &str = "PRIVATE KEY-----";
    let begin = line.find("-----BEGIN ")?;
    let end = line[begin..].find(MARK)? + begin + MARK.len();
    let body = |s: &str| s.chars().take_while(|&c| base64(c)).count() >= 40;
    let found = match line[end..].strip_prefix("\\n") {
        Some(rest) => body(rest),
        None => {
            line[end..].trim().is_empty()
                && after.iter().take(4).any(|l| {
                    let l = l.trim().trim_start_matches(['>', ' ']);
                    body(l) && l.chars().all(base64)
                })
        }
    };
    found.then_some("private key")
}

/// How a name that holds a secret ends, once in upper case and without `_`, `-` and `.`
/// (`DB_PASSWORD`, `githubToken`, `AWS_SECRET_ACCESS_KEY`, `client-secret`).
const SECRET_NAMES: [&str; 8] = [
    "PASSWORD",
    "PASSWD",
    "SECRET",
    "TOKEN",
    "APIKEY",
    "PRIVATEKEY",
    "ACCESSKEY",
    "SECRETKEY",
];

/// The characters of a secret's value: letters, digits and a few symbols. Code that reads one
/// from elsewhere (`process.env.X`, `config("X")`, `Option<Secret>`) has others.
fn value_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "+/=_-!@#%^&*~".contains(c)
}

/// A line as an `.env`, a shell or a YAML file sets a secret (`GITHUB_TOKEN=…`, `export
/// DB_PASSWORD="…"`, `api_key: …`): a name that ends as one that holds a secret, and a value of
/// 16 characters or more, of a secret's characters only, with two or more of upper case, lower
/// case and digits. A value that names where to find it (`$VAR`, `${{ secrets.X }}`, `<token>`,
/// `process.env.X`, a path or an address) is none.
fn assignment(line: &str) -> Option<&'static str> {
    let line = line.trim_start_matches([' ', '\t', '-', '*', '•', '>', '`']);
    let line = line.strip_prefix("export ").unwrap_or(line);
    let end = line.find(['=', ':'])?;
    let name = line[..end].trim_end().trim_matches(['"', '\'']);
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    {
        return None;
    }
    let name = name.to_ascii_uppercase().replace(['_', '-', '.'], "");
    if !SECRET_NAMES.iter().any(|n| name.ends_with(n)) {
        return None;
    }
    let value = line[end + 1..]
        .trim()
        .trim_end_matches([',', ';', '`'])
        .trim_matches(['"', '\'']);
    let secret = value.len() >= 16
        && value.chars().all(value_char)
        && !value.starts_with(['/', '~'])
        && !placeholder(value)
        && classes(value) >= 2;
    secret.then_some("password or key")
}
