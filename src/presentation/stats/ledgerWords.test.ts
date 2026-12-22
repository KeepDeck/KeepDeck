import { describe, expect, it } from "vitest";
import type { UsageFiles } from "../../ipc/generated/usage/UsageFiles";
import type { UsageFileTrouble } from "../../ipc/generated/usage/UsageFileTrouble";
import { statusOf } from "./ledgerStatus.testSupport";
import { ledgerNotice, noAwardsWords } from "./ledgerWords";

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

  it("is what is wrong with each small file beside the history, and where a damaged one is kept", () => {
    const said = (files: Partial<UsageFiles>) => ledgerNotice(statusOf({ files: { awards: null, digest: null, activity: null, ...files } }), false);
    const codes: UsageFileTrouble[] = [{ code: "unreadable" }, { code: "notWritten" }, { code: "noCopy" }, { code: "damaged", keptAs: "x.unreadable.bak" }];
    const awards = codes.map((trouble) => said({ awards: trouble }));
    expect(new Set(awards).size).toBe(4);
    expect(awards[1]).toBe("New achievements are not being saved: achievements.json could not be written. KeepDeck tries again by itself.");
    expect(awards[2]).toMatch(/^Your achievements are saved, but/);
    for (const file of ["awards", "digest", "activity"] as const) {
      expect(said({ [file]: codes[3] })).toContain("is kept as x.unreadable.bak");
    }
    expect(said({ digest: codes[0], activity: codes[0] })).toMatch(/digest\.json could not be read.*activity\.json could not be read/);
  });
});

describe("what is said in place of the achievements", () => {
  it("is why they cannot be read, and nothing while they are only not there yet", () => {
    const awards = (trouble: UsageFileTrouble | null) => statusOf({ files: { awards: trouble, digest: null, activity: null } });
    expect(noAwardsWords(awards({ code: "unreadable" }))).toMatch(/^Your achievements could not be read/);
    expect([noAwardsWords(null), noAwardsWords(awards(null)), noAwardsWords(awards({ code: "notWritten" }))]).toEqual([null, null, null]);
  });
});
