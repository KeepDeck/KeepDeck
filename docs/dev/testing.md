# Testing

What to test, where, and how to run it on a shared machine.

## Proof is not a permanent test

Every fix needs proof: a reproduction, a temporary test, a trace or a before and after. Put it in the pull request. Delete a temporary test unless it earns its place below. No new tests is a normal result for a narrow change.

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
| Something that only appears between the page and the running host: a race, an order, a restart | A host scenario, `*.host.test.ts` |
| A shared rule whose result differs per agent CLI | One case per CLI, with its real declarations |

A host scenario is the most expensive test here. Add one only when a cheaper layer cannot show the mistake.

## How to write it

- **Use real objects.** Replace only the edge that cannot run in a test: the OS or the IPC transport. A mock drifts from what it stands for.
- **Wait for a fact:** a snapshot, a phase, an event. Never for a pause or a side effect.
- **No retries and no raised timeouts.** A test that needs them is built wrong, and a flaky test is fixed, not repeated.
- **No API that exists only for tests.** Build a fresh object with its edges passed in.
- **See it fail once.** For a test that guards something costly, break the rule, watch the test go red, and restore. Others do not need it.

## In review

Whoever asks for a test names the mistake it would catch and why nothing catches it now. A test that does not earn its place is a finding too: delete it, fold it into an existing one, or move it down a layer.

## Running tests

Run the files your change touches, by path, one heavy command at a time:

```sh
pnpm exec vitest run <test files> --maxWorkers=2
cargo test --locked -j 2 -p <crate> -- --test-threads=2
```

CI runs the full suites and the host scenarios on the pull request.
