<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="96" height="96" alt="KeepDeck logo">

# KeepDeck

**The ADE where coding agents work as a team**

KeepDeck is an open-source agentic development environment (ADE) for macOS. Run Claude Code, Codex, Kimi Code and OpenCode side by side, give them roles, and they hand each other work, review it and come back to you when it's done

macOS 14+ · Apple Silicon · [Releases](https://github.com/KeepDeck/KeepDeck/releases) · [keepdeck.ai](https://keepdeck.ai)

<img src="docs/images/team.png" width="880" alt="A KeepDeck team at work: a Claude Code lead, a Claude Code and a Kimi Code implementer and an OpenCode reviewer, each on its own task">

</div>

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/KeepDeck/KeepDeck/main/install.sh | sh
```

The app isn't signed yet, so the script clears the macOS quarantine flag for you. Linux is next

## What you get

- **Teams with roles.** A lead splits the work, implementers build, reviewers check, and they write to each other directly
- **A task board.** See who is on what, what is blocked and what waits for review
- **The real CLIs.** Every pane runs the tool you already use, with your login and settings. Mix all four on one team
- **A branch for every team.** Each can work in its own git worktree, so teams stay out of each other's way
- **Sessions that survive a restart.** Quit whenever you like, and every agent resumes its own conversation
- **Usage and limits.** Tokens and cost by model and session, with your account limits in the top bar
- **Shared skills and MCP servers.** Add one once, and new agents get it whichever CLI they run
- **Achievements.** Run 40 sessions in a day to earn Hive Mind 🐝, or put a billion tokens through a single one and meet the White Whale 🦭, and many more!

<img src="docs/images/task-board.png" width="880" alt="The task board: tasks grouped by status, with one open to show its brief and the comments the agents left on it">

[Git in KeepDeck](docs/git.md) · [From workspaces to projects](docs/projects-migration.md) · [Build from source](docs/dev/building.md) · [Agent integrations](docs/agents/README.md) · [Apache-2.0](LICENSE)
