#!/usr/bin/env bash
# Offline test of agent-lock.sh, agent-lock-hook.py and git-hooks/pre-commit in a throwaway repository. `sleep` processes
# stand for the agents.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
unset CLAUDE_CODE_SESSION_ID CLAUDE_PID SUGARPLUM_AGENT_LOCK_ID "${!GIT_@}"
T=$(cd "$(mktemp -d)" && pwd -P)
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true; wait 2>/dev/null; rm -rf "$T"' EXIT
fail() { echo "FAIL (line ${BASH_LINENO[1]}): $*" >&2; cat "$T/out" >&2; exit 1; }
bash=${BASH:-bash}
r=$T/repo
script=$r/scripts/agent-lock.sh
# run EXIT_CODE ARGS...: the output goes to $T/out
run() {
    local want=$1 got=0
    shift
    "$bash" "$script" "$@" > "$T/out" 2>&1 || got=$?
    [[ $got -eq $want ]] || fail "$* exited $got, not $want"
}
says() { grep -qF -- "$1" "$T/out" || fail "no '$1' in the output"; }
silent() { [[ ! -s $T/out ]] || fail "unexpected output"; }
lines() { [[ $(grep -c . .agent-lock) -eq $1 ]] || fail "the file does not have $1 lines"; }
free() { [[ ! -e .agent-lock && ! -e .agent-lock.busy ]] || fail "files left behind"; }

git init -q "$r"
cd "$r"
git config user.name t; git config user.email t@example.invalid; git config commit.gpgsign false
mkdir -p scripts sub
cp -R "$here"/agent-lock.sh "$here"/agent-lock-hook.py "$here"/git-hooks scripts/
printf '/.agent-lock\n/.agent-lock.busy/\n/ignored/\n' > .gitignore
git add .; git commit -qm one
for _ in 1 2; do sleep 300 & pids+=($!); done
a=(--id A --pid "${pids[0]}") b=(--id B --pid "${pids[1]}")

# --- agent-lock.sh ---
run 0 check "${a[@]}"; says free
run 2 take "${a[@]}" --agent A
run 2 update "${a[@]}" --task x
run 2 take --id 'a b' --agent A --task x
run 0 take "${a[@]}" --agent 'Agent A' --task $'one\ttwo\nthree'; lines 1
run 0 check --id A; says 'this agent: agent=Agent A'; says 'task=one two three'
(cd sub; run 1 check "${b[@]}")
run 1 take "${b[@]}" --agent B --task b; says 'separate worktree'; lines 1
run 0 release --id B; lines 1
run 0 take --id A --agent Subagent --task other; says 'agent=Agent A'; says 'task=one two three'; lines 1
run 0 take "${b[@]}" --agent B --task b --accept-risk; lines 2
run 0 update "${b[@]}" --task 'b=2'; lines 2
run 0 check --id A; says 'LIVE: agent=B'; says 'task=b=2'
run 0 take "${a[@]}" --agent A --task a
run 0 release --id A; lines 1
run 1 check --id A

# An agent whose process is gone is stale; so is one whose pid another process has now.
kill "${pids[1]}"; wait "${pids[1]}" 2>/dev/null || true
run 0 check --id A; says 'stale: agent=B'; lines 1
run 0 take "${a[@]}" --agent A --task a; says 'removed stale: agent=B'; lines 1
sed "s/born=[^	]*/born=Thu Jan 1 00:00:00 1970/" .agent-lock > "$T/l"; cp "$T/l" .agent-lock
run 0 check --id C; says 'stale: agent=A'

# An entry that cannot be judged counts as live until it is cleared.
sed 's/host=[^	]*/host=elsewhere/' "$T/l" > .agent-lock; run 1 take --id C --agent C --task c
echo 'written by hand' >> .agent-lock; run 1 check; says 'LIVE: written by hand'
run 0 clear --entry A; says 'cleared: agent=A'; lines 1
run 0 clear --entry all; free

# Of several agents at once, one gets it; without --id each gets one of its own.
jobs=()
for i in 1 2 3 4 5; do "$bash" "$script" take --agent "$i" --task race > "$T/race$i" 2>&1 & jobs+=($!); done
won=0
for j in "${jobs[@]}"; do if wait "$j"; then won=$((won + 1)); fi; done
[[ $won -eq 1 ]] || fail "$won agents took the lock at once"
lines 1
id=$(sed -n 's/^pass --id \([^ ]*\) .*/\1/p' "$T"/race*)
run 0 release --id "$id"; free

# --- agent-lock-hook.py ---
# hook EVENT SESSION AGENT_ID TOOL INPUT: INPUT is the file or the command
hook() {
    python3 -c 'import json, os, sys
event, session, agent, tool, text = sys.argv[1:]
key = {"Bash": "command", "NotebookEdit": "notebook_path"}.get(tool, "file_path")
print(json.dumps({"hook_event_name": event, "session_id": session, "cwd": os.getcwd(), "tool_name": tool,
                  "tool_input": {key: text}} | ({"agent_id": agent} if agent else {})))' "$@" |
        python3 "$r/scripts/agent-lock-hook.py" > "$T/out" 2>&1 || fail "the hook failed"
}
pre() { hook PreToolUse "$@"; }
asks() { says '"permissionDecision": "ask"'; }

for c in 'git status && git diff HEAD~1' 'ls -la 2>&1 | grep x >/dev/null' 'echo "a -> b"; [[ 2 -ge 1 ]]' \
    'cargo fmt --all -- --check' 'sed -n 1,5p f' 'cat f > /tmp/x' 'git log --grep=commit' 'rg "rm" src'; do
    pre S '' Bash "$c"; silent; free
done
for c in 'git commit -m x' 'cd sub && git -C . checkout -b y' 'echo x > f' 'echo x>>f' 'cat <<E > f' "sed -i.bak 's/a/b/' f" \
    'rm -rf x' 'true && mv a b' 'cargo fmt' $'python3 - <<E\nE' '/usr/bin/git add .'; do
    pre S '' Bash "$c"; says 'You now hold the agent lock'; lines 1
    run 0 release --id S; free
done
pre S '' Write "$r/ignored/x"; silent; free
pre S '' Write "$T/elsewhere"; silent; free
pre S '' Edit "$r/.agent-lock"; says '"permissionDecision": "deny"'; free
pre S '' Write "$r/new/dir/f"; says 'You now hold'; lines 1
pre S '' Edit "$r/f"; silent
pre S sub1 Edit "$r/f"; silent; lines 1
pre S sub1 Bash 'bash scripts/agent-lock.sh release'; says '"permissionDecision": "deny"'
pre S '' Bash 'bash scripts/agent-lock.sh update --task x'; silent

# Another session is asked for every change until one ran, which means that the user approved it.
pre R '' Edit "$r/f"; asks; says 'Another AI agent is changing'; lines 1
pre R '' Bash 'cat f'; silent
pre R '' Bash 'git commit -m x'; asks
pre R '' Bash 'bash scripts/agent-lock.sh take --agent R --task r --accept-risk'; asks
pre R '' Bash 'bash scripts/agent-lock.sh clear --entry all'; asks
hook PostToolUse R '' Bash 'cat f'; lines 1
hook PostToolUse R '' Edit "$r/f"; lines 2
pre R '' Edit "$r/f"; silent
hook SessionEnd R '' '' ''; lines 1

# Every worktree has a lock of its own, found from the file or a leading cd, and the session's end releases them all.
git worktree add -q "$T/tree" -b tree
pre R '' Edit "$T/tree/f"; says 'You now hold'
[[ -e $T/tree/.agent-lock ]] || fail "no lock in the worktree"
hook SessionEnd R '' '' ''; [[ ! -e $T/tree/.agent-lock ]] || fail "the worktree's lock is left"; lines 1
pre R '' Bash "cd $T/tree && git add ."; says 'You now hold'; run 0 check --id S
hook SessionEnd R '' '' ''

# A hook that cannot check asks.
mkdir .agent-lock.busy; pre R '' Edit "$r/f"; asks; says 'could not be checked'; rmdir .agent-lock.busy

# --- pre-commit ---
git config core.hooksPath scripts/git-hooks
echo 1 > f; git add f
if git commit -qm two > "$T/out" 2>&1; then fail "committed under another agent's lock"; fi
says 'the commit was refused'
SUGARPLUM_AGENT_LOCK_ID=S git commit -qm two > "$T/out" 2>&1 || fail "the lock's holder could not commit"
run 0 release --id S; free
echo 2 > f; git commit -qam three > "$T/out" 2>&1 || fail "could not commit without a lock"
echo "agent-lock: ok"
