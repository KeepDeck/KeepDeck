import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import type { UsageCall } from "@keepdeck/plugin-api";
import { claudeSubagentDirectory, claudeUsageWatches, normalizeClaudeStatusline } from "./usage";

/**
 * A made-up claude session, from its files to its calls: this side of it.
 *
 * What the app's reader passes on of those files, following this plugin's
 * declaration, is in `reads.json`, and its Rust half
 * (`src-tauri/src/session_tail/claude_session_tests.rs`) is held to exactly
 * that. Here the same reports are read, so neither side is tested against its
 * own idea of the other.
 */
interface Read {
  readonly what: string;
  readonly passedOn: readonly { readonly report: unknown; readonly calls: readonly UsageCall[] }[];
}

const { reads }: { reads: Read[] } = JSON.parse(
  readFileSync(fileURLToPath(new URL("../conformance/reads.json", import.meta.url)), "utf8"),
);

/** When the page hears a report: no call may be dated by it, only a total at
 * the end of a file was written by then. */
const HEARD_AT = Date.parse("2026-03-05T00:00:00Z");

describe("a claude session, as the app's reader passes it on", () => {
  /** The reader's test follows the files by what stands there, so a changed
   * declaration has to go through it too. */
  it("is followed by this plugin's declaration", async () => {
    const path = "made-up.jsonl";
    const tail = { path, siblings: claudeSubagentDirectory(path), watches: claudeUsageWatches };
    await expect(`${JSON.stringify(tail, null, 2)}\n`).toMatchFileSnapshot("../conformance/tail.json");
  });

  it.each(reads)("$what", ({ passedOn }) => {
    const told = passedOn.map(({ report }) => normalizeClaudeStatusline(report, HEARD_AT));
    expect(told).toEqual(passedOn.map(({ calls }) => ({ account: null, pane: null, calls })));
  });

  /** What the ledger books of these calls is held by its own test
   * (`crates/usage/impl/tests/booked/claude_plugin.rs`). */
  it("is told of so that a killed process can be seen", () => {
    const { passedOn }: Read = JSON.parse(readFileSync(fileURLToPath(new URL("../conformance/killed.json", import.meta.url)), "utf8"));
    expect(passedOn.map(({ report }) => normalizeClaudeStatusline(report, HEARD_AT)?.calls)).toEqual(passedOn.map(({ calls }) => calls));
  });
});
