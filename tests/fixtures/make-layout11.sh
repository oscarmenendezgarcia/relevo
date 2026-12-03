#!/bin/sh
# Makes layout11.sql and layout11-tokens.json, next to this script: a database of layout 11, as
# a development build of 0.9.0 made it, through its CLI and HTTP API, for the migration test
# (tests/migrate.rs): notes and thread titles encrypted with a throwaway key (its hex is in the
# JSON), and threads without a link, which layout 12 gives them. No release made layout 11 (0.9.0
# came out at layout 12): run it with a build of main before layout 12, 2428141:
#
#   git worktree add /tmp/layout11-src 2428141 && cargo build --manifest-path /tmp/layout11-src/Cargo.toml
#   tests/fixtures/make-layout11.sh /tmp/layout11-src/target/debug/relevo
#
# Needs curl, jq, od and sqlite3. The tokens and the key are throwaway ones, for the test to act
# as each session and open the database. It runs in a HOME of its own. PORT picks the port to
# serve on (default: a random one).
set -eu
bin=$1
here=$(cd "$(dirname "$0")" && pwd)
dir=$(mktemp -d)
db=$dir/relevo.db
port=${PORT:-$((20000 + $(od -An -N2 -tu2 /dev/urandom) % 20000))}
url=http://127.0.0.1:$port
export HOME=$dir/home
export RELEVO_KEY_FILE=$dir/server.key
mkdir "$HOME"

token() { "$bin" --db "$db" invite "$1" --name "$2" --about "$3" --token --label "$4" | sed -n 2p; }
"$bin" --db "$db" serve --addr "127.0.0.1:$port" --no-release-notes >"$dir/serve.log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true; rm -rf "$dir"' EXIT
for _ in $(seq 50); do curl -sf "$url/health" >/dev/null && break; sleep 0.1; done
ana=$(token ana Ana "payments backend" "ana's laptop")
bob=$(token bob Bob "infrastructure" "bob's desktop")
carl=$(token carl Carl "billing" "carl's server")
"$bin" --db "$db" team add backend --title Backend >/dev/null
"$bin" --db "$db" team join backend bob carl >/dev/null

# req TOKEN SESSION CONTEXT METHOD PATH [BODY], as a 0.9.0 client.
req() {
    case $2 in ana-*) agent='Claude Code' ;; bob-*) agent=pi ;; *) agent=Hermes ;; esac
    curl -sf -X "$4" "$url$5" -H "authorization: Bearer $1" -H "relevo-session: $2" \
        -H "relevo-context: $3" -H 'relevo-mentions: 1' -H 'relevo-client: mcp/0.9.0' \
        -H "relevo-agent: $agent" -H 'content-type: application/json' ${6:+-d "$6"}
}
send() { req "$1" "$2" "$3" POST /api/send "$4" | jq -r .thread; }
inbox() { req "$1" "$2" "$3" GET /api/inbox >/dev/null; }

inbox "$ana" ana-cc-0001 pagos-api
inbox "$bob" bob-term-01 pagos-api
inbox "$carl" carl-hermes1 ""
# A direct thread, answered.
direct=$(send "$ana" ana-cc-0001 pagos-api '{"text":"@bob Rotate the staging database password","key":"k-direct"}')
inbox "$bob" bob-term-01 pagos-api
send "$bob" bob-term-01 pagos-api "{\"thread\":\"$direct\",\"text\":\"Rotated, the vault has it.\"}" >/dev/null
# A question to the team, never fetched.
team=$(send "$ana" ana-cc-0001 pagos-api '{"text":"@backend Is the invoice queue draining?"}')
# On the global board.
board=$(send "$carl" carl-hermes1 "" '{"text":"Lunch on Friday at the usual place."}')

kill $server
wait $server 2>/dev/null || true
test "$(sqlite3 "$db" 'PRAGMA user_version')" = 11
{
    sqlite3 "$db" .dump
    echo 'PRAGMA user_version=11;'
} >"$here/layout11.sql"
key=$(od -An -v -tx1 "$RELEVO_KEY_FILE" | tr -d ' \n')
jq -n --arg ana "$ana" --arg bob "$bob" --arg carl "$carl" --arg key "$key" \
    --arg direct "$direct" --arg team "$team" --arg board "$board" \
    '{key: $key, tokens: {ana: $ana, bob: $bob, carl: $carl},
      threads: {direct: $direct, team: $team, board: $board}}' \
    >"$here/layout11-tokens.json"
