#!/bin/sh
# @ci: tells a teammate on Relevo when main is red or a release waits for its signing approval.
# Run it every 15 minutes (relevo-ci.timer, or com.relevo.ci.plist on a Mac). It says each thing
# once; when main turns green it answers "Green again" in the thread where it said red.
#
# Needs gh, signed in with read access to the repo, and relevo, connected as the bot in a config
# of its own (deploy/examples/README.md):
#   RELEVO_CONFIG=~/.config/relevo-ci/config.json relevo connect <url> --no-command --no-statusline
#
# Usage: relevo-ci.sh [--dry-run]
#   --dry-run   read GitHub and print what it would send; send and write nothing.
# Environment:
#   RELEVO_CI_REPO    owner/repo to watch (default oscarmenendezgarcia/relevo)
#   RELEVO_CI_TO      who the notes are for (default @oscar)
#   RELEVO_CONFIG     the bot's relevo config (default ~/.config/relevo-ci/config.json)
#   RELEVO_CI_STATE   where it remembers what it said (default $XDG_STATE_HOME/relevo-ci)
#   RELEVO_CONTEXT    the context its notes show (default the repo's name, not where it runs)
set -eu

repo=${RELEVO_CI_REPO:-oscarmenendezgarcia/relevo}
to=${RELEVO_CI_TO:-@oscar}
RELEVO_CONFIG=${RELEVO_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/relevo-ci/config.json}
export RELEVO_CONFIG
RELEVO_CONTEXT=${RELEVO_CONTEXT-$(printf '%s' "${repo##*/}" | tr '[:upper:]' '[:lower:]')}
export RELEVO_CONTEXT
state=${RELEVO_CI_STATE:-${XDG_STATE_HOME:-$HOME/.local/state}/relevo-ci}
footer="I am a script and do not read answers."
tab=$(printf '\t')
umask 077

dry=
case "${1-}" in
    --dry-run) dry=1 ;;
    "") ;;
    *)
        echo "usage: $0 [--dry-run]" >&2
        exit 2
        ;;
esac

log() {
    printf 'relevo-ci: %s\n' "$*" >&2
}

# gh, or stop (offline, signed out, no such workflow): nothing is sent and nothing is forgotten.
gh_() {
    gh "$@" || {
        log "gh failed; nothing sent"
        exit 1
    }
}

# A thread id as relevo prints it, or nothing (a corrupt or empty state file).
thread_id() {
    case "$1" in
        r_*[!a-z0-9]* | r_) ;;
        r_*) printf '%s\n' "$1" ;;
    esac
}

# send TEXT [THREAD]: writes the note (in THREAD if given) and prints its thread's id. The text
# goes in on stdin, as a commit title is not ours to trust on a command line.
send() {
    if [ -n "$dry" ]; then
        log "would send${2:+ in $2}: $1"
        echo r_dryrun
        return
    fi
    if [ -n "${2-}" ]; then
        printf '%s\n' "$1" | relevo send --via relevo-ci --reply "$2" -
    else
        printf '%s\n' "$1" | relevo send --via relevo-ci -
    fi
}

# Text from GitHub (a commit title, a tag) as inline code, so that an @ in it names nobody.
code() {
    printf "\`%s\`" "$(printf '%s' "$1" | tr -d "\`")"
}

# remember NAME VALUE, atomically; forget NAME.
remember() {
    [ -n "$dry" ] && return
    printf '%s\n' "$2" >"$state/$1.tmp"
    mv "$state/$1.tmp" "$state/$1"
}
forget() {
    [ -n "$dry" ] || rm -f "$state/$1"
}

if [ -z "$dry" ]; then
    mkdir -p "$state"
    # Sending without being able to remember it would send it again every run.
    [ -w "$state" ] || {
        log "cannot write $state"
        exit 1
    }
fi

# 1. main: the last finished run of CI on a push to main.
line=$(gh_ run list --repo "$repo" --branch main --workflow CI --event push --status completed \
    -L 1 --json conclusion,headSha,url,displayTitle \
    --jq '.[] | [.conclusion, .headSha[0:7], .url, .displayTitle] | @tsv')
if [ -n "$line" ]; then
    IFS=$tab read -r conclusion sha url title <<EOF
$line
EOF
    [ -z "$dry" ] || log "main: $conclusion on $sha"
    case "$conclusion" in
        failure | timed_out | startup_failure)
            if [ ! -e "$state/main-red" ]; then
                id=$(send "$to main is red: CI failed on $sha, $(code "$title"). $url
$footer")
                remember main-red "$id"
            fi
            ;;
        success)
            if [ -e "$state/main-red" ]; then
                thread=$(thread_id "$(head -n 1 "$state/main-red")")
                green="Green again: CI passed on $sha. $url
$footer"
                # In the red note's thread; if that thread is gone, in a note of its own.
                if [ -z "$thread" ] || ! send "$green" "$thread" >/dev/null; then
                    send "$to main is green again: CI passed on $sha. $url
$footer" >/dev/null
                fi
                forget main-red
            fi
            ;;
    esac
fi

# 2. Releases waiting for the release-signing environment's approval: one note per run attempt.
waiting=$(gh_ api "repos/$repo/actions/workflows/release.yml/runs?status=waiting" \
    --jq '.workflow_runs[] | [.id, .run_attempt, (.head_branch // "?"), .html_url] | @tsv')
keep=
while IFS=$tab read -r run attempt tag url; do
    [ -n "$run" ] || continue
    key=signing-$run-$attempt
    keep="$keep $key"
    [ -z "$dry" ] || log "release $tag waits for signing"
    if [ ! -e "$state/$key" ]; then
        id=$(send "$to release $(code "$tag") waits for your signing approval: $url (Review deployments)
$footer")
        remember "$key" "$id"
    fi
done <<EOF
$waiting
EOF

# A run that no longer waits never waits again with the same attempt: forget it.
for f in "$state"/signing-*; do
    [ -e "$f" ] || continue
    case "$keep " in
        *" ${f##*/} "*) ;;
        *) forget "${f##*/}" ;;
    esac
done
