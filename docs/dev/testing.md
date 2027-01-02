# Testing

What to test, where, and how to run it on a shared machine.

## Proof is not a permanent test

Every fix needs proof: a reproduction, a temporary test, a trace or a before and after. Put it in the pull request. Delete a temporary test unless it earns its place below. No new tests is a normal result for a narrow change.

Review each finished behavior before dependent work starts. A review alone does not require a new build or test run. For each fix, choose the smallest proof that catches the failure. Keep the required checks for costly mistakes and for delivery.

## What earns a permanent test

Both must hold:

1. It catches a realistic mistake that types, lint and the existing tests miss.
2. An ordinary user would hit the mistake and we would stop to fix it, **or** it guards something costly:
   - lost or corrupted data, migrations, old formats;
   - an agent or a process lost, stuck or stopped wrongly;
   - git and worktrees;
   - secrets and permissions;
   - the protocol with an agent CLI;
   - the order of a machine's steps.

Leave out what types already guarantee, calls mirrored through a mock, props that reach the markup, copy, order and spacing, and a second row that takes the branch of the first.

## Where it goes

- **One rule, one test, at the lowest layer that shows the mistake.** Do not repeat it for the wrapper, the component and the host.
- **Extend before you add.** Add a row or an assertion to the test that already covers the behaviour.

| What can break | Where to test it |
|---|---|
| A rule | The machine's plain `update` and `work` |
| A timer, a late result, the order of steps | The runtime, under tokio's paused time |
| Storage, git, a process | The real thing: a temporary database, repository or process |
| A link between two machines | Both machines running, when the link itself can break |
| What to show and in what words | The presentation function |
| Something only macOS does: drawing, banners, the window | A Rust test beside the code for macOS, listed in `scripts/ci-mac.mjs` |
| Something that only appears between the page and the running host: a race, an order, a restart | A host scenario, `*.host.test.ts` |
| A shared rule whose result differs per agent CLI | One case per CLI, with its real declarations |

A host scenario is the most expensive test here. Add one only when a cheaper layer cannot show the mistake.

## How to write it

- **Use real objects.** Replace only the edge that cannot run in a test: the OS or the IPC transport. A mock drifts from what it stands for.
- **Wait for a fact:** a snapshot, a phase, an event. Never for a pause or a side effect.
- **Ask only when the machine can answer.** It refuses an agent that is still being made, until the deck is saved. In a host scenario bring agents up with `agentUp` or `memberUp`, and wait for `settled()` before the next intent.
- **No retries and no raised timeouts.** A test that needs them is built wrong, and a flaky test is fixed, not repeated.
- **No API that exists only for tests.** Build a fresh object with its edges passed in.
- **See it fail once.** For a test that guards something costly, break the rule, watch the test go red, and restore. Others do not need it.

## Two systems

The app ships for macOS; its tests run on Linux.

- **A test passes on both.** Do not lean on what one of them happens to do: `/tmp` is a link only on macOS, and `/bin/sh` is another shell on Linux.
- **What only a Mac can run** stands behind `cfg(target_os = "macos")`, beside the code it tests, and is listed in `scripts/ci-mac.mjs`. A unit test fails when the list misses it.
- **Do not skip a host scenario off macOS:** it would run nowhere. Those that need a live agent CLI are run by hand.

## In review

Whoever asks for a test names the mistake it would catch and why nothing catches it now. A test that does not earn its place is a finding too: delete it, fold it into an existing one, or move it down a layer.

## Git client scenarios

Use `gitClientFixture()` from `scripts/gitClient.test-support.mjs` with a Git
build that supports SHA-256 repositories. Pass a smaller positive commit count
for routine tests. The default builds 10,000 first-parent commits with merges.

The fixture creates a temporary home, a bare local remote and two clones.
`work` is one commit ahead and one behind with staged and unstaged edits to
the same file. `peer` made the incoming commit. Linked worktrees `conflict`
and `detached` share refs with `work`. The first has an unfinished merge
in both search files. `empty` and `sha256` are independent repositories.

Pass `fixture.env` as the entire environment of any child under test.
`fixture.git(cwd, ...args)` trims trailing whitespace. Read stdout as a
buffer for exact file bytes. Always call `fixture.cleanup()` in `finally`
after child processes have exited. It removes the whole temporary tree.

## Running tests

Run the files your change touches, by path, one heavy command at a time:

```sh
pnpm exec vitest run <test files> --maxWorkers=2
cargo test --locked -j 2 -p <crate> -- --test-threads=2
```

## What CI runs

CI reads the files a pull request changes and runs what they can break: the jobs, and in them the tests. A skipped job is normal.

| The change | What runs |
|---|---|
| Documents | Nothing |
| Unit tests, the pipeline | Lint, types, the unit tests it can break |
| Styles, and plugins the host suite does not load | The same, and the frontend build |
| The page, host scenarios | The same, and the host scenarios it can break |
| Rust, a manifest, a type on the wire | The same, every host scenario, and the crates it can break |
| Code for macOS | Also a Mac: clippy, and the tests for macOS of the crates changed |

- **A page test** runs when it imports a changed file, however far. A unit test that reads files from disk always runs. A new test file needs no list.
- **A crate** is checked when it changed, when its sources name a changed file, or when it depends on such a crate.
- **What the analysis does not understand runs everything.**

Everything but the last row runs on Linux. The merge queue and a release run all of it there. A push to `main` runs no tests: the queue has checked that very commit. It only keeps the caches pull requests build from (`main.yml`). A release also runs every test for macOS on the Mac that builds it.

The rules are in `scripts/ci-changes.mjs`, `scripts/ci-tests.mjs`, `scripts/ci-rust.mjs` and `scripts/ci-mac.mjs`. A file no rule names runs everything.
