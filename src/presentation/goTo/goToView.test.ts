import { describe, expect, it } from "vitest";
import type { Project } from "../../domain/deck";
import { team, teamedProject } from "../../domain/deck/reducer.testSupport";
import type { AgentMark } from "../agentMark";
import { goToView, type GoToFacts } from "./goToView";

const project = (id: string, teamId: string, panes: string[]): Project => ({ ...teamedProject(id, panes, teamId), name: `${id} work` });
const MARKS: Record<string, AgentMark> = { lead: "working", "lead-2": "waiting", "impl-2": "working" };

/** Three projects on the strip, the first on screen with `api` open and an
 * empty team beside it, and one put away. */
const FACTS: GoToFacts = {
  projects: [
    { ...project("one", "api", ["lead", "impl"]), teams: [team("api"), team("bare")] },
    project("two", "docs", ["lead-2", "impl-2"]),
    project("three", "analytics", ["lead-3"]),
    { ...project("away", "old", ["lead-4"]), archived: { phase: "archived", at: "2026-12-23T00:00:00Z" } },
  ],
  teamFilter: null,
  activeId: "one",
  openTeamId: "api",
  recentTeams: ["api", "analytics", "old"],
  markOf: (paneId) => MARKS[paneId] ?? "idle",
};
const seen = (facts: GoToFacts, text = "") => goToView(facts, text).sections.map(({ title, items }) => [title, ...items.map(({ name, aside }) => `${name} | ${aside}`)]);

describe("the way to a team or an agent", () => {
  it("offers the teams last on screen first, then the rest as the deck has them: not the open one, nor one put away", () => {
    expect(seen(FACTS)).toEqual([["Recent teams", "analytics | three work · idle", "bare | empty", "docs | two work · 1 needs you"]]);
  });

  it("only lists running agents and keeps the full roster in the team summary", () => {
    const running: GoToFacts = {
      ...FACTS,
      teamFilter: { docs: ["impl-2"] },
      markOf: (id) => id === "lead-2" ? "stopped" : "working",
    };
    expect(seen(running)).toEqual([["Recent teams", "docs | two work · 1 of 2 working"]]);
    expect(seen(running, "analytics")).toEqual([["Teams"], ["Agents"]]);
    expect(seen(running, "docs")[1]).toEqual(["Agents", "impl-2 | docs · working"]);
    expect(seen({ ...running, markOf: () => "failed" }, "docs")[1]).toEqual(["Agents", "impl-2 | docs · failed"]);
    expect(goToView({ ...running, teamFilter: {} }, "").sections.flatMap((s) => s.items)).toEqual([]);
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
