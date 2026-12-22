import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { overviewRange, overviewView } from "./overviewView";
import { agentGroup, menuAnswer, modelGroup, overviewReply, replyOf, sumOf, workspaceGroup, workspaceOf } from "./usageReply.testSupport";

const COLORS = new Map([["claude", "#111111"], ["codex", "#222222"]]);
const DECK = [{ id: "A", name: "Now A", cwd: "/work/A" }];
const view = (said: Parameters<typeof overviewReply>[0]) => present(overviewView(overviewReply(said), { deck: DECK, colors: COLORS }), "a view");
const cells = (said: Parameters<typeof overviewReply>[0]) => {
  const { headline, parts } = view(said);
  return [headline, ...parts].map(({ label, value, caption }) => [label, value, caption]);
};

/** Every class used; the output has a price for half of it, the cache writes
 * for none. */
const MIXED = sumOf(
  { input: 412_600_000, output: 210_000_000, cacheWrites: 64_900_000, cacheReads: 17_300_000_000 },
  { costs: { input: 1_000, output: 900, cacheReads: 2_640 }, unpriced: { output: 100_000_000, cacheWrites: 64_900_000 }, sessions: 120 },
);

describe("Overview's band", () => {
  it("is all of it and what it is made of, in tokens with each part's cost", () => {
    expect(cells({ sum: MIXED, comparison: { kind: "changed", by: 0.12 } })).toEqual([
      ["Tokens", "687.5M", "vs the 7 days before"],
      ["Input", "412.6M", "≈$1,000"],
      ["Output", "210M", "≈$900.00+"],
      ["Cache writes", "64.9M", "—"],
      ["Cache reads", "17.3B", "≈$2,640 · not in Tokens"],
    ]);
    expect(view({ sum: MIXED, comparison: { kind: "changed", by: 0.12 } }).headline.change).toEqual({ text: "↑ 12%", tone: "flat" });
  });

  it("is the same cells in money, with each part's tokens", () => {
    expect(cells({ sum: MIXED, measure: "spend", comparison: { kind: "ledgerTooYoung" } })).toEqual([
      ["Spent", "≈$4,540+", "no full 7 days before to compare with"],
      ["Input", "≈$1,000", "412.6M tokens"],
      ["Output", "≈$900.00+", "210M tokens"],
      ["Cache writes", "—", "64.9M tokens"],
      ["Cache reads", "≈$2,640", "17.3B tokens"],
    ]);
  });

  it("gives a part without tokens no cost, and in money costs it nothing — never unknown", () => {
    const sum = sumOf({ input: 1_000 }, { costs: { input: 2 } });
    expect(cells({ sum }).slice(2)).toEqual([["Output", "0", null], ["Cache writes", "0", null], ["Cache reads", "0", "not in Tokens"]]);
    expect(cells({ sum, measure: "spend" }).slice(2)).toEqual([
      ["Output", "≈$0.00", "0 tokens"], ["Cache writes", "≈$0.00", "0 tokens"], ["Cache reads", "≈$0.00", "0 tokens"],
    ]);
  });

  it("says that no price is known in place of why there is no comparison, in money alone", () => {
    const said = { sum: sumOf({ input: 10 }), comparison: { kind: "tooMuchUnpriced" } } as const;
    expect(view({ ...said, measure: "spend" })).toMatchObject({
      headline: { value: "—", change: null, caption: "no model here has a known price" },
      chartNote: "None of this usage has a known price.",
    });
    expect(view(said)).toMatchObject({ headline: { value: "10", caption: "no comparable period before" }, chartNote: null });
  });
});

describe("a period without usage", () => {
  const idle = { sum: sumOf({}, { sessions: 0 }), comparison: { kind: "noUsage" }, answer: { used: false } } as const;

  it("keeps every cell, chart and list, each saying nothing was used and no more", () => {
    expect(cells(idle)).toEqual([["Tokens", "0", "no usage in 7 days"], ...["Input", "Output", "Cache writes", "Cache reads"].map((label) => [label, "0", null])]);
    expect(cells({ ...idle, measure: "spend" }).map(([, value, caption]) => [value, caption])).toEqual([["—", "no usage in 7 days"], ...Array.from({ length: 4 }, () => ["—", null])]);
    for (const measure of ["tokens", "spend"] as const) {
      const shown = view({ ...idle, measure });
      expect(shown.headline.change).toBeNull();
      expect(shown.chartNote).toBe("No usage in 7 days");
      expect(shown.lists.map((list) => [list.title, list.empty, list.rows])).toEqual([["Workspaces", "No usage in 7 days", []], ["Models", "No usage in 7 days", []]]);
    }
    expect(view({ ...idle, period: 1 })).toMatchObject({ chartNote: "No usage today", headline: { caption: "no usage today" } });
  });

  it("is not one whose only call counted no tokens", () => {
    expect(view({ sum: sumOf({}) })).toMatchObject({ chartNote: null, headline: { value: "0", caption: "no comparable period before" } });
  });
});

describe("what Overview's numbers cover", () => {
  const range = (said: Parameters<typeof overviewReply>[0]) => overviewRange(overviewReply(said));
  const sessions = (count: number) => sumOf({ input: 1 }, { sessions: count });

  it("is the answer's own days and how many sessions used them", () => {
    expect(range({ sum: sessions(120) })).toBe("16 – 22 Dec · 120 sessions");
    expect(range({ sum: sessions(1) })).toBe("16 – 22 Dec · 1 session");
    expect(range({ sum: sessions(9), period: 1, answer: { first: "2026-12-22" } })).toBe("Today, 22 Dec · 9 sessions");
    expect(range({ sum: sessions(2_360), period: "all", answer: { first: "2026-02-02" } })).toBe("All time · 2,360 sessions");
  });

  it("is the days alone without usage, and nothing while there is no answer", () => {
    expect(range({ answer: { used: false } })).toBe("16 – 22 Dec");
    expect([overviewRange(null), overviewRange(replyOf([menuAnswer([])]))]).toEqual([null, null]);
  });
});

describe("Overview's lists and legend", () => {
  const tokens = (input: number) => sumOf({ input });
  const listed = (said: Parameters<typeof overviewReply>[0], at: number) => present(view(said).lists[at], "the list");

  it("names a workspace as the deck does now, and says that another is closed", () => {
    const list = listed({ groups: { workspace: [workspaceGroup(workspaceOf("A", { name: "Before" }), tokens(5)), workspaceGroup(workspaceOf("B"), tokens(3))] } }, 0);
    expect(list).toMatchObject({ title: "Workspaces", dimension: "workspace", link: "Breakdown →", empty: null });
    expect(list.rows.map((row) => [row.name, row.source, row.title, row.amount])).toEqual([["Now A", null, "Now A", "5"], ["B", "closed", "B · closed", "3"]]);
  });

  it("closes with how many more there are and what they come to", () => {
    const models = ["a", "b", "c"].map((name, at) => modelGroup(["p", name], tokens(9 - at)));
    const list = listed({ groups: { model: models }, rest: { model: { groups: 10, sum: tokens(4_000), share: null } } }, 1);
    expect(list.rows.map((row) => [row.name, row.amount, row.folded])).toEqual([["a", "9", false], ["b", "8", false], ["c", "7", false], ["10 more", "4k", true]]);
    expect(new Set(list.rows.map((row) => row.key)).size).toBe(4);
    expect(listed({ groups: { model: [...models, modelGroup(["p", "d"], tokens(1))] } }, 1).rows, "exactly four").toHaveLength(4);
  });

  it("tells models of one name apart, and names usage of no known model", () => {
    const twins = [
      modelGroup(["zai", "zai/glm-5.3"], tokens(4), "GLM-5.3", "opencode"),
      modelGroup(["opencode", "zai/glm-5.3"], tokens(3), "GLM-5.3", "pi"),
      // From before usage was booked per model.
      modelGroup([null, "GLM-5.3"], tokens(2), "GLM-5.3", "claude"),
      { of: { kind: "unknownModel" as const, agent: "kimi" }, sum: tokens(1), share: null },
    ];
    const list = listed({ groups: { model: twins } }, 1);
    expect(list.rows.map((row) => row.title)).toEqual(["GLM-5.3 · zai", "GLM-5.3 · opencode", "GLM-5.3 · claude", "Unknown model"]);
    expect(new Set(list.rows.map((row) => row.key)).size).toBe(4);
  });

  it("lists a picked workspace's agents, short, while the legend names every one", () => {
    const agents = ["kimi", "claude", "codex", "zeta", "alpha"].map((agent, at) => agentGroup(agent, tokens(9 - at)));
    const said = { workspace: workspaceOf("A").identity, groups: { agent: agents }, rest: { agent: { groups: 2, sum: tokens(11), share: null } } };
    const list = listed(said, 0);
    expect(list).toMatchObject({ title: "Agents", dimension: "agent" });
    expect(list.rows.map((row) => row.name)).toEqual(["kimi", "claude", "codex", "2 more"]);
    expect(view(said).legend.map((entry) => entry.agent)).toEqual(["alpha", "claude", "codex", "kimi", "zeta"]);
  });

  it("gives the legend each agent's amount and colour, one without a price as unknown", () => {
    const agents = [agentGroup("kimi", tokens(5)), agentGroup("claude", sumOf({ input: 5 }, { costs: { input: 3 } }))];
    expect(view({ measure: "spend", sum: sumOf({ input: 10 }, { costs: { input: 3 }, unpriced: { input: 5 } }), groups: { agent: agents } }).legend).toEqual([
      { agent: "claude", color: "#111111", amount: "≈$3.00" },
      { agent: "kimi", color: "#596273", amount: "—" },
    ]);
  });
});

describe("Overview's foot", () => {
  it("says what the tokens count, or where the money comes from and what it leaves out", () => {
    expect(view({ sum: MIXED }).coverage).toBe("Tokens count input, output and cache writes.");
    expect(view({ sum: MIXED, measure: "spend" }).coverage).toMatch(/^Costs are estimated .*“\+” leaves them out\.$/);
  });
});

it("is nothing over the answer of another tab", () => {
  expect(overviewView(replyOf([menuAnswer([])]), { deck: [], colors: COLORS })).toBeNull();
});
