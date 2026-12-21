/**
 * Every unit test runs as it would on a clean machine, not in the KeepDeck
 * pane whose shell started it. A pane hands its programs the variables that
 * wire them to the deck — `KEEPDECK_BRIDGE`, `OPENCODE_KEEPDECK_CHANNEL` and
 * their kin — and code under test reads the same names: an inherited channel
 * sent the OpenCode plugin down its shared-server path, and its tests waited
 * for a doorbell that path never installs. Cleared here (the vitest setup
 * file, vite.config.ts); a test that needs one sets it itself. The opt-ins
 * for live programs, `KEEPDECK_TEST_*`, are the runner's and stay.
 */
const FROM_A_PANE = /^(OPENCODE_)?KEEPDECK_/;
const RUNNERS = /^KEEPDECK_TEST_/;

for (const name of Object.keys(process.env)) {
  if (FROM_A_PANE.test(name) && !RUNNERS.test(name)) delete process.env[name];
}

export {};
