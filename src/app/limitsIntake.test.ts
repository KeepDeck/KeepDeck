import { describe, expect, it, vi } from "vitest";
import type { AccountUsage } from "@keepdeck/plugin-api";

vi.mock("../ipc/log", () => ({ log: { warn: vi.fn() } }));
import { log } from "../ipc/log";
import { claimOf, createLimitsIntake } from "./limitsIntake";

const account: AccountUsage = { kind: "reported", windows: [], reportedAt: 5, sourcePaneId: "" };
const from = { agent: "claude", pane: "pane-1", replay: false, takenAt: 4 };
const activity = { sessionId: "s-1", costUsd: 1.5, apiDurationMs: 900 };

describe("claimOf", () => {
  it("says what proves the claim: nothing needed, nothing given, or the session's counters", () => {
    expect(claimOf({ account }, from)).toEqual({ ...from, account, witness: { kind: "notNeeded" } });
    expect(claimOf({ account, accountActivity: null }, from)?.witness).toEqual({ kind: "missing" });
    expect(claimOf({ account, accountActivity: activity }, from)?.witness).toEqual({ kind: "seen", session: "s-1", costUsd: 1.5, apiMs: 900 });
  });

  it("hands on counters without an account: they say what was seen of the session before", () => {
    expect(claimOf({ account: null, accountActivity: activity }, from)).toMatchObject({ account: null, witness: { kind: "seen" } });
  });

  it("is none for a report that says nothing of the limits", () => {
    expect(claimOf({ account: null }, from)).toBeNull();
    expect(claimOf({ account: null, accountActivity: null }, from)).toBeNull();
  });
});

describe("the intake", () => {
  it("hands claims and panes that start over to the limits, and says what did not arrive", async () => {
    const doors = { claim: vi.fn(() => Promise.resolve()), anew: vi.fn(() => Promise.reject(new Error("gone"))) };
    const intake = createLimitsIntake(doors);
    const claim = claimOf({ account }, from);
    if (claim) intake.claim(claim);
    intake.anew("pane-1");
    expect([doors.claim.mock.calls, doors.anew.mock.calls]).toEqual([[[claim]], [["pane-1"]]]);
    await vi.waitFor(() => expect(vi.mocked(log.warn)).toHaveBeenCalledWith("web:limits", expect.stringContaining("pane-1")));
    expect(vi.mocked(log.warn)).toHaveBeenCalledTimes(1);
  });
});
