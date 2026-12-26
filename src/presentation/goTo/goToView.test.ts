import { describe, expect, it } from "vitest";
import type { Workspace } from "../../domain/deck";
import { team, teamedWorkspace } from "../../domain/deck/reducer.testSupport";
import type { AgentMark } from "../agentMark";
import { GO_TO_START } from "./goToStep";
import { goToView, type GoToFacts } from "./goToView";

const ws = (id: string, teamId: string, panes: string[]): Workspace => ({ ...teamedWorkspace(id, panes, teamId), name: `${id} work` });
const MARKS: Record<string, AgentMark> = { lead: "working", "lead-2": "waiting", "impl-2": "working" };

/** Three workspaces on the strip, the first on screen with `api` open and an
 * empty team beside it, and one put away. */
const FACTS: GoToFacts = {
  workspaces: [
    { ...ws("one", "api", ["lead", "impl"]), teams: [team("api"), team("bare")] },
    ws("two", "docs", ["lead-2", "impl-2"]),
    ws("three", "analytics", ["lead-3"]),
    { ...ws("away", "old", ["lead-4"]), archived: { phase: "archived", at: "2026-12-23T00:00:00Z" } },
  ],
  activeId: "one",
  openTeamId: "api",
  recentTeams: ["api", "analytics", "old"],
  markOf: (paneId) => MARKS[paneId] ?? "idle",
};
const seen = (facts: GoToFacts, text = "") => goToView(facts, { ...GO_TO_START, text }).sections.map(({ title, items }) => [title, ...items.map(({ name, aside }) => `${name} | ${aside}`)]);

describe("the way to a team or an agent", () => {
  it("offers the teams last on screen first, then the rest as the deck has them: not the open one, nor one put away", () => {
    expect(seen(FACTS)).toEqual([["Recent teams", "analytics | three work · idle", "bare | empty", "docs | two work · 1 needs you"]]);
  });

  it("says of an agent and its team whether it runs, is on its way up or is stopped", () => {
    for (const mark of ["stopped", "starting", "idle"] as const) {
      expect(seen({ ...FACTS, markOf: () => mark }, "three")).toEqual([
        ["Teams", `analytics | three work · ${mark}`],
        ["Agents", `lead-3 | analytics · ${mark}`],
      ]);
    }
    expect(seen(FACTS, "api")).toEqual([["Teams"], ["Agents", "lead | api · working", "impl | api · idle"]]);
  });

  it("finds an agent by its team and role in any order, and a name typed in the other layout", () => {
    expect(seen(FACTS, "impl docs")).toEqual([["Teams"], ["Agents", "impl-2 | docs · working"]]);
    expect(seen(FACTS, "фтфднешсы")[0]).toEqual(["Teams · Read as “analytics”", "analytics | three work · idle"]);
  });
});
