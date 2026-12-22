@AGENTS.md

## Agent Roles for Claude Models

The roles and the handoff rules are in [AGENTS.md](AGENTS.md#agent-roles-orchestrator--coder). Pick yours by the model running the main session:

- **Claude Sonnet** is the main session: it plays both roles. Write code inline. Do **not** spawn a code-writing subagent.
- **Any other Claude model** (for example Opus or Fable) is the main session: it acts as orchestrator and delegates code writing to **one** reused Sonnet subagent. Reuse that subagent for follow-ups instead of spawning a new one.
