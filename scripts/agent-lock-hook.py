#!/usr/bin/env python3
"""Claude Code hook (.claude/settings.json) that keeps the agent lock, so that Claude does not have to remember it.

PreToolUse   Before a tool call that changes a working tree of this repository, takes that tree's lock for the session. If
             another live agent has it, the user is asked, also in auto mode. A command that joins another agent
             (--accept-risk) or clears its entry is the user's decision too. A subagent may not touch its session's entry.
PostToolUse  The call ran, so if the session has no entry the user approved it: joins the other agent.
SessionEnd   Releases the session's entries in every worktree.

What a shell command changes can only be guessed from its text (`changes_tree`), and its tree from the directory it starts in
or a leading `cd`: this prevents accidents, it is not a sandbox. A change in a submodule is a change to the working tree the
submodule is checked out in. Files Git ignores and files outside the repository need no lock. The lock itself is scripts/agent-lock.sh. Tested by scripts/test-agent-lock.sh.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name("agent-lock.sh")
FILE_TOOLS = {"Write": "file_path", "Edit": "file_path", "NotebookEdit": "notebook_path"}

START = r"(?:^|[;&|(\n]|\b(?:then|do|else|sudo|xargs|env)\s)\s*(?:\S*/)?"
CHANGES = re.compile(
    START + r"(?:"
    r"git\s+(?:-[Cc]\s+\S+\s+)*(?:add|am|apply|checkout|cherry-pick|clean|commit|merge|mv|pull|rebase|reset|restore"
    r"|revert|rm|stash|submodule\s+(?:add|deinit|sync|update)|switch)\b"
    r"|(?:cp|dd|install|ln|mkdir|mv|patch|rm|rmdir|rsync|tee|touch|truncate)\s"
    r"|(?:sed|perl)\s[^\n;|&]*-\w*i"
    r"|cargo\s+(?:fmt\b(?![^\n;|&]*--check)|fix|add|remove|update|clippy[^\n;|&]*--fix)"
    r"|python3?\s+-\s*<<"
    r")"
)
# A redirection into a file, other than one under /dev or /tmp. Not `->`, `=>`, `>=` or `2>&1`.
REDIRECTS = re.compile(r"(?<![-=<>])>{1,2}(?![>=&])\s*(?![>\s]|/dev/|/tmp/|/private/tmp/)")
LOCK_COMMAND = re.compile(r"agent-lock\.sh[\"']?\s+(take|update|release|clear)\b([^\n;|&]*)")


def git(directory, *args):
    done = subprocess.run(["git", "-C", str(directory), *args], capture_output=True, text=True)
    return done.stdout.strip() if done.returncode == 0 else None


def lock(tree, session, *args):
    return subprocess.run(
        ["bash", str(SCRIPT), *args, "--id", session], cwd=tree, capture_output=True, text=True
    )


def common_dir(directory):
    return git(directory, "rev-parse", "--path-format=absolute", "--git-common-dir")


def trees_of(directory):
    """The innermost working tree `directory` (which may not exist yet) is in, which may be a submodule's, and the working
    tree of this repository around it. Two Nones if there is none of this repository."""
    directory = Path(directory)
    while not directory.is_dir():
        directory = directory.parent
    inner = outer = git(directory, "rev-parse", "--show-toplevel")
    while outer and common_dir(outer) != common_dir(SCRIPT.parent):
        outer = git(outer, "rev-parse", "--show-superproject-working-tree")
    return (inner, outer) if outer else (None, None)


def changes_tree(command):
    return bool(CHANGES.search(command) or REDIRECTS.search(command))


def changed_tree(event):
    """The working tree the tool call changes, or None."""
    tool, given = event.get("tool_name"), event.get("tool_input", {})
    if tool in FILE_TOOLS:
        path = Path(event["cwd"], given[FILE_TOOLS[tool]])
        inner, tree = trees_of(path.parent)
        return tree if tree and git(inner, "check-ignore", "-q", str(path)) is None else None
    if tool == "Bash" and changes_tree(given["command"]):
        moved = re.match(r"\s*cd\s+(\"[^\"$`]+\"|'[^']+'|[^\s;&|\"'$`]+)", given["command"])
        directory = Path(moved[1].strip("\"'")).expanduser() if moved else ""
        return trees_of(Path(event["cwd"], directory))[1]
    return None


def answer(**fields):
    print(json.dumps({"hookSpecificOutput": {"hookEventName": "PreToolUse", **fields}}))


def decide(decision, reason):
    answer(permissionDecision=decision, permissionDecisionReason=reason)


def take(tree, session, *args):
    return lock(tree, session, "take", "--agent", "Claude Code", "--task", "not described yet", *args)


def before(event):
    given = event.get("tool_input", {})
    if event.get("tool_name") in FILE_TOOLS and Path(given[FILE_TOOLS[event["tool_name"]]]).name == ".agent-lock":
        return decide("deny", "Use scripts/agent-lock.sh, not an edit, to change the agent lock.")
    if event.get("tool_name") == "Bash":
        for verb, rest in LOCK_COMMAND.findall(given["command"]):
            if event.get("agent_id"):
                return decide("deny", "The agent lock belongs to the main session; a subagent must not change it.")
            if verb == "clear" or "--accept-risk" in rest:
                return decide("ask", "This overrides another agent's lock on the working tree. Is that what you want?")
    tree = changed_tree(event)
    if tree is None:
        return None
    done = take(tree, event["session_id"])
    if done.returncode == 0:
        if "taken: " in done.stdout and not event.get("agent_id"):
            answer(additionalContext=f"You now hold the agent lock of {tree}. Say what you are changing: "
                   'bash scripts/agent-lock.sh update --agent "Claude Code (<model>)" --task "<text>"')
        return None
    if done.returncode == 1:
        return decide("ask", f"Another AI agent is changing {tree}:\n{done.stderr.strip()}\n"
                      "Approve to accept the risk and work in the same tree. Reject to have Claude use a separate worktree.")
    return decide("ask", f"The agent lock of {tree} could not be checked: {done.stderr.strip()}")


def after(event):
    tree = changed_tree(event)
    if tree is not None:
        take(tree, event["session_id"], "--accept-risk")


def end(event):
    for line in (git(SCRIPT.parent, "worktree", "list", "--porcelain") or "").splitlines():
        tree = Path(line.removeprefix("worktree "))
        if line.startswith("worktree ") and (tree / ".agent-lock").exists():
            lock(tree, event["session_id"], "release")


def main():
    event = json.load(sys.stdin)
    name = event["hook_event_name"]
    try:
        {"PreToolUse": before, "PostToolUse": after, "SessionEnd": end}[name](event)
    except Exception as error:
        if name != "PreToolUse":
            raise
        decide("ask", f"The agent lock hook failed ({type(error).__name__}: {error}), so the lock was not checked.")


if __name__ == "__main__":
    main()
