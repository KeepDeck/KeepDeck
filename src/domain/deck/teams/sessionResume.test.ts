import { describe, expect, it } from "vitest";
import { teamJournalLanes } from "./sessionResume";

describe("teamJournalLanes — the workspace's recorded sessions, split by where they ran", () => {
  it("puts the team directory's first, newest first, and keeps every other one for the other lane", () => {
    const record = (sessionId: string, cwd: string, boundAt: string) =>
      ({ agent: "claude", sessionId, cwd, boundAt, state: "closed", endedAt: boundAt }) as const;
    const journal = {
      "ws-1": [record("old", "/repo/wt/", "2026-01-01"), record("other", "/repo", "2026-01-03"), record("new", "/repo/wt", "2026-01-02")],
    };
    const lanes = teamJournalLanes(journal, "ws-1", "/repo/wt");
    expect(lanes.own.map((r) => r.sessionId)).toEqual(["new", "old"]);
    expect(lanes.other.map((r) => r.sessionId)).toEqual(["other"]);
  });
});
