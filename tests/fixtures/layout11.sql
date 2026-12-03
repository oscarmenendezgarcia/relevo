PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE people (
    id         INTEGER PRIMARY KEY,
    handle     TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    about      TEXT NOT NULL DEFAULT '',
    active     INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL
);
INSERT INTO people VALUES(1,'relevo','Relevo','the release notes of each version',0,1796225102);
INSERT INTO people VALUES(2,'ana','Ana','payments backend',1,1796225102);
INSERT INTO people VALUES(3,'bob','Bob','infrastructure',1,1796225102);
INSERT INTO people VALUES(4,'carl','Carl','billing',1,1796225102);
CREATE TABLE tokens (
    id         TEXT PRIMARY KEY,
    person_id  INTEGER NOT NULL REFERENCES people(id),
    label      TEXT NOT NULL,
    hash       TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    revoked_at INTEGER
);
INSERT INTO tokens VALUES('t_got2ii755eph',1,'release notes','system:t_got2ii755eph',1796225102,1796225102);
INSERT INTO tokens VALUES('t_2hfpym4hmoiz',2,'ana''s laptop','5ab11a24cadd097cf18bd3c8b5ef4a9bad96551cff9c04c9ffb9fe69199b663d',1796225102,NULL);
INSERT INTO tokens VALUES('t_kjj7bzxw7etv',3,'bob''s desktop','4d8b98d81012d4c2f95a29afce91161f11d3fabb39c61f8ceb5e7b4f94a191a8',1796225102,NULL);
INSERT INTO tokens VALUES('t_gky3r52nndwp',4,'carl''s server','3c748b8eec14280e8a417326c6455d47536bc6562ea58cbc143dabf7b849ccc1',1796225102,NULL);
CREATE TABLE threads (
    id         TEXT PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('direct', 'team', 'global')),
    title      TEXT NOT NULL,
    opener_id  INTEGER NOT NULL REFERENCES people(id),
    status     TEXT NOT NULL CHECK (status IN ('open', 'closed')),
    created_at INTEGER NOT NULL
);
INSERT INTO threads VALUES('r_qqjlu7mahgjk','direct',X'01ad4cee93162279cb2d3e6788379142839bf367914472866bc1ec6f450233b63e131a87eb8c260a11cba164397935742199d69106580b43ced54bdf317207c309d5bb311ce0',2,'open',1796225102);
INSERT INTO threads VALUES('r_l2nbzfdf26ga','team',X'014a10cb40614ccf50cdf15f171765df7cccc6b35a096a07923ddb8015ba880ac4d941ad0dbb98ebd1c5dcadb82cd5e7d4e325a2b778b2f94265ed6e7bc1a5730db8c50f',2,'open',1796225102);
INSERT INTO threads VALUES('r_syflryfmskch','global',X'01b7ebf0f1d27c55882b0d419dd2cd4c28b64774157c1009cfe65b94097149a4983fe1a01de6857f2d294a92c972fbe38f1f75cada8e84acf0baad8853f25abd',4,'open',1796225102);
CREATE TABLE sessions (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    token_id        TEXT NOT NULL REFERENCES tokens(id),
    client_id       TEXT NOT NULL,
    person_id       INTEGER NOT NULL REFERENCES people(id),
    context         TEXT,
    last_seen       INTEGER NOT NULL,
    claims          INTEGER NOT NULL DEFAULT 0,
    client          TEXT,
    client_inferred INTEGER NOT NULL DEFAULT 0,
    agent           TEXT,
    UNIQUE (token_id, client_id)
);
INSERT INTO sessions VALUES(1,'t_2hfpym4hmoiz','ana-cc-0001',2,'pagos-api',1796225102,0,'mcp/0.9.0',0,'Claude Code');
INSERT INTO sessions VALUES(2,'t_kjj7bzxw7etv','bob-term-01',3,'pagos-api',1796225102,1,'mcp/0.9.0',0,'pi');
INSERT INTO sessions VALUES(3,'t_gky3r52nndwp','carl-hermes1',4,NULL,1796225102,0,'mcp/0.9.0',0,'Hermes');
CREATE TABLE participants (
    thread_id         TEXT NOT NULL REFERENCES threads(id),
    person_id         INTEGER NOT NULL REFERENCES people(id),
    context           TEXT,
    claimed_by        INTEGER REFERENCES sessions(id),
    claimed_context   TEXT,
    claimed_at        INTEGER,
    delivered_seq     INTEGER,
    delivered_at      INTEGER,
    delivered_label   TEXT,
    delivered_context TEXT,
    last_seq          INTEGER NOT NULL DEFAULT 0,
    last_other_seq    INTEGER NOT NULL DEFAULT 0,
    has_new           INTEGER NOT NULL DEFAULT 0,
    waiting           INTEGER NOT NULL DEFAULT 0,
    inbox             INTEGER NOT NULL DEFAULT 0,
    resolved          INTEGER NOT NULL DEFAULT 0,
    handled_seq       INTEGER,
    handled_at        INTEGER,
    handled_label     TEXT,
    handled_context   TEXT,
    fresh             INTEGER NOT NULL DEFAULT 0,
    named_seq         INTEGER,
    PRIMARY KEY (thread_id, person_id)
);
INSERT INTO participants VALUES('r_qqjlu7mahgjk',2,NULL,NULL,NULL,NULL,1,NULL,NULL,NULL,2,2,1,1,1,0,1,NULL,NULL,NULL,0,0);
INSERT INTO participants VALUES('r_qqjlu7mahgjk',3,NULL,2,'pagos-api',1796225102,2,1796225102,'pi','pagos-api',2,1,0,0,0,0,2,1796225102,'pi','pagos-api',0,0);
INSERT INTO participants VALUES('r_l2nbzfdf26ga',2,NULL,NULL,NULL,NULL,3,NULL,NULL,NULL,3,0,0,0,0,0,3,NULL,NULL,NULL,0,NULL);
INSERT INTO participants VALUES('r_l2nbzfdf26ga',3,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,3,3,1,0,1,0,NULL,NULL,NULL,NULL,0,NULL);
INSERT INTO participants VALUES('r_l2nbzfdf26ga',4,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,3,3,1,0,1,0,NULL,NULL,NULL,NULL,0,NULL);
INSERT INTO participants VALUES('r_syflryfmskch',4,NULL,NULL,NULL,NULL,4,NULL,NULL,NULL,4,0,0,0,0,0,4,NULL,NULL,NULL,0,NULL);
INSERT INTO participants VALUES('r_syflryfmskch',2,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,4,4,1,0,1,0,NULL,NULL,NULL,NULL,0,NULL);
INSERT INTO participants VALUES('r_syflryfmskch',3,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,4,4,1,0,1,0,NULL,NULL,NULL,NULL,0,NULL);
CREATE TABLE session_threads (
    session_id    INTEGER NOT NULL REFERENCES sessions(id),
    thread_id     TEXT NOT NULL REFERENCES threads(id),
    person_id     INTEGER NOT NULL REFERENCES people(id),
    delivered_seq INTEGER NOT NULL,
    has_new       INTEGER NOT NULL DEFAULT 0,
    waiting       INTEGER NOT NULL DEFAULT 0,
    last_seq      INTEGER NOT NULL DEFAULT 0,
    claimed_by    INTEGER,
    context       TEXT,
    person_inbox  INTEGER NOT NULL DEFAULT 0,
    resolved      INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (session_id, thread_id)
);
CREATE TABLE notes (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    id         TEXT NOT NULL UNIQUE,
    thread_id  TEXT NOT NULL REFERENCES threads(id),
    author_id  INTEGER NOT NULL REFERENCES people(id),
    token_id   TEXT NOT NULL REFERENCES tokens(id),
    via        TEXT NOT NULL,
    text       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
INSERT INTO notes VALUES(1,'n_xbe5ghdsuemy','r_qqjlu7mahgjk',2,'t_2hfpym4hmoiz','Claude Code',X'01c51d30304fed322741ea542df3f8dc53a8864f00b7e71bdb8f90761ce7d27ccd3e8d60e4420efe02be7f48e98ff61f0289555421a99a73dc98fcd0215747e0d3397ae56485',1796225102);
INSERT INTO notes VALUES(2,'n_4gprvxanuoy3','r_qqjlu7mahgjk',3,'t_kjj7bzxw7etv','pi',X'01e39221e42e1f8b64ee30f27c997441719bd6b9a37ea4d4d5304390eef84b95d56483b7424501d06a4d0e17e2e50deef72f0774d92c22',1796225102);
INSERT INTO notes VALUES(3,'n_gw725tv5qw4j','r_l2nbzfdf26ga',2,'t_2hfpym4hmoiz','Claude Code',X'01316c6d7de70d825b826bbbf96f668821f3cb56f11f92033afc7b55709e8105beb744d7deb3413ed2bff2c0e2e95eb7fbcc15bd444331c39c7b73e1229a87b4af2d216c',1796225102);
INSERT INTO notes VALUES(4,'n_whudmazeaze5','r_syflryfmskch',4,'t_gky3r52nndwp','Hermes',X'01d648c971ed7c6e9434eccb0d55b198d9bc3e127a5ae739a89b60bb5e561bf62d4945fb0eb66061f0806f124ada9b400807af42804b84e278fc391be7f08830',1796225102);
CREATE TABLE send_keys (
    person_id  INTEGER NOT NULL REFERENCES people(id),
    key        TEXT NOT NULL,
    thread_id  TEXT NOT NULL,
    note_id    TEXT,
    status     TEXT NOT NULL,
    claimed_by INTEGER,
    created_at INTEGER NOT NULL,
    result     TEXT,
    PRIMARY KEY (person_id, key)
);
INSERT INTO send_keys VALUES(2,'k-direct','r_qqjlu7mahgjk','n_xbe5ghdsuemy','open',NULL,1796225102,'{"kind":"direct","to":{"people":["bob"],"teams":[]},"added":[],"reached":1}');
CREATE TABLE teams (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL UNIQUE,
    title      TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
INSERT INTO teams VALUES(1,'backend','Backend',1796225102);
CREATE TABLE team_members (
    team_id   INTEGER NOT NULL REFERENCES teams(id),
    person_id INTEGER NOT NULL REFERENCES people(id),
    PRIMARY KEY (team_id, person_id)
);
INSERT INTO team_members VALUES(1,3);
INSERT INTO team_members VALUES(1,4);
CREATE TABLE thread_teams (
    thread_id TEXT NOT NULL REFERENCES threads(id),
    name      TEXT NOT NULL,
    PRIMARY KEY (thread_id, name)
);
INSERT INTO thread_teams VALUES('r_l2nbzfdf26ga','backend');
CREATE TABLE note_contexts (
    seq     INTEGER PRIMARY KEY REFERENCES notes(seq),
    context TEXT NOT NULL
);
INSERT INTO note_contexts VALUES(1,'pagos-api');
INSERT INTO note_contexts VALUES(2,'pagos-api');
INSERT INTO note_contexts VALUES(3,'pagos-api');
CREATE TABLE thread_closes (
    thread_id TEXT PRIMARY KEY REFERENCES threads(id),
    person_id INTEGER NOT NULL REFERENCES people(id),
    closed_at INTEGER NOT NULL
);
CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
INSERT INTO meta VALUES('system_person','1');
INSERT INTO meta VALUES('key_check',X'0136dc5141328a586ec929631b19e5a27f4728ca397eec30e5ba6621c5d1ceba077b831cae325bf1da37b9090ebfc220');
INSERT INTO meta VALUES('public_url','http://127.0.0.1:35976');
CREATE TABLE invites (
    hash       TEXT PRIMARY KEY,
    person_id  INTEGER NOT NULL REFERENCES people(id),
    url        TEXT NOT NULL,
    pin         TEXT,
    fingerprint TEXT,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    used_at    INTEGER
);
CREATE TABLE bots (
    person_id INTEGER PRIMARY KEY REFERENCES people(id)
);
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence VALUES('sessions',8);
INSERT INTO sqlite_sequence VALUES('notes',4);
CREATE INDEX sessions_by_person ON sessions(person_id, last_seen);
CREATE INDEX sessions_by_last_seen ON sessions(last_seen);
CREATE INDEX sessions_claiming ON sessions(last_seen) WHERE claims = 1;
CREATE INDEX threads_by_opener ON threads(opener_id, kind, created_at);
CREATE INDEX session_threads_by_thread ON session_threads(thread_id);
CREATE INDEX session_threads_by_claim
    ON session_threads(claimed_by) WHERE claimed_by IS NOT NULL;
CREATE INDEX participants_by_person ON participants(person_id);
CREATE INDEX participants_fresh ON participants(person_id) WHERE fresh = 1;
CREATE INDEX participants_by_claim
    ON participants(claimed_by) WHERE claimed_by IS NOT NULL;
CREATE INDEX participants_inbox
    ON participants(person_id, has_new, waiting, last_seq) WHERE inbox = 1;
CREATE INDEX participants_inbox_claim
    ON participants(person_id, claimed_by, has_new, waiting, last_seq) WHERE inbox = 1;
CREATE INDEX participants_inbox_context
    ON participants(person_id, claimed_by, context, has_new, waiting, last_seq) WHERE inbox = 1;
CREATE INDEX session_new
    ON session_threads(session_id, waiting, last_seq) WHERE has_new = 1;
CREATE INDEX session_new_claim
    ON session_threads(session_id, claimed_by, waiting, last_seq) WHERE has_new = 1;
CREATE INDEX session_new_context
    ON session_threads(session_id, claimed_by, context, waiting, last_seq) WHERE has_new = 1;
CREATE INDEX session_count
    ON session_threads(session_id, claimed_by, context)
    WHERE has_new = 1 AND person_inbox = 0;
CREATE INDEX notes_by_thread ON notes(thread_id, seq);
CREATE INDEX notes_by_author ON notes(author_id, created_at);
CREATE INDEX send_keys_by_time ON send_keys(created_at);
CREATE INDEX team_members_by_person ON team_members(person_id);
CREATE INDEX participants_timeline ON participants(person_id, last_seq);
CREATE INDEX participants_handled ON participants(person_id, handled_at);
CREATE INDEX notes_by_thread_author ON notes(thread_id, author_id);
CREATE INDEX invites_by_person ON invites(person_id);
COMMIT;
PRAGMA user_version=11;
