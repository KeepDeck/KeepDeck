import { describe, expect, it, vi } from "vitest";
import type { Pane, Project } from "../domain/deck";
import { teamActsIn } from "../domain/deck/reducer.testSupport";
import { createProjectInstance } from "../domain/projectInstance";
import { TEAM_SESSIONS_WORDS, stageContent, teamSessionsHint } from "./stageView";

const member = (id: string, teamId: string, role: string): Pane => ({ id, agentType: "claude", team: { roleId: null, teamId, role } });

const project = (over: Partial<Project> = {}): Project => ({
  id: "ws-1",
  instance: createProjectInstance(),
  name: "ws",
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  panes: [],
  teams: [
    { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo/wt" } },
    { id: "team-2", name: "web", location: { kind: "provisioning", intent: { repo: "/repo", path: "/base/w", index: 2 } } },
  ],
  ...over,
});

/** The orchestrator's answer for `w`'s teams, as the stage asks it. */
const actsOf = (w: Project, facts: Parameters<typeof teamActsIn>[1] = {}) => (teamId: string) =>
  teamActsIn([w], facts)(w.id, teamId);

describe("stageContent — what goes over the grid", () => {
  it("says there is no team when the project has none", () => {
    expect(stageContent(project({ teams: [] }), undefined, 0, actsOf(project({ teams: [] })))).toMatchObject({ kind: "no-teams" });
  });

  it("shows the cards while no team is open, and the grid while somebody is on it", () => {
    expect(stageContent(project(), undefined, 0, actsOf(project()))).toEqual({ kind: "cards" });
    const led = project({ panes: [member("p1", "team-1", "lead")] });
    expect(stageContent(led, { teamOpen: "team-1" }, 1, actsOf(led))).toEqual({ kind: "grid" });
  });

  it("lists the sessions an open team with nobody on it can continue — in its directory", () => {
    expect(stageContent(project(), { teamOpen: "team-1" }, 0, actsOf(project()))).toEqual({
      kind: "team-sessions",
      teamId: "team-1",
      cwd: "/repo/wt",
    });
  });

  it("keeps the word for a team whose directory is being made, and for one whose members are all hidden", () => {
    expect(stageContent(project(), { teamOpen: "team-2" }, 0, actsOf(project()))).toMatchObject({
      kind: "word",
      word: { title: "No agents on this team" },
    });
    const hidden = project({ panes: [member("p1", "team-1", "lead")] });
    expect(stageContent(hidden, { teamOpen: "team-1", minimized: ["p1"] }, 0, actsOf(hidden))).toMatchObject({
      kind: "word",
      word: { title: "Every agent on this team is minimized" },
    });
  });
});

describe("stageContent — the empty grid's Resume", () => {
  const AT = "2026-11-19T09:00:00.000Z";
  const down = (id: string): Pane => ({ ...member(id, "team-1", id), idle: { reason: "suspended", at: AT } });
  const allDown = project({ panes: [down("p1"), down("p2")] });
  const trayed = { teamOpen: "team-1", suspendedTray: ["p1", "p2"] };

  it("offers the open team's Resume over a grid its whole team left, counted in the menu's words", () => {
    expect(stageContent(allDown, trayed, 0, actsOf(allDown))).toEqual({
      kind: "word",
      word: { title: "Every agent on this team is suspended", sub: "Restore one below to inspect it" },
      resume: { teamId: "team-1", label: "Resume 2 stopped agents" },
    });
  });

  it("counts only whom it would take, when some of the hidden are merely minimized", () => {
    const mixed = project({ panes: [down("p1"), member("p2", "team-1", "p2")] });
    const content = stageContent(mixed, { teamOpen: "team-1", suspendedTray: ["p1"], minimized: ["p2"] }, 0, actsOf(mixed));
    expect(content).toMatchObject({ kind: "word", resume: { teamId: "team-1", label: "Resume 1 stopped agent" } });
  });

  it("offers nothing when its Resume would take nobody — all running, folders gone, or the team still being made", () => {
    const hidden = project({ panes: [member("p1", "team-1", "lead")] });
    expect(stageContent(hidden, { teamOpen: "team-1", minimized: ["p1"] }, 0, actsOf(hidden))).toMatchObject({
      resume: null,
    });
    expect(stageContent(allDown, trayed, 0, actsOf(allDown, { blocked: () => true }))).toMatchObject({ resume: null });
    expect(stageContent(project(), { teamOpen: "team-2" }, 0, actsOf(project()))).toMatchObject({ resume: null });
    // A team the orchestrator no longer holds has no act to offer.
    expect(stageContent(allDown, trayed, 0, () => null)).toMatchObject({ resume: null });
  });

  it("asks only about the team that is open", () => {
    const asked = vi.fn(actsOf(allDown));
    stageContent(allDown, trayed, 0, asked);
    expect(asked.mock.calls).toEqual([["team-1"]]);
  });
});

describe("teamSessionsHint — the line under the empty team's role picker", () => {
  it("gives the address a pick takes", () => {
    expect(teamSessionsHint("lead", true)).toEqual({ kind: "address", address: "lead" });
  });

  it("says nothing before a pick — the header stays one line — and the error once Resume or Fork was pressed without one", () => {
    expect(teamSessionsHint(null, false)).toBeNull();
    expect(teamSessionsHint(null, true)).toEqual({ kind: "error", text: TEAM_SESSIONS_WORDS.pickFirst });
  });
});
