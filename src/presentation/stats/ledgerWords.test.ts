import { describe, expect, it } from "vitest";
import { statusOf } from "./ledgerStatus.testSupport";
import { ledgerNotice } from "./ledgerWords";

describe("what a reader has to know beside the usage figures", () => {
  it("is nothing while the ledger works", () => {
    expect(ledgerNotice(statusOf(), false)).toBeNull();
  });

  it("is why new usage is not saved, and how much waits", () => {
    expect(ledgerNotice(statusOf({ trouble: { code: "full" }, delayed: 3 }), false)).toBe("New usage is not being saved: the disk is full. 3 reports are waiting to be added.");
    expect(ledgerNotice(statusOf({ delayed: 1 }), false)).toBe("1 report is waiting to be added.");
  });

  it("names the copies that are there when the store is gone", () => {
    expect(ledgerNotice(statusOf({ trouble: { code: "gone", copies: "usage.sqlite.1.bak" } }), true)).toContain(
      "copies of it are there: usage.sqlite.1.bak. Those that can be used are under Backups, each with the command that brings it back. To start",
    );
  });

  it("sends nobody to the backups of a store that is gone while none can be used", () => {
    expect(ledgerNotice(statusOf({ trouble: { code: "gone", copies: "usage.sqlite.damaged.1.bak" } }), false)).toContain(
      "copies of it are there: usage.sqlite.damaged.1.bak. To start with an empty history instead",
    );
  });

  it("is why there is no backup, with the room it needs", () => {
    expect(ledgerNotice(statusOf({ limited: { code: "space", needed: 400_000_000, free: 120_000_000 } }), false)).toContain("it needs 0.40 GB and 0.12 GB is free.");
  });

  it("is how much no figure holds", () => {
    expect(ledgerNotice(statusOf({ heldBack: 1 }), false)).toBe("1 entry could not be counted and is kept aside.");
  });
});
