import { describe, expect, it } from "vitest";
import type { Project } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { membersNotTakenText, paneLabelsIn, UNKNOWN_PANE } from "./memberAnswersView";

const project: Project = {
  id: "ws-1",
  instance: createProjectInstance(),
  name: "Web",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  teams: [{ id: "team-1", name: "Web", location: { kind: "attached", cwd: "/repo" } }],
  panes: [
    { id: "a", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } },
    { id: "b", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" }, name: "reviewer" },
  ],
};

const textOf = (outcome: "ok" | "no", label: string) => (outcome === "ok" ? null : `${label}: no.`);

describe("membersNotTakenText — a team's act, said member by member", () => {
  it("says each member it did not take, a line each in the act's order", () => {
    const labels = paneLabelsIn([project], [], "ws-1");
    const text = membersNotTakenText(
      [
        { paneId: "b", outcome: "no" as const },
        { paneId: "a", outcome: "ok" as const },
        { paneId: "a", outcome: "no" as const },
      ],
      labels,
      textOf,
    );
    expect(text).toBe(`reviewer: no.\n${labels.get("a")}: no.`);
  });

  it("names a pane the deck no longer shows without inventing a title", () => {
    expect(membersNotTakenText([{ paneId: "gone", outcome: "no" as const }], new Map(), textOf)).toBe(`${UNKNOWN_PANE}: no.`);
  });

  it("says nothing when every member was taken, or nobody was asked", () => {
    expect(membersNotTakenText([{ paneId: "a", outcome: "ok" as const }], new Map(), textOf)).toBeNull();
    expect(membersNotTakenText([], new Map(), textOf)).toBeNull();
  });
});
