# KeepDeck

A desktop **deck for a fleet of coding agents** — launch, watch and control
Claude Code, Codex, Kimi Code and OpenCode sessions side by side in one native
window. The [agent integration guide](docs/agents/README.md) covers launch,
status, team messages and session history for each CLI.

## Install (macOS)

```sh
curl -fsSL https://raw.githubusercontent.com/KeepDeck/KeepDeck/main/install.sh | sh
```

This downloads the latest build for your Mac (Apple Silicon only) and
installs KeepDeck to `/Applications`. The build is unsigned, so the installer
removes the download's quarantine attribute; the app then opens without a
Gatekeeper prompt.

If `/Applications` is unwritable, the installer falls back to
`~/Applications`. To choose another directory, export `KEEPDECK_DEST` before
running it. For a source build, see [Package (macOS)](#package-macos).

## What it does

- **Workspaces** — each owns a working directory and its own set of agent panes.
  Switching workspaces keeps the others' sessions running in the background.
  Rename them, drag to reorder in the rail, collapse the rail.
- **Agent grid** — up to 16 agents per team, each with its own PTY session.
  Add and close agents, maximize one to focus, rename a pane
  (or let it title itself from the terminal), open its directory in VS Code from
  the pane header.
- **Mixed agents** — KeepDeck detects installed CLIs. Choose one per pane.
- **Agent status** — the terminal supports [OSC 7501 program status](docs/agents/program-status.md)
  even in hidden panes. Claude Code, Codex and Kimi Code use it alongside
  their hooks and session records. Other agents can opt in through their plugins.
- **A git worktree per agent** — an agent can run in its own worktree on its own
  branch, created (or attached to an existing one) at spawn through a path
  picker; the pane header shows the branch, and closing the agent offers to
  clean the worktree up. Agents without a worktree just share the workspace
  directory — mixing both in one workspace is fine.
- **Survives restarts** — the deck is saved as you work and restored on launch:
  workspaces, panes, layout. Each pane resumes its own recorded agent session
  natively (`claude --resume`, `codex resume`, `kimi --session`, `opencode -s`). A pane whose
  folder is gone says so and offers a fresh start in the workspace directory.
- **A terminal that behaves** — URLs and file paths are clickable, even across
  wrapped lines. ⌘C copies the real selection; ⌘V pastes text, or a clipboard
  image as a temp-PNG path; dropping a file onto a pane pastes its path;
  programs in a pane can set the clipboard (OSC 52). Shift+Enter inserts a
  newline instead of submitting.
- **Native menu + hotkeys** — ⌘N new workspace, ⌘T new agent, ⌘W close agent,
  ⇧⌘W suspend agent, ⇧⌘M maximize the focused pane,
  ⇧⌘T tasks (while the task board is on).
- **Usage statistics** — the top bar shows provider account limits. Explore
  tokens and cost by model and session for today, the last 7, 30 or 90
  calendar days, or all recorded history. OpenCode reports session usage
  without an account-limit chip.

## Stack

- **Frontend:** Tauri 2 + React + TypeScript + Vite. The terminals are drawn
  natively under the page by a Rust terminal core; its VT emulator,
  `keepdeck-vt`, follows [xterm.js](https://xtermjs.org) 5.5 (see its NOTICE).
- **Backend:** a Rust workspace. `src-tauri` is the Tauri app bridging the core
  to the UI (per-session channels, native menu, durable state); the core lives
  in pure-Rust crates with no Tauri dependency:
  - `keepdeck-pty` — PTY process layer (spawns agents via `portable-pty`;
    their input, their output, their stop signals)
  - `keepdeck-pty-sessions` (`crates/pty/impl`) — the PTY feature: the
    sessions machine, the table of processes, the start boundary, the reader
    and its queue, and the doors
  - `keepdeck-git` — git worktree operations (create, attach, inspect, clean up)
  - [`keepdeck-terminal`](crates/terminal/impl/README.md) — terminal output,
    input, display and facts for the page
  - [`keepdeck-lifecycle`](crates/lifecycle/impl/README.md) — workspace,
    team and pane lifecycle
  - `keepdeck-index` — local SQLite search index over agent sessions
  - `keepdeck-env` — PATH/environment resolution for spawned processes
- **Built-in plugins** under `plugins/` supply per-agent detection, launch
  and resume plans, history readers and status decoders using `packages/plugin-api`.
- macOS first, Linux next, Windows later.

## Develop

```sh
pnpm install        # install frontend deps
pnpm tauri dev      # run the desktop app (compiles the Rust backend)
```

Checks:

```sh
pnpm test           # unit and integration tests (Vitest)
pnpm lint           # ESLint over the source tree (TypeScript typed)
pnpm typecheck      # TypeScript projects, including the app and scripts
pnpm build          # lint, typecheck, build the frontend and check plugin bundles
cargo test --locked --workspace  # Rust tests and IPC type generation
```

For a Rust-only test run on a fresh checkout, run `pnpm build:plugins`
after `pnpm install` to prepare the `dist/plugins` resources required by
the Tauri build. The full `pnpm build` already does this.

## Package (macOS)

Build an installable `.dmg`:

```sh
pnpm build:macos    # → target/release/bundle/dmg/KeepDeck_<version>_<arch>.dmg
```

It builds the release `.app` with Tauri, then assembles a plain
drag-to-Applications disk image with `hdiutil`. This is **headless-safe**: it
deliberately skips Tauri's styled-dmg step, whose AppleScript needs macOS
*Automation → Finder* permission and otherwise fails in CI / non-interactive
shells with `Not authorised to send Apple events to Finder. (-1743)`.

- `./build-macos.sh --styled` — use Tauri's prettier dmg instead (run from a
  Terminal that's been granted Automation → Finder).
- `./build-macos.sh --target universal-apple-darwin` — extra args pass through
  to `tauri build` (needs the rustup targets installed).

The build is **unsigned** unless you export `APPLE_SIGNING_IDENTITY` (plus
`APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID` to notarize). An unsigned app
runs locally after clearing quarantine:
`xattr -dr com.apple.quarantine /Applications/KeepDeck.app`.

## License

Apache-2.0 — see [LICENSE](LICENSE).
