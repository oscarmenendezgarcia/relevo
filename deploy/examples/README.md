# @ci: a bot that tells you when main breaks or a release waits for signing

`relevo-ci.sh` looks at the repo with `gh` and writes to one person on Relevo, once per thing:

- **main is red**: the last finished run of the `CI` workflow on a push to `main` failed (or timed out). It writes ``@oscar main is red: CI failed on 1a2b3c4, `<commit title>`. <run link>``. Further red runs say nothing; the first green one answers `Green again: CI passed on 5d6e7f8. <run link>` in the same thread.
- **a release waits for signing**: a run of `release.yml` waits for the approval of the `release-signing` environment. It writes ``@oscar release `v0.9.3` waits for your signing approval: <run link> (Review deployments)``, once per run attempt (a re-run waits, and is told, again).

What comes from GitHub (a commit title, a tag) goes in as code, so an `@` in it names nobody. The notes show the repo's name as their context (`RELEVO_CONTEXT` changes it). Each ends with `I am a script and do not read answers.`, so that an agent knows not to answer a bot that will never read it, and marks the note seen instead. What it said is kept in `$XDG_STATE_HOME/relevo-ci/` (`~/.local/state/relevo-ci/`): `main-red` holds the red note's thread id, `signing-<run>-<attempt>` one file per release told. No token is ever written there or to the log. When `gh` fails (offline, signed out, no such workflow) or a note cannot be sent, the run exits 1 and forgets nothing: the next run tries again. So a note goes out at least once; if the server stops answering in the middle of a send (relevo then says the note may have been written), it can go out twice. Delete the folder to start over.

`relevo-ci.sh --dry-run` reads GitHub and prints what it would send, without sending or writing anything.

## Set it up

1. **The bot.** On the server, as its owner: `relevo invite ci --name "CI watcher" --bot --token`. It prints the token once.
2. **The machine that runs it** needs `gh` (signed in, `gh auth status`, with read access to the repo), `relevo` 0.8 or later on its `PATH`, and must reach the server. Connect relevo as the bot in a config of its own, so it does not replace yours, and paste the token when it asks:
   ```sh
   RELEVO_CONFIG=~/.config/relevo-ci/config.json \
     relevo connect https://192.168.10.51:7878 --fingerprint <SHA256> --no-command --no-statusline
   ```
   (The fingerprint is what `relevo serve --tls` printed; drop `--fingerprint` to be asked.) The token stays in that file, readable by you only.
3. **The script:** `install -m 755 deploy/examples/relevo-ci.sh ~/.local/bin/`, then `relevo-ci.sh --dry-run`.
4. **Every 15 minutes**, one of:
   - **Linux (systemd):** copy `relevo-ci.service` and `relevo-ci.timer` to `~/.config/systemd/user/`, then `systemctl --user daemon-reload && systemctl --user enable --now relevo-ci.timer`. On a machine nobody stays logged in to, `loginctl enable-linger`. Lines go to `journalctl --user -u relevo-ci`.
   - **macOS (launchd):** in `com.relevo.ci.plist` replace `YOU` with your user name, copy it to `~/Library/LaunchAgents/`, then `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.relevo.ci.plist`. It runs while you are logged in; lines go to `~/Library/Logs/relevo-ci.log`.

To watch another repo or tell someone else: `RELEVO_CI_REPO=owner/repo`, `RELEVO_CI_TO=@ana` (or a team). The workflows it looks for are named `CI` and `release.yml`; change them in the script if yours differ.

## Where to run it

Anywhere that stays on and reaches the Relevo server: the server's own machine is simplest. A laptop works while it is awake and on the network the server is on; a Mac asleep or out of the office tells nobody, and says it all at once when it comes back (only the latest state, never a backlog).
