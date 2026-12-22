# GitHub issues and project workflow

How the orchestrator keeps the private [Sugarplum project](https://github.com/users/ALinuxPerson/projects/13) current. The always-on rules are in [AGENTS.md](../AGENTS.md#github-issues--project).

- **Working**: set the issue **In progress** when you start and reference it in commits (`Refs #n`). Close it (or use `Closes #n`) only after its **Done** test is verified, with a short comment on what ran. Then move issues it was blocking out of **Blocked**.
- **New work or defects**: check for an existing issue first. Give a new one a milestone (`0.1.0 Alpha`, `1.0.0-beta.1`, `After 1.0`; none for unscheduled defects), labels (`goal`, `release-gate`, `bug`, `enhancement`, `documentation`, `area:*`), and in the project a Status (Backlog, Ready, In progress, Blocked, Done), Priority (P0 current milestone, P1 next release requirement, P2 the rest), Size and, for goals, Roadmap order. Use sub-issues and "blocked by" for dependencies, and split a goal only when work on it starts.
- **Roadmap changes**: update the matching issues, milestones, order and dependencies in the same task.
