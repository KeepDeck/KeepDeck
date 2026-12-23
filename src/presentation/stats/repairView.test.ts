import { describe, expect, it } from "vitest";
import type { UsageRepairNotNow } from "../../ipc/generated/usage/UsageRepairNotNow";
import type { UsageRepairOutcome } from "../../ipc/generated/usage/UsageRepairOutcome";
import { picksOf, REPAIR, repairLink, repairNotice, repairView, tickedOffers, type RepairAttempt } from "./repairView";
import { HALF_PAST_TWO, repairRow, repairsOf } from "./repairView.testSupport";

const ALL: ReadonlySet<string> = new Set();
const OTHER = { agent: "claude", id: "ffffffff-1111-2222-3333-444455556666" };

const viewOf = (repairs: Parameters<typeof repairView>[0], last: RepairAttempt | null = null, unticked = ALL) => repairView(repairs, last, unticked, false);

describe("the line that leads to what was counted twice", () => {
  it("counts sessions, not lines, and says by how much they are too high", () => {
    expect(repairNotice(repairsOf({ offered: [repairRow(), repairRow({ model: "anthropic/b" })] }))).toBe("1 session was counted too high by 3k tokens with cache reads.");
    expect(repairNotice(repairsOf({ offered: [repairRow(), repairRow({ session: OTHER })] }))).toBe("2 sessions were counted too high by 3k tokens with cache reads.");
  });

  it("speaks of cache reads only where the lines hold some, and so does the total", () => {
    const without = repairsOf({ offered: [repairRow({ tokens: { output: 500 } })] });
    expect(repairNotice(without)).toBe("1 session was counted too high by 500 tokens.");
    expect(viewOf(without)).toMatchObject({ total: "Together 500 tokens, ≈$0.25", totalNote: null });
    const both = repairsOf({ offered: [repairRow({ session: OTHER, tokens: { output: 500 } }), repairRow()] });
    expect(viewOf(both).totalNote).toBe(REPAIR.cacheReads);
    // Of the lines with a tick, as the total is.
    expect(viewOf(both, null, new Set([viewOf(both).offered[1]?.key ?? ""])).totalNote).toBeNull();
  });

  it("adds up every class the lines tell, both kinds of cache writes among them, and no reasoning beside the output", () => {
    const tokens = { input: 1_000, output: 2_000, reasoning: 500, cacheRead: 4_000, cacheWrite: 8_000, cacheWrite1h: 16_000 };
    expect(repairNotice(repairsOf({ offered: [repairRow({ tokens })] }))).toBe("1 session was counted too high by 31k tokens with cache reads.");
  });

  it("is not there while nothing is to decide", () => {
    expect(repairNotice(null)).toBeNull();
    expect(repairNotice(repairsOf({ decided: [{ id: 1, decision: "applied", row: repairRow() }] }))).toBeNull();
  });

  it("leads to what was decided or could not be checked, once something was", () => {
    expect([repairLink(null), repairLink(repairsOf({ offered: [repairRow()] }))]).toEqual([null, null]);
    expect(repairLink(repairsOf({ unchecked: [{ session: OTHER, why: ["notHeld"] }] }))).toBe("Usage counted twice");
    expect(repairLink(repairsOf({ decided: [{ id: 1, decision: "kept", row: repairRow() }] }))).toBe("Usage counted twice (1)");
  });
});

describe("a line to decide on", () => {
  it("says where it is, what each class falls by, what it costs less and why", () => {
    const [line] = viewOf(repairsOf({ offered: [repairRow()] })).offered;
    expect(line).toMatchObject({
      name: "0a1b2c3d… · Docs",
      about: "Jul 20, 2026, 14:30–14:45 · Claude Opus 5.6",
      ticked: true,
      classes: [
        { label: "Input", now: "100", after: "100", less: "0" },
        { label: "Output", now: "900", after: "400", less: "−500" },
        { label: "Cache reads", now: "2.5k", after: "1.5k", less: "−1k" },
      ],
      cost: "≈$0.25 less",
      why: "These 12 calls were counted twice.",
    });
  });

  it("ends when the row says so, however long that is", () => {
    const [line] = viewOf(repairsOf({ offered: [repairRow({ end: HALF_PAST_TWO + 20 * 60_000 })] })).offered;
    expect(line?.about).toContain("14:30–14:50");
  });

  it("does without what is not known", () => {
    const [line] = viewOf(repairsOf({ offered: [repairRow({ costUsd: null, place: null, modelName: null, run: { firstAt: 1, lastAt: 1, calls: 1 } })] })).offered;
    expect(line).toMatchObject({ name: "0a1b2c3d…", cost: null, why: "This call was counted twice." });
    expect(line?.about).toContain("· Unknown model");
  });

  it("adds both kinds of cache writes up", () => {
    const row = repairRow({ tokens: { cacheWrite: 10, cacheWrite1h: 20 }, booked: { cacheWrite: 40, cacheWrite1h: 60 } });
    expect(viewOf(repairsOf({ offered: [row] })).offered[0]?.classes).toEqual([{ label: "Cache writes", now: "100", after: "70", less: "−30" }]);
  });

  it("adds up what has a tick, and hands over nothing else", () => {
    const repairs = repairsOf({ offered: [repairRow(), repairRow({ session: OTHER, costUsd: null })] });
    const all = viewOf(repairs);
    expect(all.total).toBe("Together 3k tokens with cache reads, ≈$0.25+");
    const without = new Set([all.offered[1]?.key ?? ""]);
    expect(viewOf(repairs, null, without)).toMatchObject({ total: "Together 1.5k tokens with cache reads, ≈$0.25", offered: [{ ticked: true }, { ticked: false }] });
    const { session, model, quarter, tokens } = repairRow();
    expect(picksOf(tickedOffers(repairs, without))).toEqual([{ kind: "offered", session, model, quarter, tokens }]);
    expect(viewOf(repairs, null, new Set(all.offered.map(({ key }) => key))).total).toBeNull();
  });

  it("is another line once its figures changed: its tick is back", () => {
    const { key } = viewOf(repairsOf({ offered: [repairRow()] })).offered[0] ?? { key: "" };
    const changed = repairsOf({ offered: [repairRow({ tokens: { output: 501 } })] });
    expect(viewOf(changed, null, new Set([key])).offered[0]?.ticked).toBe(true);
  });
});

describe("what was decided", () => {
  it("can be put back when it was taken out, and be taken out when it was not", () => {
    const decided = (["applied", "kept", "undone"] as const).map((decision, id) => ({ id, decision, row: repairRow() }));
    expect(viewOf(repairsOf({ decided })).decided.map(({ state, amount, action }) => [state, amount, action.label, action.undoes])).toEqual([
      ["Taken out", "1.5k tokens with cache reads, ≈$0.25", "Undo", true],
      ["Kept as it was", "1.5k tokens with cache reads, ≈$0.25", "Apply", false],
      ["Put back", "1.5k tokens with cache reads, ≈$0.25", "Apply", false],
    ]);
  });
});

describe("what became of the last decision", () => {
  const { session, model, quarter, tokens } = repairRow();
  const pick = { kind: "offered" as const, session, model, quarter, tokens };
  const said = (did: RepairAttempt["did"], outcome: UsageRepairOutcome | null) => viewOf(repairsOf(), { did, outcome }).outcome;
  const decided = (done: number[], notDone: Extract<UsageRepairOutcome, { kind: "decided" }>["notDone"] = [], copy: string | null = null) =>
    ({ kind: "decided", done, notDone, copy }) satisfies UsageRepairOutcome;

  it("is how many were done, and the name of the backup", () => {
    expect(said("apply", decided([1, 2], [], "usage.sqlite.7.bak"))).toEqual({
      text: "2 entries taken out of your statistics. The backup from before is usage.sqlite.7.bak.",
      failed: false,
      left: [],
    });
    expect(said("keep", decided([1]))?.text).toBe("1 entry kept as it was.");
    expect(said("undo", decided([1]))?.text).toBe("1 entry put back.");
  });

  it("is why a line stayed", () => {
    const outcome = said("apply", decided([], [{ pick, why: { code: "changed" } }, { pick: { kind: "decided", id: 3 }, why: { code: "notHeld" } }]));
    expect(outcome).toEqual({
      text: "Nothing was changed.",
      failed: true,
      left: [
        "0a1b2c3d…: It changed in the meantime. What is still counted twice there is listed again.",
        "The history no longer holds that much there.",
      ],
    });
  });

  it("says that nothing was changed only where that is known", () => {
    const notNow = (why: UsageRepairNotNow) => said("apply", { kind: "notNow", why })?.text ?? "";
    expect(notNow({ code: "noCopy", copy: { code: "unsound" } })).toBe("Nothing was changed, because no backup could be made: the copy was not the same as the original.");
    expect(notNow({ code: "trouble", trouble: { code: "busy" } })).toContain("Nothing was changed: another program is using the file");
    expect(notNow({ code: "noCopy", copy: { code: "space", needed: 400_000_000, free: 120_000_000 } })).toContain("it needs 0.40 GB and 0.12 GB is free.");
    expect(notNow({ code: "stopped" })).toContain("Nothing was changed");
    expect(notNow({ code: "unheard", trouble: { code: "full" } })).toBe(
      "KeepDeck does not know yet whether this was carried out: the disk is full. The list shows it once your usage history can be used again.",
    );
    expect(said("apply", null)?.text).toContain("does not know");
  });
});

describe("what else the screen says", () => {
  it("is that it still looks, before it says that there is nothing", () => {
    expect(viewOf(null).note).toBe(REPAIR.checking);
    expect(viewOf(repairsOf({ checking: true, offered: [repairRow()] })).note).toBe(REPAIR.checking);
    expect(viewOf(repairsOf()).note).toBe(REPAIR.nothing);
    expect(viewOf(repairsOf({ offered: [repairRow()] })).note).toBeNull();
  });

  it("is how many sessions could not be checked, once for each reason they share", () => {
    const { session } = repairRow();
    expect(viewOf(repairsOf({ unchecked: [{ session, why: ["notOneRun", "noTotal"] }, { session: OTHER, why: ["notHeld", "notInFile"] }] })).unchecked).toEqual([
      "2 sessions: the extra usage does not match one run of calls.",
      "1 session: the agent's own file of the session is gone or does not match the history.",
    ]);
  });
});
