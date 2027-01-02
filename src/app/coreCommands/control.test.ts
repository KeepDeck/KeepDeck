// FIRST, before anything that reaches the mocked IPC — see testSupport.
import { paneTerminals, resetCoreCommandTestState, setup, project } from "./testSupport";
import { beforeEach, describe, expect, it } from "vitest";
import type { CommandSource } from "../../domain/commands";
import type { Project } from "../../domain/deck";
import type { ControlRefusal } from "../../ipc/generated/roles/ControlRefusal";
import { CONTROL_WORDS } from "../../presentation/agentControlWords";
import { controlRefusalWords } from "../../presentation/rosterWords";

beforeEach(() => {
  resetCoreCommandTestState();
});

/** A call from the agent in `id`. */
const from = (id: string): CommandSource => ({ kind: "external", client: "mcp", pane: { id, projectId: "ws-1", label: "Claude" } });

/** The caller p1 on team-1, and p2 on team-2, whose worktree create failed. */
const teamed = () =>
  project({
    teams: [
      { id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } },
      { id: "team-2", name: "docs", location: { kind: "provisioning", intent: { repo: "/repo", path: "/wt/docs", branch: "kd/docs", index: 2 }, error: "boom" } },
    ],
    panes: [
      { id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "impl-1" } },
      { id: "p2", agentType: "claude", team: { roleId: null, teamId: "team-2", role: "lead" } },
    ],
  });

/** Every command that controls an agent or a team, on team-2. Starting one
 * is judged by `judgeSpawn` (team.test). */
const CONTROLS: [string, Record<string, unknown>][] = [
  ["agent.close", { agent: "p2" }],
  ["agent.stop", { agent: "p2" }],
  ["agent.suspend", { agent: "p2" }],
  ["agent.resume", { agent: "p2" }],
  ["agent.restart", { agent: "p2" }],
  ["pane.write", { agent: "p2", text: "hi" }],
  ["team.suspend", { team: "docs" }],
  ["team.resume", { team: "docs" }],
  ["team.disband", { team: "docs" }],
  ["team.retry", { team: "docs" }],
];

/** What a control reaches when it goes ahead: none of it may move. */
function untouched(doors: ReturnType<typeof setup>) {
  for (const door of [
    doors.requestCloseAgent, doors.stopAgent, doors.suspendAgent, doors.resumeAgent, doors.restartAgent,
    doors.close, doors.previewClose, doors.suspendTeam, doors.requestSuspendTeam, doors.resumeTeam, doors.requestDisbandTeam, doors.retryProvisioning,
  ]) expect(door).not.toHaveBeenCalled();
  expect(paneTerminals.sent).toEqual([]);
}

describe("who may control an agent", () => {
  it.each(CONTROLS)("%s asks the role catalog about the caller and the target's team, and does nothing when refused", async (id, args) => {
    const doors = setup([teamed()]);
    paneTerminals.sessions.set("p2", 2);
    const refusal: ControlRefusal = { kind: "power", refusal: { kind: "mayNot", power: "manageAgents" } };
    doors.judgeControl.mockResolvedValue(refusal);

    const result = await doors.registry.execute(id, args, from("p1"));

    expect(result).toMatchObject({ ok: false, error: { message: controlRefusalWords(refusal) } });
    expect(doors.judgeControl).toHaveBeenCalledExactlyOnceWith({ kind: "agent", seat: { address: "impl-1", roleId: null }, teamId: "team-1" }, "team-2");
    untouched(doors);
  });

  it("refuses a call from no pane on the deck, and a target that changed teams while the caller was judged", async () => {
    const doors = setup([teamed()]);
    const stray = await doors.registry.execute("agent.stop", { agent: "p2" }, from("p9"));
    expect(stray).toMatchObject({ ok: false, error: { message: CONTROL_WORDS.notAPane } });
    expect(doors.judgeControl).not.toHaveBeenCalled();

    doors.judgeControl.mockImplementationOnce(async () => {
      doors.deck.projects[0].panes[1].team = { roleId: null, teamId: "team-1", role: "impl-2" };
      return null;
    });
    const moved = await doors.registry.execute("agent.stop", { agent: "p2" }, from("p1"));
    expect(moved).toMatchObject({ ok: false, error: { message: CONTROL_WORDS.moved } });
    untouched(doors);
  });

  it.each<[string, (project: Project) => void]>([
    ["lost its role", (project) => (project.panes[0].team = { roleId: null, teamId: "team-1", role: "impl-9" })],
    ["changed teams", (project) => (project.panes[0].team = { roleId: null, teamId: "team-2", role: "impl-1" })],
    ["left the deck", (project) => project.panes.splice(0, 1)],
  ])("refuses a caller that %s while it was judged, or while the machine was asked what a disband deletes", async (_, change) => {
    for (const wait of ["judgeControl", "previewClose"] as const) {
      const doors = setup([teamed()]);
      const meanwhile = () => change(doors.deck.projects[0]);
      if (wait === "judgeControl") doors.judgeControl.mockImplementationOnce(async () => (meanwhile(), null));
      else doors.previewClose.mockImplementationOnce(async () => (meanwhile(), { refusal: null, stops: [], folders: [], creations: [], lastOf: null }));
      const result = await doors.registry.execute("team.disband", { team: "docs" }, from("p1"));
      expect(result, wait).toMatchObject({ ok: false, error: { message: CONTROL_WORDS.moved } });
      expect(doors.close, wait).not.toHaveBeenCalled();
    }
  });
});
