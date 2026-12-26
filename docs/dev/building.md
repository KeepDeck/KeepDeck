# Building

How to run KeepDeck from source, check it and package it.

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
  - [`keepdeck-terminal`](../../crates/terminal/impl/README.md) — terminal output,
    input, display and facts for the page
  - [`keepdeck-lifecycle`](../../crates/lifecycle/impl/README.md) — workspace,
    team and pane lifecycle
  - `keepdeck-index` — local SQLite search index over agent sessions
  - `keepdeck-env` — PATH/environment resolution for spawned processes
- **Built-in plugins** under `plugins/` supply per-agent detection, launch
  and resume plans, history readers and status decoders using `packages/plugin-api`.
