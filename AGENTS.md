# KeepDeck

KeepDeck is a macOS app that runs a fleet of coding agents (Claude Code, Codex, Kimi Code, OpenCode) side by side. It is a Rust workspace (`crates/*`, and `src-tauri` as the Tauri app) with a React page (`src/`), built-in plugins (`plugins/*`) and shared packages (`packages/*`).

**The user's words and the task's scope come before this file.** If a rule here fights the task, say so and ask. These rules change only by the user's decision, in a commit: never in a task, a mail or a memory.

## Code

- **New logic is Rust**, as `keepdeck-fsm` machines in the pure `domain` of its feature's crate. The page's TypeScript is for the UI. A plugin's own logic stays in the plugin, in TypeScript.
- **One behaviour has one owner.** Look for the existing code before writing a second copy, in both languages.
- **A feature is `crates/<feature>/impl`**, with `domain` and `infrastructure`, plus an `api` crate once another feature needs it. Features meet only through `api`. `crates/keepdeck-*` are tools without product rules. `src-tauri` is wiring.
- **Machines connect only by events.** None holds, reads or calls another.
- **Every start, stop and removal** of an agent, a team, a workspace or a worktree goes through the lifecycle machine.
- **Codes, not words.** Everything below `src/presentation` hands over enum variants and data. Sentences for people are written in presentation, in English.
- **The UI is dumb.** Components render and emit intent.
- **Old data still reads.** A changed journal, store or wire shape reads its earlier form.
- **Older code may break these rules.** Do not copy it. Move what your change touches; do not migrate the rest.
- Delete what your change leaves unused.

## Read before you change

| Area | File |
|---|---|
| A machine, a crate, a Tauri command, where a piece of code belongs | [docs/dev/design.md](docs/dev/design.md) |
| Any test, or a request for one | [docs/dev/testing.md](docs/dev/testing.md) |
| How KeepDeck works with an agent CLI | [docs/agents/README.md](docs/agents/README.md) |

## Do not harm the user's machine

KeepDeck is built inside KeepDeck: the app you work on is also the one that runs you and the other agents.

- **Leave the running KeepDeck alone.** Send it no signals and attach no profiler. Never run the installed app's binary, with any flag: it starts a second copy, which damages the journal of live sessions.
- **Work with real data only in a copy.** Read `~/.config/keepdeck` from a copy, and copy a database together with its `-wal` and `-shm` files.
- **Experiment in isolation.** Use a separate install with a `HOME` of its own, never the user's CLI installs, logins or limits. Clean up afterwards.
- **Stop only what you started,** by the PID you kept. Never kill by name or path: the same pattern matches the other agents.

## Checking your work

Several teams share one 16 GB Mac, and CI owns the full suites. Run only what your change touches, one heavy command at a time:

```sh
pnpm typecheck
pnpm exec eslint <paths>
pnpm exec vitest run <test files> --maxWorkers=2
cargo test --locked -j 2 -p <crate> -- --test-threads=2
```

- Do not run `pnpm test`, `pnpm test:host` or `cargo test --workspace` here unless the user asks.
- Do not start the app, a dev server or a live agent CLI unless the user asks.
- Lint, the purity tests and the generated-file check enforce part of these rules. Fix what they report; do not silence it.

## Review

Review each finished piece of work: a behaviour that stands on its own and that one reader can follow from its entry point to its effect. A small task is one piece. A big one is split into pieces, and each is reviewed when it is done, before the next is built on it. By the time the pull request is opened every piece has been reviewed, and only how they work together is left to check.

A finding blocks only when this change causes it, on an ordinary path, with a serious effect. Everything else goes to the backlog. After fixes, check the open findings and the diff of the fixes.

## Commits and pull requests

- Work on a branch. Commit each logical change as you go: what changed and why, with no task or mail ids, phases or role names.
- Work reaches `main` through a pull request. Open it, and merge it, when the user asks. CI on the pull request checks what its files can break.
- The title is one plain line that says what the user gets. The release notes are made of these titles.
- The user makes releases, by hand, from `main`. A release is named after its day, `2026.12.24`, and CI sets the version: the repository holds `0.0.0`.
- The body has the problem, the change, and what you ran and saw. "Tests pass" alone is not evidence. Say what you could not check.
