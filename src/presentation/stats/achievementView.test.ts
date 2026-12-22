import { describe, expect, it } from "vitest";
import type { UsageTierStands } from "../../ipc/generated/usage/UsageTierStands";
import { achievementCardView, achievementSections, rimDrift, rimPhase, wearsEmbers } from "./achievementView";
import { awardOf, awardsTold, WON_AT } from "./awards.testSupport";

const WON: UsageTierStands = { kind: "won", at: WON_AT };
const card = (stands: UsageTierStands) => achievementCardView({ award: awardOf("sessions", 25, { rarity: "rare" }), stands }, { value: 10, cacheReads: null });

describe("wearsEmbers", () => {
  it("lights an earned legendary alone, never the promise of one", () => {
    expect(wearsEmbers({ rarity: "legendary" }, WON)).toBe(true);
    expect(wearsEmbers({ rarity: "legendary" }, { kind: "next" })).toBe(false);
    expect(wearsEmbers({ rarity: "epic" }, WON)).toBe(false);
  });
});

describe("the rim's per-badge numbers", () => {
  const ids = ["tokens-25000000", "tokens-50000000", "tokens-100000000", "sessions-10", "streak-7"];

  it("are the same for a badge every time — derived, never rolled", () => {
    for (const id of ids) {
      expect(rimDrift(id)).toBe(rimDrift(id));
      expect(rimPhase(id)).toBe(rimPhase(id));
    }
  });

  it("keep the pace within its drift of the level's, and the start within one turn", () => {
    for (const id of ids) {
      expect(Math.abs(rimDrift(id) - 1)).toBeLessThanOrEqual(0.05);
      expect(rimPhase(id)).toBeGreaterThanOrEqual(0);
      expect(rimPhase(id)).toBeLessThan(1);
    }
  });

  it("set badges that differ only in their tail apart", () => {
    const phases = ids.map(rimPhase);
    expect(new Set(phases).size).toBe(ids.length);
    // A badge's pace says nothing about where its light starts.
    expect(ids.map(rimDrift).map((drift) => (drift - 0.95) / 0.1)).not.toEqual(phases);
  });
});

describe("achievementCardView", () => {
  it("says when an earned badge was earned, on the card and in its tip", () => {
    expect(card(WON)).toMatchObject({
      title: "Regular",
      icon: "🏅",
      requirement: "25 sessions all-time",
      locked: false,
      rarityLabel: "Rare",
      status: { kind: "earned", text: "earned Jul 22, 2026" },
      tipStatus: "Earned Jul 22, 2026",
    });
  });

  it("shows how far a badge being worked toward has come, with the exact numbers in its tip", () => {
    expect(card({ kind: "next" })).toMatchObject({
      locked: true,
      future: false,
      status: { kind: "progress", percent: 40, text: "10 / 25" },
      tipStatus: "10 of 25 — 40%",
    });
  });

  it("leaves a tier behind another inert: no progress, the numbers in its tip", () => {
    expect(card({ kind: "later" })).toMatchObject({ locked: true, future: true, status: { kind: "none" }, tipStatus: "10 of 25 — 40%" });
  });
});

describe("the card of a ladder of every token", () => {
  it("keeps the short line, and tells in its tip how many are cache reads", () => {
    const tokens = { award: awardOf("tokens", 2e11), stands: { kind: "next" } } as const;
    expect(achievementCardView(tokens, { value: 156.7e9, cacheReads: 149.2e9 })).toMatchObject({
      requirement: "200B tokens with cache reads all-time",
      status: { kind: "progress", text: "156.7B / 200B" },
      tipStatus: "156,700,000,000 of 200,000,000,000 — 78% · 7.5B tokens and 149.2B cache reads",
    });
  });
});

describe("achievementSections", () => {
  const sections = (awards: ReturnType<typeof awardsTold>) => new Map(achievementSections(awards).map(({ title, cards }) => [title, cards.map(({ id }) => id)]));

  it("leads with one goal per ladder, then the trophies, then the locked tail, both in the ladders' order", () => {
    const shown = sections(awardsTold({ sessions: 1, spendUsd: 10 }));
    expect([...shown.keys()]).toEqual(["In progress", "Earned", "Locked"]);
    expect(shown.get("In progress")).toEqual(["tokens-1000000", "sessions-5", "spendUsd-100", "dayTokens-1000000", "sessionTokens-10000000"]);
    expect(shown.get("Locked")?.slice(-3)).toEqual(["dayTokens-1000000000", "sessionTokens-100000000", "sessionTokens-1000000000"]);
  });

  it("puts the trophy won last first, and one without a date last", () => {
    const at = { "sessions-1": WON_AT, "spendUsd-10": WON_AT + 1, "dayTokens-1000000": null };
    expect(sections(awardsTold({ sessions: 1, spendUsd: 10 }, { at })).get("Earned")).toEqual(["spendUsd-10", "sessions-1", "dayTokens-1000000"]);
  });

  it("has no goal of a finished ladder, and leaves out a section with nothing in it", () => {
    const finished = awardsTold({ tokens: 2e11, sessions: 25, spendUsd: 100, dayTokens: 1e9, sessionTokens: 1e9 });
    expect([...sections(finished).keys()]).toEqual(["Earned"]);
    expect(sections(awardsTold({ spendUsd: 100 })).get("In progress")).not.toContain("spendUsd-100");
  });

  it("shows an award the ledger no longer earns as won, undated, and never as the next goal", () => {
    const awards = awardsTold({ sessions: 0 }, { at: { "sessions-1": null } });
    const shown = sections(awards);
    expect([shown.get("Earned"), shown.get("In progress")?.includes("sessions-5")]).toEqual([["sessions-1"], true]);
    const kept = achievementSections(awards).flatMap(({ cards }) => cards).find(({ id }) => id === "sessions-1");
    expect(kept).toMatchObject({ locked: false, status: { kind: "earned", text: "earned" }, tipStatus: "Earned" });
  });
});
