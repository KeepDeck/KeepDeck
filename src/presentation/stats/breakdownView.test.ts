import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { UsageGroup } from "../../ipc/generated/usage/UsageGroup";
import type { UsageGrouping } from "../../ipc/generated/usage/UsageGrouping";
import type { UsageMeasure } from "../../ipc/generated/usage/UsageMeasure";
import { breakdownView, openGroupOf, type BreakdownOrder } from "./breakdownView";
import { agentGroup, breakdownReply, groupOf, modelGroup, pickedOf, sessionGroup, sumOf, teamGroup, workspaceGroup, workspaceOf } from "./usageReply.testSupport";
import { menuOf, openedOf, tableOf, tabQuestions, totalsOf } from "./usageQuestions";

const NOON = Date.UTC(2026, 11, 22, 12);
const [A, B] = [workspaceOf("A"), workspaceOf("B")];
const COLORS = new Map([["claude", "#111111"]]);

type Said = NonNullable<Parameters<typeof breakdownReply>[0]> & { order?: BreakdownOrder; now?: number };

/** The table of what the core said, as the reader picked it. */
function view({ order = "amount", now = NOON, ...said }: Said = {}) {
  const reply = breakdownReply({ workspaces: [A, B], ...said });
  const { dimension, workspace } = pickedOf(said);
  const [totals, table, menu] = [present(totalsOf(reply), "totals"), present(tableOf(reply), "the table"), present(menuOf(reply), "the menu")];
  return breakdownView(
    { totals, table, opened: openedOf(reply), menu },
    { dimension, order, workspace, deck: [], agents: [{ id: "claude", label: "Claude", titleGlyphs: ["✳"] }], colors: COLORS, now },
  );
}

const tokens = (input: number) => sumOf({ input });
const money = (input: number) => sumOf({ input: 1_000 }, { costs: { input } });
/** A group with its share, and how it changed. */
const of = (group: UsageGroup, share: number | null, by?: number): UsageGroup => ({
  ...group,
  share,
  comparison: by === undefined ? { kind: "nothingBefore" } : { kind: "changed", by },
});
const workspaces = (...groups: UsageGroup[]) => ({ groups: { workspace: groups } });

describe("the Breakdown table", () => {
  it("lists what the core tells in its order, each group with its share, its amount and its change", () => {
    const groups = workspaces(of(workspaceGroup(A, money(30)), 0.75, -0.5), of(workspaceGroup(B, money(10)), 0.25));
    const shown = view({ measure: "spend", ...groups });
    expect(shown.rows.map((row) => [row.name, row.amount, row.shareText, row.change?.text ?? row.noChange])).toEqual([
      ["A", "≈$30.00", "75%", "↓ 50%"],
      // Nothing before to compare with: a dash, never a made-up +∞.
      ["B", "≈$10.00", "25%", "—"],
    ]);
    // The widest group fills its track; the rest are measured against it.
    expect(shown.rows.map((row) => row.width)).toEqual([1, 1 / 3]);
  });

  it("lists every group of every grouping, however many, and closes with none that counts the rest", () => {
    const made: Record<UsageGrouping, (name: string) => UsageGroup> = {
      workspace: (name) => workspaceGroup(workspaceOf(name), tokens(1)),
      team: (name) => teamGroup(name, tokens(1)),
      agent: (name) => agentGroup(name, tokens(1)),
      model: (name) => modelGroup([null, name], tokens(1)),
      session: (name) => sessionGroup(name, tokens(1), { name }),
    };
    const names = Array.from({ length: 300 }, (_, at) => `n${at}`);
    for (const dimension of ["workspace", "team", "agent", "model", "session"] as const) {
      const groups = { [dimension]: names.map(made[dimension]) };
      for (const order of ["amount", "change"] as const) {
        const { rows } = view({ dimension, groups, order });
        expect(rows.map((row) => row.name), `${dimension} by ${order}`).toEqual(names);
        expect(new Set(rows.map((row) => row.key)).size).toBe(300);
        // The last group opens like the first.
        expect(rows[299]?.opens, dimension).toBe(dimension !== "session");
      }
    }
  });

  it("shows cache reads beside the amount: their tokens, or what they cost", () => {
    const read = sumOf({ input: 100, output: 7, cacheReads: 80_000 }, { costs: { input: 1, output: 1, cacheReads: 2 } });
    const partly = sumOf({ input: 100, cacheReads: 80_000 }, { costs: { input: 1, cacheReads: 2 }, unpriced: { cacheReads: 40_000 } });
    const free = sumOf({ input: 100, cacheReads: 80_000 });
    const unpriced = sumOf({ input: 100 });
    const cells = (measure: UsageMeasure) => {
      const groups = [read, partly, free, unpriced].map((sum, at) => agentGroup(`a${at}`, sum));
      const opened = { kind: "agent", agent: "a0" } as const;
      const { rows } = view({ dimension: "agent", measure, groups: { agent: groups }, opened, sessions: [sessionGroup("s", read)] });
      return rows.map((row) => [row.amount, row.cacheReads, row.output]);
    };
    expect(cells("tokens")).toEqual([["107", "80k", "7"], ["107", "80k", "7"], ["100", "80k", "0"], ["100", "80k", "0"], ["100", "0", "0"]]);
    // Without a known price nothing is free: not what was read, nor none of it.
    expect(cells("spend")).toEqual([["≈$4.00", "≈$2.00", "7"], ["≈$4.00", "≈$2.00", "7"], ["≈$3.00+", "≈$2.00+", "0"], ["—", "—", "0"], ["—", "—", "0"]]);
  });

  it("gives a group without any known price no share", () => {
    const [row] = view({ measure: "spend", ...workspaces(of(workspaceGroup(A, tokens(9)), null)) }).rows;
    expect(row).toMatchObject({ shareText: "—", width: 0, amount: "—" });
  });

  it("splits a group's bar by agent, in the series colours", () => {
    const group = { ...workspaceGroup(A, money(4)), agents: [{ agent: "claude", amount: 3 }, { agent: "codex", amount: 1 }, { agent: "kimi", amount: null }] };
    expect(view(workspaces(group)).rows[0]?.split).toEqual([
      { agent: "claude", color: "#111111", weight: 3 },
      { agent: "codex", color: "#596273", weight: 1 },
      { agent: "kimi", color: "#596273", weight: 0 },
    ]);
  });

  it("heads the columns for the grouping and the measure, and offers every grouping and order", () => {
    const shown = view({ dimension: "model", measure: "spend" });
    expect(shown.columns).toMatchObject({ name: "Model ▸ Session", amount: "Cost", cacheReads: "Cache reads" });
    expect(view({ dimension: "session" }).columns).toMatchObject({ name: "Session", amount: "Tokens", cacheReads: "Cache reads" });
    expect(shown.dimensions.items.map((item) => [item.label, item.active])).toEqual([
      ["Workspace", false], ["Team", false], ["Agent", false], ["Model", true], ["Session", false],
    ]);
    expect(shown.orders.items.map((item) => item.label)).toEqual(["By cost", "By change"]);
    expect(view().orders.items.map((item) => item.label)).toEqual(["By tokens", "By change"]);
  });

  it("counts a last use by the reader's clock, not by the answer's", () => {
    const groups = workspaces(groupOf({ kind: "workspace", ...A }, tokens(1), { lastAt: NOON - 60_000 }));
    expect([NOON, NOON + 60_000].map((now) => view({ now, ...groups }).rows[0]?.last)).toEqual(["1m ago", "2m ago"]);
  });

  it("says in place of the table that the period holds no usage, and keeps the choices", () => {
    const shown = view({ answer: { used: false }, sum: sumOf({}) });
    expect([shown.empty, view().empty]).toEqual(["No usage in 7 days", null]);
    expect(view({ period: 1, answer: { used: false } }).empty).toBe("No usage today");
    expect(shown.dimensions.items).toHaveLength(5);
  });
});

describe("the table's order", () => {
  const groups = workspaces(
    of(workspaceGroup(workspaceOf("Steady"), tokens(50)), 0.5, 0),
    of(workspaceGroup(workspaceOf("New"), tokens(40)), 0.4),
    of(workspaceGroup(workspaceOf("Rising"), tokens(20)), 0.2, 1),
    of(workspaceGroup(workspaceOf("Newer"), tokens(10)), 0.1),
  );
  const names = (said: Said) => view({ ...groups, ...said }).rows.map((row) => row.name);
  const orders = (said: Said) => view({ ...groups, ...said }).orders.items.map((item) => [item.id, item.active, item.disabled]);

  it("is the biggest rise first when asked, groups without a change after them by amount", () => {
    expect(names({ order: "change" })).toEqual(["Rising", "Steady", "New", "Newer"]);
    expect(names({})).toEqual(["Steady", "New", "Rising", "Newer"]);
    expect(orders({ order: "change" })).toEqual([["amount", false, false], ["change", true, false]]);
  });

  it("is by amount, and by change dimmed, over a period that cannot be compared", () => {
    for (const period of ["all", 90] as const) {
      const said: Said = { period, order: "change", found: { comparable: false } };
      expect(names(said)).toEqual(["Steady", "New", "Rising", "Newer"]);
      expect(orders(said)).toEqual([["amount", true, false], ["change", false, true]]);
    }
  });

  it("leaves the change empty where the period has none, and a dash where only the group has none", () => {
    const cell = (comparable: boolean) => {
      const [row] = view({ ...workspaces(of(workspaceGroup(A, tokens(1)), 1)), found: { comparable } }).rows;
      return [row?.change, row?.noChange];
    };
    expect([cell(true), cell(false)]).toEqual([[null, "—"], [null, null]]);
  });
});

describe("an opened group", () => {
  const opened = { kind: "workspace", identity: A.identity } as const;
  const groups = workspaces(of(workspaceGroup(B, tokens(60)), 0.6), of(workspaceGroup(A, tokens(40)), 0.4));
  const sessions = [of(sessionGroup("s1", tokens(30)), 0.75), of(sessionGroup("s2", tokens(10)), 0.25)];

  it("has its sessions right under it, each of them a share of the group and none of them compared", () => {
    const shown = view({ ...groups, opened, sessions });
    expect(shown.rows.map((row) => [row.name, row.child, row.opens, row.open, row.shareText, row.width])).toEqual([
      ["B", false, true, false, "60%", 1],
      ["A", false, true, true, "40%", 0.4 / 0.6],
      // Measured against the group's own widest, never past the track.
      ["s1", true, false, false, "75%", 1],
      ["s2", true, false, false, "25%", 1 / 3],
    ]);
    expect(shown.rows.slice(2).map((row) => [row.change, row.noChange])).toEqual([[null, null], [null, null]]);
    expect(new Set(shown.rows.map((row) => row.key)).size).toBe(4);
    expect(shown.opened).not.toBeNull();
  });

  it("closes on a second click, and another opens in its place", () => {
    const [other, group] = view({ ...groups, opened, sessions }).rows;
    expect([other?.toggle, group?.toggle]).toEqual([{ kind: "workspace", identity: B.identity }, null]);
    expect(view(groups).rows.map((row) => [row.open, row.toggle])).toEqual([
      [false, { kind: "workspace", identity: B.identity }],
      [false, opened],
    ]);
  });

  it("is the one the answer has the sessions of, not one picked since", () => {
    expect(view(groups).opened).toBeNull();
    // Nothing of it was used in the period: open still, and no row of it.
    const gone = view({ ...workspaces(workspaceGroup(B, tokens(1))), opened, sessions: [] });
    expect([gone.rows.map((row) => row.open), gone.opened]).toEqual([[false], view({ ...groups, opened, sessions }).opened]);
  });

  it("stays pinned over its own rows alone", () => {
    const { rows } = view({ ...groups, opened, sessions });
    // Past the end reads as the last row.
    expect([0, 1, 2, 3, 9].map((at) => openGroupOf(rows, at)?.name ?? null)).toEqual([null, "A", "A", "A", "A"]);
    expect(openGroupOf(view(groups).rows, 0)).toBeNull();
    expect(openGroupOf([], 0)).toBeNull();
  });
});

describe("the notes under the table", () => {
  const written = sumOf({ input: 100, cacheWrites: 64_900_000 }, { costs: { input: 1, cacheWrites: 260 } });

  it("say what the figures count and how much of it was written to the cache", () => {
    expect(view({ sum: written }).notes).toEqual(["Tokens count input, output and cache writes (64.9M). Cache reads are shown beside them."]);
    expect(view({ sum: written, measure: "spend" }).notes).toEqual([expect.stringMatching(/subscription charges\. Cache writes are ≈\$260\.00 of the total\.$/)]);
  });

  it("say under models since when they are booked, if the answer does", () => {
    const notes = (measure: UsageMeasure, perModelSince: string | null) => view({ dimension: "model", measure, found: { perModelSince } }).notes.slice(1);
    expect(notes("spend", "2026-11-04")).toEqual(["Before 4 Nov, a session's whole cost is listed under one model, by the name shown at the time."]);
    expect(notes("tokens", "2025-11-04")).toEqual(["Before 4 Nov 2025, a session's whole token count is listed under one model, by the name shown at the time."]);
    expect(notes("tokens", null)).toEqual([]);
  });

  it("say under teams that some are inferred, only if one is", () => {
    const notes = (...provenances: ("recorded" | "inferred" | "mixed")[]) =>
      view({ dimension: "team", groups: { team: provenances.map((provenance, at) => teamGroup(`t${at}`, tokens(1), { provenance })) } }).notes.slice(1);
    expect(notes("recorded", "recorded")).toEqual([]);
    for (const how of ["inferred", "mixed"] as const) expect(notes("recorded", how)).toEqual([expect.stringContaining("are inferred from the session journal")]);
  });
});

describe("a Breakdown narrowed to one workspace", () => {
  const inside = { workspace: A.identity, dimension: "workspace" } as const;

  it("shows its sessions at once where groups by workspace would be one row to open, and offers no such grouping", () => {
    const shown = view({ ...inside, groups: { session: [of(sessionGroup("s1", tokens(3)), 0.75, 2), of(sessionGroup("s2", tokens(1)), 0.25)] } });
    // Rows of their own, not an opened group's: each against itself before.
    expect(shown.rows.map((row) => [row.name, row.child, row.opens, row.change?.text ?? row.noChange])).toEqual([
      ["s1", false, false, "↑ 200%"],
      ["s2", false, false, "—"],
    ]);
    expect(shown.columns.name).toBe("Session");
    expect(shown.dimensions.items.map((item) => [item.id, item.active])).toEqual([["team", false], ["agent", false], ["model", false], ["session", true]]);
    // The scope gone, the same pick groups by workspace again.
    expect(view({ dimension: "workspace" }).dimensions.items.find((item) => item.active)?.id).toBe("workspace");
  });

  it("asks for those sessions alone, whichever workspace was open before", () => {
    const opened = { kind: "workspace", identity: B.identity } as const;
    const asked = tabQuestions("breakdown", pickedOf({ ...inside, opened })).flatMap((question) => (question.kind === "groups" ? [[question.by, question.within]] : []));
    expect(asked).toEqual([["session", null]]);
  });
});

describe("the door to a session's pane", () => {
  it("is on sessions alone, by the agent and the session's whole id", () => {
    const door = { session: { agent: "claude", sessionId: "s1" }, label: "Open ↗" };
    expect(view({ dimension: "session", groups: { session: [sessionGroup("s1", tokens(1))] } }).rows[0]?.reveal).toEqual(door);
    const opened = { kind: "workspace", identity: A.identity } as const;
    const { rows } = view({ ...workspaces(workspaceGroup(A, tokens(1))), opened, sessions: [sessionGroup("s1", tokens(1))] });
    expect(rows.map((row) => row.reveal)).toEqual([null, door]);
  });
});
