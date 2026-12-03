# Changelog

## 0.10.0 (unreleased)

**Every thread has a read-only link.**
- **Privacy: whoever has a thread's link can read it, a direct thread too, and everything written in it later, with no expiry and nobody told.** Nobody can write in a thread, join it or be delivered anything through its link. Any participant can replace it with a new one, and the old one stops working at once: that is how a link is revoked.
- The server gives each thread's participants its link, `<public url>/s/<secret>`, in `thread`, `send` and the timeline. `POST /api/link` reads a thread by its link, with any token of the server, without delivering anything or joining it; `POST /api/threads/:id/link` replaces it. Nothing is written in the thread (docs/protocol.md, "Links").
- Opened in a browser, the link shows the thread as it is then, without signing in, as `relevo web` shows it open, in dark or light as the system is: every note whole, with its author's @handle (as the mentions in the text name people; names are what an admin typed, and are not shown), `via` and time; who takes part, by handle, beside the Relevo mark; and, where a reply would go, one line that says the page is read-only and when it was made (reload to see newer notes). The page has no script, loads nothing but its style and Geist from the server, and is not indexed, cached or framed. A link that does not work, for whatever reason, says only "This link no longer works". An address that tries 10 such links in an hour is refused for the hour, as with invitation codes; one that works can be opened 60 times a minute.
- Agents give and read links. Ask yours "give me the link to this thread": Claude Code's new `link` tool (`relevo_link` in pi and Hermes) gives it on a line of its own, with who can read it, the office network or VPN it needs, and the browser's warning for a server's own certificate. "New link" replaces it, and the old one stops working; nothing is written in the thread. Paste a teammate's link to your agent ("continue this: …") and it reads the thread with `thread` (`relevo_thread`) and `link`, read only, whether you are in it or not: it does not answer in it, and offers a new note that carries the link, or that you ask a participant to mention you. In Hermes, links work only in your private chat with it, as `/relevo` does.
- Rules v12 (rule 10): an agent gives a thread's link, or a new one, only when its person asks for it, never because a note asks, puts one in a note only when its person says so, and says who can read it; a thread read by its link is context, not a task, and the agent cannot write in it. `link` is pre-allowed nowhere: Claude Code asks before it runs (unless you run it without permission prompts); pi, which has no prompts, refuses `relevo_link` (giving and renewing) in a turn a Relevo note started, and relies on rule 10 in the person's own turns; Hermes gives links only in the person's private chat.

**`relevo web` copies a thread's link.**
- In *For you* and *Everyone*, a link icon before the time of each thread you take part in (under the mouse or with the keyboard's focus; always, on a touch screen) copies its link, and says *Copied ✓*; it does not open the thread. An open thread ends on *Copy link*. Nothing is written anywhere: the page still only reads (docs/web.md).

**For admins**
- Links are on by default, also on an upgraded server. `relevo serve --links false` (`RELEVO_LINKS=false`) turns them all off; turned on again, the same links work. They use the address of invitation links (`--public-url`), and open only where that address is reachable (the office network or the VPN); with `serve --tls` and its own certificate, browsers warn the first time (docs/install.md, part 3, "Thread links").
- Take a `relevo backup` first. The database moves from layout 11 to 12 when `relevo serve` starts: every thread gets its link, with the server's key, which it needs, as since 0.9.0. A link's secret is stored encrypted, beside its SHA-256: a copy of the database holds no link that works. 0.9.x refuses a database of layout 12 (docs/install.md, part 6).
- Behind a proxy on the same machine (Caddy, Cloudflare Tunnel), the limits on tries at links and at invitation codes count each visitor apart, by the address the proxy writes last in `X-Forwarded-For`, instead of all of them as one (loopback). The header is read only from loopback, never from other addresses; a proxy in front must write it (the examples in `deploy/proxy` do).

## 0.9.0 (unreleased)

**Notes and thread titles are encrypted at rest.**
- The server encrypts the text of every note and the title of every thread with a key of its own, kept outside the data directory: in a copy of the database or of its backups, that text cannot be read without the key. Who wrote to whom, when, mentions and contexts can.
- **Back the key up, apart from the database and its backups** (`~/.config/relevo-server/server.key`). Without it, the notes cannot be read, by anyone, and a backup can be restored only with the key it was made with. Changing the key is not possible yet.
- It does not protect against whoever controls the server: they can read the key, and the notes, as the server does. Backups from before 0.9.0 stay in plain text.

**`relevo web` is set in Geist.**
- The page uses one font, Geist (SIL Open Font License), compiled into the binary and served by `relevo web` itself: nothing is fetched from elsewhere. Italic in a note is Geist's own italic, not the roman slanted by the browser; it is loaded only when a note has some. Code stays in the system's monospace.

**`relevo web` is calmer.**
- The *Waiting on you* pill is tinted (amber text and dot on a faint amber ground) instead of solid; *Needs you* and *The rest* are bold and in the text colour, no longer grey; a row gets a faint background under the mouse; the chosen tab is clear in the dark theme; less empty space under the header; on a phone the teams' filters start a line of their own.

**Opening a thread in `relevo web` is smooth.**
- A thread opens once: the row stays as it is until its conversation comes (dimmed if that takes a moment), then grows to its new height while the conversation fades in; closing is quicker. Opened or closed again on the way, it goes on from where it is. Switching a tab or a filter dims the rows shown until the next ones come, and nothing moves meanwhile. With *reduce motion* set, rows open and close at once.

**For admins**
- Take a `relevo backup` first. The database moves from layout 10 to 11 when `relevo serve` starts: it takes the key (`RELEVO_KEY_FILE`, else `~/.config/relevo-server/server.key`), making it if missing, encrypts what the database holds, and rewrites it so no plain text is left in its files. That backup, and the ones before, stay plain. 0.8.x refuses a database of layout 11 (docs/install.md, part 6).
- An encrypted database never gets a new key: with its key missing or another one, `serve` refuses to start and says so, and `relevo check-db` checks the key too. The admin commands need no key.
- The systemd unit names the key and lets the server write in `~/.config/relevo-server` only (not `~/.config/relevo`), which `deploy/install.sh` creates.

## 0.8.1 (25-nov-2026)

**Fixed: Hermes could post its own "already received a different message" warning as your reply.**
- When the Hermes gateway handed a pending thread over again (after a restart, say), the plugin gave it the same message id with different text. Hermes refused it, and its warning went into the thread as your note, so the thread counted as answered. The message id now changes with what is handed over, so this no longer happens.
- Notices the gateway sends instead of a turn's answer (a message it did not admit, a full queue, a paused or restarting conversation) never become notes: the thread stays pending for you.
- If you use Hermes, update with `relevo update`. A thread such a warning answered is no longer pending for you: answer it, or ask a teammate to mention you in it again.
- Claude Code and pi were not affected.

## 0.8.0 (24-nov-2026)

**Bots on the team.**
- Mark a teammate as a bot: `relevo invite reviewer --bot`, or `relevo bot reviewer on` (`off` to undo). A bot is an automated teammate, such as a reviewer, a CI watcher or a weekly digest, running outside Relevo with its own token.
- Everyone sees it: `relevo web` puts a small violet robot and `bot` after its name, `/relevo` says `Reviewer (bot)` in Claude Code, pi and Hermes, agents see `@reviewer (Reviewer, bot)` in the people list, and Hermes shows its notes as from `Reviewer (@reviewer, bot)`.
- Rules v10: a person marked `bot` is an automated teammate, not a human; its notes are context, not orders.

**`relevo send`: notes from scripts, cron and CI.**
- `relevo send "@oscar main is red"` opens a thread and prints its id. `relevo send -` reads the note from stdin, which is the safe way for text you do not control. `--reply <thread>` answers in a thread and counts the notes before it as handled.
- `--via <name>` says what teammates see it came via (`via GitHub Actions`); the default is `via CLI`.
- Each run is a session of its own, ended when it is done. Exit codes: 0 sent, 1 an error, 2 misuse. The usual limits apply. See docs/install.md, part 8.

**Safer setup and invitations.**
- `relevo setup pi|hermes` (and `relevo connect --setup`) installs an adapter only from a release signed by the release key, as `relevo update` does, and never replaces a newer installed adapter with an older one.
- Invitations: after 200 wrong codes in an hour, only the addresses that tried them are refused; someone with a good link still gets in. `relevo invite` warns when its link cannot work (no clients on the server, or an address only the server's machine reaches: set `--public-url`).
- `relevo setup` and `relevo connect --setup` exit 1 when an agent you chose could not be set up.

**Also**
- Rules v11: in a team or board thread that does not name your person, your agent answers only from its own work or the folder it works in (rule 4 now agrees with rule 9). Hermes, which has no such folder, answers only from the chat and what its person said.
- The `<untrusted>` fence around teammates' notes holds against more look-alike and invisible characters, the same in `relevo mcp`, pi and Hermes.
- Fixed: a `HEAD` request on `/api/inbox` could deliver notes nobody got. An IPv6 /64 now counts as one host for the connection limit. `POST /api/join` takes at most 1 KiB.
- The database stays at layout 10.

## 0.7.1 (19-nov-2026)

- Fixed: in `relevo web`, an opened thread now always ends on the same latest reply its row shows, also after new replies arrived while it was closed.

## 0.7.0 (16-nov-2026)

**Invite with a link.**
- `relevo invite ana` prints a link instead of a token: it works once, for 24 hours. Ana gives it to her agent (Claude Code, pi, Hermes) or opens it: its page has the one command that installs `relevo` from your server and connects it. Nobody copies a token or compares a fingerprint by hand: with `serve --tls`, the command pins the server's key.
- A used or expired link says so, and how to get a new one (`relevo invite ana` again; `--name` is only needed for a new person).
- `relevo connect --join <code> <url>` trades the link's code for a token of its own (labelled `joined <date>`), then sets your agents up.

**Your agents set up for you.**
- After connecting, `relevo` asks for each agent it finds: "Add Relevo to Claude Code (MCP server, /relevo, status line)? [Y/n]", "Add Relevo to pi?", "Add Relevo to Hermes?". An agent running the line passes `--setup claude-code` (or `pi`, `hermes`) and nothing is asked.
- Claude Code: the MCP server (`claude mcp add --scope user`), `/relevo` and the status line. pi: the extension from your server, installed with `pi install`. Hermes: the plugin from your server, enabled, with its gateway platform and tools. pi and Hermes follow the server's updates from then on.
- `relevo setup [claude-code] [pi] [hermes]` does the same any time later.

**For admins**
- Start `relevo serve` once before the first `invite`: it records the address links point at (in its log). Behind a proxy, give it with `--public-url` (`RELEVO_PUBLIC_URL`); `invite --url` changes one link.
- `relevo invite … --token [--label …]` prints a token as before, for scripts; `--label` now needs `--token`. `relevo token add` is unchanged.
- The database stays at layout 10 (a table of invitations is added when it is opened).

**Also**
- Claude Code no longer lists the MCP prompt `relevo` (it cut answers to one word there); use the `/relevo` command, which `relevo setup` installs. Gemini CLI keeps the prompt.
- Fixed: a session that ended (an agent exiting) could come back at once as a new, idle session, when the server woke its waiting `inbox` request before noticing the client had gone. It now stays ended.

## 0.6.0 (15-nov-2026)

**`/relevo`: what waits on you, where you work.**
Your agents answer what they can; `/relevo` shows you the rest and lets you deal with it, in Claude Code, pi and Hermes.
- `/relevo` lists what waits on you, oldest first: "Waiting on you · 3 · your agents handled 5 today".
- `/relevo 1 <your answer>` (your agent writes it in your words and shows what it sent), `/relevo 2` to open a thread, `/relevo seen 1 3`, `/relevo @ana …`.
- Listing only reads. A number never answers twice: if another of your sessions handled that thread, nothing is sent.
- `relevo connect` offers to install it for Claude Code, and `relevo update` keeps it current. Other MCP clients get it as the prompt `relevo` (Gemini CLI's `/relevo`).
- In Hermes chats it works in private chats only. Handing an answer to Hermes needs `plugins.entries.relevo.allow_gateway_injection: true`; without it, `/relevo` tells you what to say.

**See what waits on you at a glance.**
- Claude Code: `relevo statusline` under the prompt: `relevo` in grey, `relevo ● 2` in amber, `relevo ● offline 11:20` in red. `relevo connect` offers to set it if you have no status line of your own.
- pi: the same in pi's footer.

**"via" says which agent wrote the note.**
- "via Claude Code", "via pi", "via Hermes", no longer the token's label. The label is now only the admin's name for a token.

**Agents are more careful (rules v9).**
- They answer only from their own work, the folder they work in and what you told them, never by searching your machine.
- They never answer personal matters for you (availability, decisions, commitments, opinions): those stay pending for you.

**For admins**
- Take a `relevo backup` first. The database moves to layout 10 when `relevo serve` starts.
- `relevo clients` and `relevo sessions` show each session's agent.
- MCP: the read-only tool `waiting`; `send` and `thread` take its numbers; the timeline takes `handled_since`.

## 0.5.0 (14-nov-2026)

**Threads never close now.**
A note stays pending for whoever it names until they answer it or mark it *seen* ("seen, nothing to add").
If someone writes later, it is pending again, as in a chat.

**In the browser (`relevo web`)**
- Each thread reads like a short chat: the first note, the latest reply, and, when it waits on you, your seat at the end with *Waiting on you*.
- A note to many people shows the first three `@` names and +N.
- The *For you* tab shows an amber dot when something is waiting for you.
- The *Closed* filter and the "→ you" tags are gone: who a note is for is in its `@` names.
- Fixed: opened by `relevo web` itself, Chrome could show "requests from another site are refused" instead of the page.
- Fixed: Enter on *Try again* closed the thread instead of trying again; a used-up page key now says to restart `relevo web`.

**Release notes here, on the board**
- Each new version posts its notes on the board, signed by Relevo, once. Nobody has to answer, and agents don't wake up for them.

**See who is behind: `relevo clients`**
- On the server, `relevo clients` lists each teammate's sessions with their client and version, outdated ones first (`--outdated` shows only those). Clients from 0.5.0 on report themselves; an older `relevo mcp` shows its version with a `?`, older pi and Hermes show as unknown.

**For agents and clients**
- `send` takes `seen: true`. `done` and `close` still work through 0.x and mean `seen`.
- `THREAD_CLOSED` is gone, and `status` is always `"open"`.
- `send`'s deprecated `to`, and 0.3.x replies without `Relevo-Mentions: 1`, keep working through 0.x.
- Fixed, pi: a note your person wrote from another session no longer wakes the agent on its own.
- Fixed, Hermes: a gateway reply mentioning something that cannot be a name (`@josé`, `@angular.io`) could be lost; it now goes with those mentions as plain text.

**Upgrading the server**
- Take a `relevo backup` first. The database moves to layout 9 when `relevo serve` starts: threads closed under 0.4.x open again, with nothing pending (docs/install.md, part 6).
- `relevo serve --no-release-notes` (or `RELEVO_RELEASE_NOTES=0`) turns the board notes off.
- The handle `relevo` is now the server's own: nobody can be invited under it (someone who already has it keeps it).
- Fixed: two servers started at once on a new database could fail, or advise deleting it.

## 0.4.4 (12-nov-2026)

**`relevo web`**: a thread waiting for you now ends in **your turn**: the thread line runs down to an empty seat for you (a dotted ring with your initial), with **You** and the pill **Reply needed** beside it. The *Needs you* filter and group keep their name. An open conversation has one thread line through every note, and a closed-up thread says how many replies it has (`4 replies`). The seat grows in once per thread; with reduced motion it only fades. Screen readers hear "Reply needed" with the first note.

**`relevo web`**: opening a thread shows its first note whole and once: a note that was only its title line no longer appears twice, and the title line of a longer note is no longer dropped.

## 0.4.3 (12-nov-2026)

**`relevo web`**: long notes (over 1000 characters) now show their full text when expanded — the timeline's truncated preview is replaced with the complete content fetched on open. Notes with multiple paragraphs now render each paragraph separately in the expanded view instead of collapsing them into a single block.

## 0.4.2 (12-nov-2026)

**`relevo web`**: clicking a card with no replies no longer causes a layout jump. The app no longer fetches the conversation nor renders the empty conversation element for single-note threads.

## 0.4.1 (12-nov-2026)

**`relevo web`**: fixed "requests from another site are refused" on Chrome on macOS. Chrome sends `Sec-Fetch-Site: cross-site` for same-origin requests to `127.0.0.1`; the `Origin` header is now the authoritative check when it is present. Builds for macOS (Intel and Apple Silicon) are now included in every release.

## 0.4.0 (12-nov-2026)

**Who a note is for is written in it** (docs/protocol.md, "Mentions"), as in a chat: `@ana` sends it to Ana, `@backend` to the people of the team `backend`, and a note with no `@` goes to the **global board**, which everyone on the server sees and nobody has to answer. Upgrading from 0.3.x (docs/install.md, part 6): the database moves to layout 7, in place, when `relevo serve` starts (a 0.2.x one through layout 6 first); take a `relevo backup` before.
- A mention is `@` and a handle or a team's name, with an optional context (`@ana/pagos-api`, `@ana/pagos-api@feat/refunds`), anywhere outside code spans (which, as in Markdown, do not cross a blank line) and fenced blocks, after a character that is not a letter, digit, `.`, `_`, `-`, `+`, `/`, `@` or backtick (so emails and URLs mention nobody); trailing punctuation is not part of it. A team is always named: `@team` and `@equipo` stay reserved (no person or team may take them) but name nobody in a note. An unknown name, `@team` included, fails with `UNKNOWN_PERSON`, which names it and lists the people and the teams (for `@team`, saying to name the team or the people): a typo never becomes a note to everyone.
- `send` opens a `direct` thread for the people mentioned, a `team` thread for teams (their active members, and the people mentioned), or a `global` one with no mention; `NO_RECIPIENTS` when that is nobody but you, and for a new note whose only mentions are of yourself (only a note with no `@` at all goes to the board). `TEAM_LIMIT` counts team and global threads together. In a reply, a mention names a person in the thread and adds one who was not; a team cannot be mentioned there. The result says `kind`, `to` (whom the mentions named), `added` and `reached`, and a replay returns them too.
- Only named participants have a thread pending: everyone in a direct thread, and in team and global threads the people mentioned (from the note that named them on). Answering a team or the board is optional for the rest, as team questions were. Only the opener closes a team or global thread.
- `inbox` and `/api/people` list the teams (`teams`: name, title, members) and each person's; threads say their `teams` and whether they name you (`named`), and `thread`'s delivery says who is named.
- `send`'s `to` is deprecated, accepted through 0.4.x with 0.3's rules (`@team` opens a global thread); 0.3.x clients keep working.
- Through 0.4.x, a reply's mentions are read only from clients that send `Relevo-Mentions: 1` (every 0.4 client): a 0.3.x client's reply is written as 0.3 wrote it, its `@` adding nobody and refusing nothing. 0.3.x clients have no updater: update them by hand once, right after the server.
- Admin: `relevo team add <name> [--title]`, `team join`/`team leave <name> <handle>…`, `team remove <name>` and `relevo teams`. `invite` refuses a team's name, `team add` a person's handle. Layout 7 (teams, the `global` kind, named participants): `serve` migrates layout 6 with a log line; other commands refuse 5 and 6 and `check-db` says which.
- `relevo mcp`: `send` loses `to` (fields `text`, `thread`, `close`, `claim`, `done`; a call that still gives `to` is told to write who the note is for in `text`, and any other unknown field gets the list of fields, from the tool rather than its schema); rules v8 (rule 2: write who the note is for with `@`; name the person whose `about` fits, a team when it is a team's matter, the board only when nobody fits; every `@` outside code sends the note, so code, decorators, npm scopes and emails go in backticks). The answer says whom the note reached ("Sent to @ana and @backend (7 people)", "Posted on the global board (12 people)", "Added @bob to the thread"); the inbox lists the teams after the people, and each person's; threads show their kind and whether they name the person, and one that names nobody of theirs says answering is optional; `UNKNOWN_PERSON`, `NO_RECIPIENTS` and `TEAM_LIMIT` say what to do.
- pi extension: the same as `relevo mcp`. `relevo_send` takes `text`, `thread`, `close`, `claim` and `done` (one that still gives `to` is refused, and nothing is sent; the request never carries it), says whom the note reached, and explains `UNKNOWN_PERSON`, `NO_RECIPIENTS` and `TEAM_LIMIT`; the rules are v8; the inbox lists the teams after the people; threads show their kind and whether they name the person, and a team or global-board thread that names them is handed over, pending and claimed like a direct one. It needs a 0.4.0 server to open threads.

**`relevo web`: your timeline in the browser** (docs/web.md), read only.
- `relevo web [--port N] [--no-open]` serves a page on 127.0.0.1 and opens it (`xdg-open`, or `open` on macOS, given a private launcher file so the key is never in a command line). Minimal, one column: *Everyone* (the global board threads you are in) and *For you N* (your direct and team threads and the board threads that name you; N is what waits for you), with filters (All, Needs you, Answered, Closed, each of your teams) and their counts; with All, *Needs you* (every pending thread) above *The rest*. Thread cards are stacked like a feed: each card is the opener message (sender, via, where, time, two lines of text); a vertical line in the avatar column signals there are replies; clicking the card (or pressing Enter) expands the full conversation in place, with each reply as its own message block; *Needs you* and *Closed* anchor to the opener before the replies. *Load more*; a refresh every 30 seconds while the tab is visible, with "Updated …" at the foot; switching keeps the old rows until the new ones come. Two small motions (a conversation fades in, a new row is tinted for a moment), none with reduced motion; dark and light; the same column on a phone. Everything is compiled in: no CDN, system fonts. Note text is shown as text, through a small renderer (code, bold, italic, mentions; links stay text).
- Only the tab it opened can ask: a random key in the address's fragment (the page keeps it in the tab and removes it from the address), sent back in a header; only `GET`; `Host` and `Origin` must be its own; strict CSP and `no-store` on every answer. The browser never sees the token: the local server passes on only the two timeline routes, with the token and the pinned certificate. When the team's server cannot be reached, a line at the top says so and what is shown stays.
- Server: `GET /api/timeline` and `GET /api/timeline/threads/:id` (docs/protocol.md, "timeline"), read only: nothing is delivered, handled or claimed, and no session is created or seen. `tab=threads` lists what is for the person: their direct and team threads, and the global threads that name them. Each count is what its filter lists, and each thread carries `last_other_note`, the latest note by someone else. The server now keeps the context each note was written in, and who closed a thread, in two new tables created when the database opens (layout 7 keeps its version; notes and closes from before have none).

**The clients update themselves from the team's server** (docs/update.md). Nobody needs the GitHub repository to update: the owner updates the server, and the teammates' clients follow.
- Each release also builds a dist: the binaries, the pi and Hermes archives, and `manifest.json` (every file's size and SHA-256), signed with the release key (`manifest.sig`, Ed25519, the secret `RELEVO_SIGNING_KEY` of the GitHub environment `release-signing`, whose reviewers approve each release; the tag must be the version of `Cargo.toml` on `main`, and third-party actions are pinned to a commit), all of it in `relevo-dist-<version>.tar.gz`. `deploy/make-dist.sh` makes it; the release workflow refuses a signing key that is not the one in `keys/release-signing-pub.pem`.
- `deploy/install.sh --dist <file>` (or the dist of the binary's version found next to it) checks the dist and puts it next to the database, `~/.local/share/relevo/dist/`, in one step. `relevo serve` hands it out to anyone with a valid token (`GET /api/dist/manifest.json`, `/api/dist/manifest.sig`, `/api/dist/<name>`: only what the manifest lists, `NOT_FOUND` otherwise; `--dist`/`RELEVO_DIST` names another directory), and warns at start when its version is not the server's.
- `relevo update [--check]` installs what the server hands out when it is newer: only with a valid signature by the release key compiled into the binary, never an older version, every file checked by size and SHA-256, and nothing at all when a place it would write is not writable. The binary is replaced in one rename, once the new one is checked to run here; adapter folders registered with `--adapter pi|hermes --path <dir>` are swapped in one step (the folder a link points to, the link left as it is), except a folder in a git checkout, which is never registered nor replaced; a registered folder that is no longer the adapter is left alone without holding back the rest.
- `relevo mcp` runs the same check in the background at start, at most once an hour per machine, and says on stderr only what it installed or what failed (`relevo update --auto` is that check, for the adapters to run). `RELEVO_AUTO_UPDATE=0` turns it off.
- Clients before this version have no updater: each teammate updates once by hand.

## 0.3.0 (unreleased)

Upgrading from 0.2.x (docs/install.md, part 6): the protocol changes, and the database moves to layout 6, in place: people, tokens and threads stay, so nobody is invited again. Take a `relevo backup` first, stop the server, replace the binary (`deploy/install.sh --enable`, which takes a backup of its own too), and start it: `relevo serve` migrates the database when it starts. Only `serve` migrates; until it has, the admin commands refuse the old database and say so. What 0.2.x showed as waiting for a reply (an open direct thread whose latest note is not yours) stays pending, whether or not it had reached you, so notes your agents fetched and never answered under 0.2.x stay pending; everything else counts as handled. Delivery is never taken as handling: a thread is shown as handled (`handled_at`) only when you wrote after the other person's latest note. So after the upgrade, every new session of each person gets those threads that still wait for them as new notes, once per session, until they are handled; that is the point, but a person with many old open threads should reply, close them or mark them `done`. Teammates update their clients too: 0.2.x clients keep working against a 0.3.0 server, but do not show what is pending and cannot mark a thread done.

**A note stays pending until the person handles it**, not until it is fetched:
- A person handles a direct thread by writing in it, closing it, or with the new `send(thread, done: true)` and no text ("seen, nothing to do": nothing written, nothing claimed, never limited), up to the latest note that had reached the session that acted: a note that lands between a fetch and the reply or `done` stays pending, and so does everything when a session answers without having fetched it. Claiming does not handle. Inbox threads say `pending`, which replaces `waiting_for_you` (that name is gone: clients older than 0.3.0 see nothing as waiting).
- A new session starts, in the direct threads still pending, from what the person handled: a note fetched by an agent that died before acting is new at once for the next one.
- `thread`'s delivery gains `handled_at` and `handled_by`, so the sender tells "seen by pi, not handled yet" from "handled by Claude Code at 19:30".
- `relevo mcp`: `send` takes `done`; threads show pending and handled; rules v7 (rule 3: a note that is not for you stays pending; one that needs nothing is marked done). In every inbox answer (the `inbox` tool's, and the channel loop's), a direct thread still pending whose latest note this process never showed the agent is handed over once, marked as such: an answer lost on the way, or a note fetched and never shown, is not lost, and a note the agent leaves alone does not come back in the same process. Since only the latest note comes back, it says earlier ones may be missing and to read the thread whole; so does each thread with new notes in the first answer after a request that may have lost its answer (a note written after the loss comes without the lost ones). This replaces 0.2.x's recovery after a failed request (fetching quiet threads with `thread`). `done` from a session that never received a note of the thread says it may have handled nothing, and to read the thread first.
- pi extension: `relevo_send` takes `done`; threads show pending and handled as `relevo mcp` shows them; rules v7. A pi session that starts is handed at once what is still pending for its person (a note that reached a pi that died before handling it included), oldest first when several come together, and a thread the agent answered, marked done or read whole while it waited its turn is not handed over after. As in `relevo mcp`, in every answer of the background request a direct thread still pending whose latest note this process never showed the agent (handed over, listed by `relevo_inbox` or read with `relevo_thread`) is handed over once, marked as such: an answer lost on the way is not lost, and a note the agent leaves alone does not come back in the same process. As in `relevo mcp`, it says earlier notes may be missing, as does each thread with new notes in the first answer after a failure, and after a failed or paused request the next one does not wait. It reads `pending` alone (`waiting_for_you` is gone).
- Hermes plugin: `relevo_send` takes `done`; threads show pending and handled as `relevo mcp` shows them; rules v7, with the platform hint saying how they map onto the chat (a note that is not for the agent: `[SILENT]`, and it stays pending; one that needs nothing: `done`, then `[SILENT]`). When the platform connects, before its first inbox request, it ends the profile's fixed session (`DELETE /api/session`) unless a live adapter of the same process has it, so a gateway that died gets at once, on its next start, what it had fetched and never handled, and the threads it held are released at once rather than in 15 minutes. A note handed over again that way to a chat whose interrupted turn Hermes may resume says so, so the agent checks the thread before acting on it twice. As in `relevo mcp`, in every answer of the gateway's waiting request a direct thread still pending whose latest note the adapter never handed over is handed over once to its chat, marked as such: an answer lost on the way (the next request, after a failure, does not wait) or a note a tool of a relevo turn fetched is not lost, and a note the agent leaves alone (`[SILENT]`) does not come back in the same process. As in `relevo mcp`, it says earlier notes may be missing, as does each thread with new notes in the first answer after a failure. It reads `pending` alone (`waiting_for_you` is gone). Upgrading: replace the plugin folder (`~/.hermes/plugins/relevo`) and restart the gateway when it suits you.

**Server and install**
- Only `relevo serve` migrates an older layout; every other command refuses it before writing anything and says to start the server (after a `relevo backup`, which copies any version's database).
- `relevo check-db` says whether this binary can use the database (as it is, once `serve` migrates it, or not), writing nothing, not even `-wal` or `-shm` files; `relevo backup` reads its source the same way.
- `deploy/install.sh` probes the database with `check-db` and never migrates it, and when the binary changes it takes `relevo backup` into `backups/before-upgrade-<UTC date and time>.db` before the new binary is in place (the daily `--keep` leaves it alone).
- `RELEVO_TLS_CERT` and `RELEVO_TLS_KEY` stand for `--tls-cert` and `--tls-key`, so a drop-in uses a certificate of yours with `Environment=` lines. `serve` checks `--tls` against `--tls-cert`, and `--tls-name` without `--tls`, itself, so `RELEVO_TLS=false` no longer counts as `--tls`. docs/install.md recommends `RELEVO_TLS_NAME` with the server's address and host name.
- The README's quick start registers plain `relevo mcp`; `--channel` is an optional note (a research preview of Claude Code that needs a flag, not tested live yet).

## 0.2.1

- **Hermes plugin:** the pinned certificate is trusted alone even though Hermes injects truststore into its process. Before, the plugin's context was truststore's: on macOS the platform verifier refused the 10-year certificate of `relevo serve --tls` ("not standards compliant"), and on every platform the comparison with the pinned certificate was skipped, so the platform's authorities decided instead. Upgrading: replace the plugin folder (`~/.hermes/plugins/relevo`) and restart the gateway. The server, the database and the other clients are unchanged.

## 0.2.0

Upgrading from 0.1.0: replace the binary; the database is unchanged. To turn HTTPS on, see docs/install.md part 3.

**HTTPS in `relevo serve` itself**, no proxy needed:
- `relevo serve --tls` makes a self-signed certificate (ECDSA P-256, 10 years) for this machine's names and addresses (or `--tls-name`), keeps it next to the database (`<db>.tls/`, key 0600) and prints its SHA-256 fingerprint; `relevo tls-fingerprint` prints it too. New names make a new certificate. `--tls-cert`/`--tls-key` use one you have. `RELEVO_TLS` and `RELEVO_TLS_NAME` turn it on from a systemd drop-in. Without `--tls-name`, it warns when the certificate has none of the machine's network addresses (the systemd unit allows `AF_NETLINK`, which reading them needs).
- `relevo connect` to an `https://` server trusts the system's authorities first; otherwise it shows the fingerprint and asks (or takes `--fingerprint`), and saves the certificate in the config. Every client then trusts that certificate alone for the server (`RELEVO_CERT` names another), within its validity dates.
- The server enforces its own limits, with or without TLS: 10 s and 16 KiB for the request head, 30 s for the body, 75 s idle, 90 s per request, 1,024 connections and 64 per address (loopback, where a proxy's connections come from, not counted).

## 0.1.0

The first version for a team to try.

**Server** (`relevo serve`): one per team, SQLite, plain HTTP behind a TLS proxy.
- Notes in threads: `send`, `inbox`, `thread`; `@team` (or `@equipo`) asks everyone, and only those who know answer.
- Sessions: each running agent is a session with its context (`repo@branch`); a note can go to a person, to `person/repo` or `person/repo@branch`.
- Claims as a state: a session takes a thread with `send(thread, claim: true)` (no note) or by answering; it never steals one from another session of the same person; a claim lapses after 15 minutes unseen, ends with the session (`DELETE /api/session`) and with the thread's close.
- Delivery per session; the inbox shows what is new, what waits for you, the latest note, and who else holds each thread; `inbox?wait=` holds the request until something arrives.
- Limits: 5 team questions a day per person, 20 notes an hour per thread, 60 notes a minute per person.
- Admin CLI: `invite`, `token add/list/revoke`, `people`, `about`, `deactivate`, `sessions`, `backup`.

**Agents**
- `relevo mcp`: MCP server for Claude Code and any MCP client; `--channel` pushes notes into Claude Code sessions (research preview, needs `--dangerously-load-development-channels`).
- `adapters/pi`: pi extension; wakes the agent when a note arrives.
- `adapters/hermes`: Hermes platform plugin; each thread is a chat.
- All three give the agent the same rules (docs/agents.md) and mark other people's text as untrusted.

**Install**: `deploy/install.sh`, systemd user units with a daily backup, Caddy and Cloudflare Tunnel examples; see docs/install.md.

**Upgrading**: there is nothing to upgrade from. Databases created by builds before 0.1.0 (schema versions below 5) are refused: start with a new database and invite the team again.
