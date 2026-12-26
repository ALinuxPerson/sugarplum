# GitHub issues and project workflow

How the orchestrator keeps the public [Sugarplum project](https://github.com/orgs/SugarplumProject/projects/1) current. The always-on rules are in [AGENTS.md](../AGENTS.md#github-issues--project).

- **Working**: set the issue **In progress** when you start and reference it in commits (`Refs #n`). Close it (or use `Closes #n`) only after its **Done** test is verified, with a short comment on what ran. Then move issues it was blocking out of **Blocked**.
- **New work or defects**: check for an existing issue first. Give a new one a milestone (`0.1.0 Alpha`, `1.0.0-beta.1`, `After 1.0`; none for unscheduled defects), labels (`goal`, `release-gate`, `bug`, `enhancement`, `documentation`, `parity`, `area:*`, [`repo:*`](#the-repo-labels)), and in the project a Status (Backlog, Ready, In progress, Blocked, Done), Priority (P0 current milestone, P1 next release requirement, P2 the rest), Size and, for goals, Roadmap order. Use sub-issues and "blocked by" for dependencies, and split a goal only when work on it starts.
- **Roadmap changes**: update the matching issues, milestones, order and dependencies in the same task.

## The `repo:*` labels

They say which repository the fix goes in, since all issues are here. `area:*` says which part of the desktop is affected. Every open issue has at least one of each.

- Give an issue every repository that really needs a change. A moved pin, a test run or a routine update of the docs does not count.
- `repo:darling` covers all [our Darling forks](DARLING_FORKS.md).
- Use `repo:unknown` when the cause or the place is not known, instead of guessing. Replace it once it is.
- An audit issue gets the repositories of the audit itself. Its fixes have issues of their own.

## The `parity` label

Use `parity` when Sugarplum's observable behavior differs from Big Sur's, known or suspected, and **Done** means matching Big Sur. It goes alongside `bug` or `enhancement`.

Behavior is **observable** if something outside our code can tell the difference, given the same input and an equivalent setup:

- **A user**: what is on screen, what input does, what gets saved.
- **Unmodified Apple code or any other Mac program**: return values, error codes, replies, events and their fields, order, notifications, shared memory, and side effects such as a window's position. This counts even if no user would notice.

As a test: could a Mac program, or a person using it, tell this apart from Big Sur?

**Known** means there is Big Sur evidence. **Suspected** means the issue names a specific case where the results would differ; a field nobody understands yet is not enough. Audit issues and trackers that collect such differences get the label too.

These do not count:

- **How we get the result**: the Mach relay, our crates, the software readback, Darling's internals. If such a choice leaks out, the leak counts.
- **Values that vary on Big Sur too**: exact window IDs, pids, timestamps. Their rules do count, such as whether IDs are reused.
- **Correct differences in setup**: reporting the real display instead of the reference VM's is parity.
- **Speed alone**, unless it changes the outcome, such as a dropped click or a timeout.
- **Whole features**, which `goal` issues track, and harness or audit tooling.
