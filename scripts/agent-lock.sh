#!/usr/bin/env bash
# agent-lock.sh - the .agent-lock file of this working tree: which AI agents are changing it (rule: AGENTS.md, "Agent Lock").
#   check                                              list the agents; exit 1 if another live one holds the tree and
#                                                      this one has no entry
#   take --agent NAME --task TEXT [--accept-risk]      add this agent and print its id, or refuse (exit 1) if another live
#                                                      one is there; --accept-risk joins it, only after the user agreed
#   update --task TEXT [--agent NAME]                  say what this agent is changing now
#   release                                            remove this agent's entry, and the file once it is empty
#   clear --entry ID|all                               remove another agent's entry, only after the user agreed
# Exit codes: 0 done or free, 1 another agent holds the tree, 2 usage or other error.
# An agent is its id: --id, else $SUGARPLUM_AGENT_LOCK_ID, else Claude Code's session id (which its subagents share). take makes
# one up if there is none, and the agent passes it to the later commands.
# The process only tells whether an agent is gone: --pid, else Claude Code's own process. An entry is stale when that process
# (with that start time, as pids are reused) is gone: check reports it, take removes it. An entry that cannot be judged
# (no known process, another host, unreadable, no ps) counts as live until it is released or cleared.
# In a submodule it uses the lock of the working tree that the submodule is checked out in.
# One line per agent, fields separated by tabs. Works with macOS's Bash 3.2. Claude Code runs it through agent-lock-hook.py.
set -euo pipefail

die() { echo "agent-lock: $*" >&2; exit 2; }
usage() { sed -n '2,10s/^# \{0,1\}//p' "$0" >&2; exit 2; }

# Git sets these for a hook, and they would name the submodule's repository when the one around it is asked.
# shellcheck disable=SC2046 # a list of names
unset $(git rev-parse --local-env-vars)
root=$(git rev-parse --show-toplevel) || die "not in a Git working tree"
while outer=$(git -C "$root" rev-parse --show-superproject-working-tree) && [[ -n $outer ]]; do root=$outer; done
lock=$root/.agent-lock
mutex=$lock.busy
host=$(hostname)

command=${1:-}
[[ $# -eq 0 ]] || shift
agent='' task='' pid='' entry='' risk=0
id=${SUGARPLUM_AGENT_LOCK_ID:-${CLAUDE_CODE_SESSION_ID:-}}
while [[ $# -gt 0 ]]; do
    case $1 in
        --agent|--task|--pid|--id|--entry)
            [[ $# -ge 2 && -n $2 ]] || die "$1 needs a value"
            value=$(printf '%s' "$2" | tr '\t\r\n' '   ')
            case $1 in
                --agent) agent=$value ;; --task) task=$value ;; --pid) pid=$value ;; --id) id=$value ;; --entry) entry=$value ;;
            esac
            shift 2 ;;
        --accept-risk) risk=1; shift ;;
        *) usage ;;
    esac
done
case $command in
    check|release) ;;
    take) [[ -n $agent && -n $task ]] || usage ;;
    update) [[ -n $task ]] || usage ;;
    clear) [[ -n $entry ]] || usage ;;
    *) usage ;;
esac
[[ -z $id || $id =~ ^[A-Za-z0-9._-]+$ ]] || die "an id has only letters, digits, '.', '_' and '-'"

# When process $1 started; empty if there is no such process.
born() { LC_ALL=C TZ=UTC0 ps -o lstart= -p "$1" 2>/dev/null | tr -s ' ' | sed 's/^ //; s/ $//' || true; }
# Value of field $2 of line $1.
field() { printf '%s\n' "$1" | tr '\t' '\n' | sed -n "s/^$2=//p" | head -1; }
# The Claude Code process this runs under, if any.
claude_pid() {
    local p=$PPID name
    while [[ $p =~ ^[0-9]+$ && $p -gt 1 ]]; do
        name=$(ps -o comm= -p "$p" 2>/dev/null) || return 0
        case ${name##*/} in claude|.claude-wrapped) echo "$p"; return ;; esac
        p=$(ps -o ppid= -p "$p" | tr -d ' ')
    done
}

# Prints mine, stale or live for line $1.
judge() {
    local p start
    p=$(field "$1" pid) start=$(field "$1" born)
    if [[ -n $id && $(field "$1" id) == "$id" ]]; then echo mine
    elif [[ $(field "$1" host) != "$host" || ! $p =~ ^[0-9]+$ || -z $start || -z $(born $$) ]]; then echo live
    elif [[ $(born "$p") == "$start" ]]; then echo live
    else echo stale; fi
}

# Sorts the file's lines into $mine, $others (live) and $stale.
mine='' others='' stale=''
load() {
    local line
    [[ -e $lock ]] || return 0
    [[ -r $lock ]] || die "cannot read $lock"
    while IFS= read -r line || [[ -n $line ]]; do
        [[ -n $line ]] || continue
        case $(judge "$line") in
            mine) mine=$line ;;
            stale) stale+=$line$'\n' ;;
            *) others+=$line$'\n' ;;
        esac
    done < "$lock"
}
show() { # LABEL LINES
    local line
    while IFS= read -r line; do
        [[ -z $line ]] || printf '%s: %s\n' "$1" "$(printf '%s' "$line" | tr '\t' ' ')"
    done <<< "$2"
}
# Replaces the file in one step with the lines $1.
store() {
    if [[ -z $1 ]]; then rm -f "$lock"; return; fi
    printf '%s' "$1" > "$mutex/new"
    mv "$mutex/new" "$lock"
}
# Sets $mine from $agent, $task and start of work $1.
describe() {
    local start='' branch
    [[ -n $pid ]] || pid=$(claude_pid)
    [[ -z $pid ]] || start=$(born "$pid")
    [[ -n $start ]] || pid=unknown
    branch=$(git -C "$root" branch --show-current)
    mine=$(printf 'agent=%s\tid=%s\tpid=%s\thost=%s\tborn=%s\tbranch=%s\tstarted=%s\ttask=%s' \
        "$agent" "$id" "$pid" "$host" "$start" "${branch:-detached}" "$1" "$task")
}

# Everything but check reads and writes the file under a mutex, so two agents cannot both find it free.
if [[ $command != check ]]; then
    for ((i = 0; ; i++)); do
        if mkdir "$mutex" 2>/dev/null; then break; fi
        [[ $i -lt 50 ]] || die "$mutex is in the way: another agent-lock.sh is running, or one was killed (then remove it)"
        sleep .1
    done
    trap 'rm -rf "$mutex"' EXIT
    trap 'exit 2' HUP INT TERM
fi
load

case $command in
    check)
        show 'this agent' "$mine"
        show stale "$stale"
        show LIVE "$others"
        [[ -z $others || -n $mine ]] || exit 1
        [[ -n $mine ]] || echo "free: no other agent is changing $root" ;;
    take)
        if [[ -n $mine ]]; then
            # Keep what the entry says (a subagent must not rename it), but a resumed session has a new process.
            agent=$(field "$mine" agent) task=$(field "$mine" task)
            describe "$(field "$mine" started)"
            store "$others$mine"$'\n'
            show 'already held (use update to change it)' "$mine"
            exit 0
        fi
        if [[ -n $others ]]; then
            show LIVE "$others" >&2
            if [[ $risk -eq 0 ]]; then
                echo "agent-lock: not taken. Ask the user: use a separate worktree (recommended), or accept the risk (--accept-risk)." >&2
                exit 1
            fi
        fi
        show 'removed stale' "$stale"
        [[ -n $id ]] || id=$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')
        describe "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
        store "$others$mine"$'\n'
        show taken "$mine"
        [[ $id == "${CLAUDE_CODE_SESSION_ID:-}" ]] || echo "pass --id $id to the later commands" ;;
    update)
        [[ -n $mine ]] || die "this agent has not taken the lock (or its --id is missing)"
        agent=${agent:-$(field "$mine" agent)}
        describe "$(field "$mine" started)"
        store "$others$stale$mine"$'\n'
        show updated "$mine" ;;
    release)
        [[ -n $mine ]] || { echo "nothing to release for id '${id:-none}'"; exit 0; }
        store "$others$stale"
        echo released ;;
    clear)
        kept=${mine:+$mine$'\n'}
        while IFS= read -r line; do
            [[ -n $line ]] || continue
            if [[ $entry == all || $(field "$line" id) == "$entry" ]]; then show cleared "$line"; else kept+=$line$'\n'; fi
        done <<< "$others$stale"
        store "$kept" ;;
esac
