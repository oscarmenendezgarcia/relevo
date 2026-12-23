#!/usr/bin/env bash
# Tests deploy/examples/relevo-ci.sh with stand-ins for gh and relevo on the PATH, in a throwaway
# folder under /tmp: it never calls GitHub or a Relevo server.
#
# Usage: deploy/test-ci-bot.sh
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
fake=$(mktemp -d /tmp/relevo-ci-test.XXXXXX)
trap 'rm -rf "$fake"' EXIT
case "$fake" in
    /tmp/relevo-ci-test.*) ;;
    *) exit 1 ;;
esac
mkdir "$fake/bin" "$fake/home"
: >"$fake/waiting"
state=$fake/state

# gh: prints what the script's --jq would make of $fake/main (run list) or $fake/waiting (api).
cat >"$fake/bin/gh" <<EOF
#!/bin/sh
[ ! -e "$fake/gh-fails" ] || { echo "error connecting to api.github.com" >&2; exit 1; }
case "\$1 \$2" in
    "run list") cat "$fake/main" ;;
    "api repos/"*)
        [ ! -e "$fake/gh-api-fails" ] || { echo "HTTP 404: Not Found" >&2; exit 1; }
        cat "$fake/waiting" ;;
    *) echo "unexpected gh \$*" >&2; exit 3 ;;
esac
EOF
# relevo: logs each note as "<context> | <args> | <text>" and prints a new thread's id (r_1, r_2...), or the
# thread it answers in.
cat >"$fake/bin/relevo" <<EOF
#!/bin/sh
[ ! -e "$fake/relevo-fails" ] || { echo "the server could not be reached" >&2; exit 1; }
text=\$(cat)
case "\$*" in
    *--reply*)
        [ ! -e "$fake/reply-fails" ] || { echo "NOT_FOUND: no such thread" >&2; exit 1; }
        thread=\$(printf '%s\n' "\$*" | sed 's/.*--reply \([^ ]*\).*/\1/') ;;
    *) thread=r_\$((\$(wc -l <"$fake/sent" 2>/dev/null || echo 0) + 1)) ;;
esac
printf '%s | %s | %s\n' "\$RELEVO_CONTEXT" "\$*" "\$(printf '%s' "\$text" | tr '\n' ' ')" >>"$fake/sent"
echo "\$thread"
EOF
chmod +x "$fake/bin/gh" "$fake/bin/relevo"

fail() {
    printf 'FAIL: %s\n' "$*" >&2
    exit 1
}

# Runs the script; its exit code goes to $code, its stderr to $fake/err.
run() {
    code=0
    env -u XDG_STATE_HOME PATH="$fake/bin:$PATH" HOME="$fake/home" RELEVO_CI_STATE="$state" \
        RELEVO_TOKEN=rlv_secretsecret "$here/examples/relevo-ci.sh" "$@" >/dev/null 2>"$fake/err" ||
        code=$?
}

sends() {
    [ -e "$fake/sent" ] && wc -l <"$fake/sent" | tr -d ' ' || echo 0
}

expect_sends() {
    [ "$(sends)" = "$1" ] || fail "$2: expected $1 notes sent, got $(sends): $(cat "$fake/sent" 2>/dev/null)"
}

last() {
    tail -n 1 "$fake/sent"
}

expect_last() {
    case "$(last)" in
        *"$1"*) ;;
        *) fail "expected '$1' in the last note: $(last)" ;;
    esac
}

green() {
    printf 'success\t%s\thttps://github.com/o/r/actions/runs/%s\tFix it\n' "$1" "$2" >"$fake/main"
}
# As gh's @tsv writes it: a tab in the title comes as \t; an @ in it must name nobody.
red() {
    # shellcheck disable=SC2016 # the backticks are the title's own
    printf 'failure\t%s\thttps://github.com/o/r/actions/runs/%s\tweb: `@mentions`\\tfix\n' "$1" "$2" >"$fake/main"
}

# Nothing to say: green, no release waiting.
green aaaaaaa 1
run
[ "$code" = 0 ] || fail "green run exited $code: $(cat "$fake/err")"
expect_sends 0 "a green main"

# Red: told once, for @oscar, with the run's link, as a note from stdin, via relevo-ci.
red bbbbbbb 2
run
expect_sends 1 "main turned red"
expect_last "--via relevo-ci - | @oscar main is red: CI failed on bbbbbbb, \`web: @mentions\\tfix\`."
expect_last "https://github.com/o/r/actions/runs/2"
expect_last "I am a script and do not read answers."
case "$(last)" in
    "relevo | "*) ;;
    *) fail "the note should be sent in the context relevo: $(last)" ;;
esac
[ "$(cat "$state/main-red")" = r_1 ] || fail "main-red should hold r_1"

# Still red, a new run: nothing more.
red ccccccc 3
run
expect_sends 1 "main still red"

# gh offline: exits 1, sends nothing, forgets nothing.
touch "$fake/gh-fails"
green ddddddd 4
run
[ "$code" = 1 ] || fail "gh failing should exit 1, got $code"
grep -q "gh failed" "$fake/err" || fail "expected a line about gh: $(cat "$fake/err")"
expect_sends 1 "gh failing"
[ -e "$state/main-red" ] || fail "gh failing forgot main-red"
rm "$fake/gh-fails"

# gh answers for main, then fails for the releases: exits 1, nothing new remembered.
touch "$fake/gh-api-fails"
red ccccccc 3
run
[ "$code" = 1 ] || fail "gh api failing should exit 1, got $code"
expect_sends 1 "gh api failing"
rm "$fake/gh-api-fails"

# Green, but neither the reply nor a note of its own can be sent: the green is not lost.
green ddddddd 4
touch "$fake/relevo-fails"
run
[ "$code" = 1 ] || fail "relevo failing on green should exit 1, got $code"
[ "$(cat "$state/main-red")" = r_1 ] || fail "a green not sent forgot main-red"
rm "$fake/relevo-fails"

# Green again: answered once, in the red note's thread.
run
expect_sends 2 "main turned green"
expect_last "--reply r_1 - | Green again: CI passed on ddddddd"
[ ! -e "$state/main-red" ] || fail "main-red should be gone once green"
run
expect_sends 2 "main still green"

# Red, but the note cannot be sent: nothing remembered, so the next run tells it.
red eeeeeee 5
touch "$fake/relevo-fails"
run
[ "$code" = 1 ] || fail "relevo failing should exit 1, got $code"
[ ! -e "$state/main-red" ] || fail "a note not sent was remembered"
rm "$fake/relevo-fails"
run
expect_sends 3 "red after relevo failed"
expect_last "@oscar main is red"

# The red thread is gone from the server: green goes in a note of its own.
touch "$fake/reply-fails"
green fffffff 6
run
[ "$code" = 0 ] || fail "a failed reply should fall back, exited $code: $(cat "$fake/err")"
expect_sends 4 "green after a failed reply"
expect_last "--via relevo-ci - | @oscar main is green again: CI passed on fffffff"
rm "$fake/reply-fails"

# A corrupt state file: green in a note of its own, never --reply with what the file says.
red 1111111 7
run
expect_sends 5 "red again"
printf 'r_1; rm -rf /\n' >"$state/main-red"
green 2222222 8
run
expect_sends 6 "green after corrupt state"
expect_last "--via relevo-ci - | @oscar main is green again"

# A release waits for signing: told once per run attempt; forgotten when it stops waiting.
printf '901\t1\tv1.2.3\thttps://github.com/o/r/actions/runs/901\n' >"$fake/waiting"
run
expect_sends 7 "a release waits"
expect_last "@oscar release \`v1.2.3\` waits for your signing approval: https://github.com/o/r/actions/runs/901 (Review deployments)"
run
expect_sends 7 "the release still waits"
printf '902\t1\tv1.2.4\thttps://github.com/o/r/actions/runs/902\n' >>"$fake/waiting"
touch "$fake/relevo-fails"
run
[ "$code" = 1 ] || fail "relevo failing on a release should exit 1, got $code"
[ ! -e "$state/signing-902-1" ] || fail "a release not told was remembered"
rm "$fake/relevo-fails"
run
expect_sends 8 "the second release, once relevo works"
expect_last "@oscar release \`v1.2.4\` waits"
: >"$fake/waiting"
run
expect_sends 8 "the releases were signed"
[ ! -e "$state/signing-901-1" ] || fail "signing-901-1 should be forgotten"
printf '901\t2\tv1.2.3\thttps://github.com/o/r/actions/runs/901\n' >"$fake/waiting"
run
expect_sends 9 "a re-run waits again"
: >"$fake/waiting"

# --dry-run: says what it would send, sends and writes nothing.
red 3333333 9
rm -rf "$state"
run --dry-run
[ "$code" = 0 ] || fail "--dry-run exited $code: $(cat "$fake/err")"
expect_sends 9 "--dry-run"
grep -q "would send: @oscar main is red" "$fake/err" || fail "--dry-run said: $(cat "$fake/err")"
[ ! -e "$state" ] || fail "--dry-run wrote $state"

# A bad argument.
run --bogus
[ "$code" = 2 ] || fail "a bad argument should exit 2, got $code"

# No token in the state or the log.
run
if grep -rq rlv_ "$state" "$fake/err" "$fake/sent"; then fail "a token was written"; fi

echo "relevo-ci: all checks passed"
