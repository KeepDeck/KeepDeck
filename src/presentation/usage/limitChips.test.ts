import { describe, expect, it } from "vitest";
import { AGENT_FEATURE, type AgentInfo } from "../../domain/agents";
import { agentLimits, LIMITS_NOW, limitsStanding } from "./limits.testSupport";
import { limitChips } from "./limitChips";

const agent = (id: string, over: Partial<AgentInfo> = {}): AgentInfo => ({
  id,
  label: id,
  command: id,
  features: [{ id: AGENT_FEATURE.accountUsage, label: "Account limits" }],
  usageAvailable: true,
  installed: true,
  path: null,
  ...over,
});
const [CLAUDE, CODEX, KIMI] = [agent("claude"), agent("codex"), agent("kimi")];
const shown = (chips: ReturnType<typeof limitChips>) => chips.map((chip) => [chip.agent.id, chip.limits !== undefined]);

describe("limitChips", () => {
  it("gives a chip to an agent with a pane and to one that reported, in the catalog's order, and to no other", () => {
    const standing = limitsStanding([agentLimits("codex", [{}])]);
    expect(shown(limitChips([CLAUDE, CODEX, KIMI], new Set(["claude"]), standing))).toEqual([["claude", false], ["codex", true]]);
  });

  it("awaits nothing from an agent that cannot tell its account's limits", () => {
    const paneOnly = agent("opencode", { features: [{ id: "usage.pane", label: "Pane usage" }] });
    const unavailable = agent("claude", { usageAvailable: false });
    expect(limitChips([paneOnly, unavailable], new Set(["opencode", "claude"]), null)).toEqual([]);
  });

  it("gives none for an account billed by use", () => {
    const billed = { agent: "codex", reportedAt: LIMITS_NOW, old: false, account: { kind: "unavailable" as const } };
    expect(limitChips([CODEX], new Set(), limitsStanding([billed]))).toEqual([]);
  });

  it("awaits those with a pane while nothing is known of the limits", () => {
    expect(shown(limitChips([CLAUDE, CODEX], new Set(["codex"]), null))).toEqual([["codex", false]]);
  });
});
