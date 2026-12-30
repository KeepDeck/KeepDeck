import { describe, expect, it, vi } from "vitest";
import type { AgentDialogResult } from "../domain/agents";
import { NO_AGENT_MESSAGE, TEAM_FULL_MESSAGE, WORKSPACE_GONE_MESSAGE, type Workspace } from "../domain/deck";
import type { IntentOutcome, OwnerRefusal } from "../domain/lifecycle";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { intentOutcomeText, ownerRefusalText } from "../presentation/lifecycleWords";
import { resumeBlockReason } from "../presentation/sessionResumeView";
import type { CreatePaneRequest, CreateTeamRequest } from "./agentOrchestrator";
import { createAgentDoors } from "./agentDoors";

const workspace = (): Workspace => ({
  id: "ws-1",
  instance: createWorkspaceInstance(),
  name: "KeepDeck",
  cwd: "/repo",
  worktreeBaseDir: "/base",
  panes: [{ id: "p1", agentType: "claude", team: { roleId: null, teamId: "team-1", role: "lead" } }],
  teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo" } }],
});

const fresh = (): AgentDialogResult => ({
  agentType: "claude",
  name: "",
  location: { kind: "main" },
  yolo: false,
});
const handle = { agent: "claude" as const, sessionId: "s-1", cwd: "/repo", title: "t" };

const accepted = (team: string | null = null): IntentOutcome => ({
  kind: "accepted",
  op: 1,
  minted: { workspace: null, team, panes: team ? [] : ["pane-9"] },
});
const refusedWith = (why: OwnerRefusal): IntentOutcome => ({ kind: "refused", refusal: { kind: "rejected", why } });

function setup(ws: Workspace = workspace(), teamsAt: Record<string, string[]> = {}) {
  const createPane = vi.fn(async (_request: CreatePaneRequest) => accepted());
  const createTeam = vi.fn(async (_request: CreateTeamRequest) => accepted("team-2"));
  const resumeSession = vi.fn(async () => accepted());
  const forkSession = vi.fn(async () => accepted());
  const teamsIn = vi.fn(async (path: string) => teamsAt[path] ?? []);
  const enterTeam = vi.fn(async () => ({ kind: "done" as const }));
  const rememberModel = vi.fn();
  const doors = createAgentDoors({
    orchestrator: { createPane, createTeam, resumeSession, forkSession },
    deck: { workspaces: () => [ws], rememberModel },
    stage: { enterTeam },
    teamsIn,
  });
  const ref = { id: ws.id, instance: ws.instance };
  const team = (result: Partial<AgentDialogResult> = {}) =>
    doors.confirm({ workspace: ref, target: { kind: "new-team", suggestedName: "Team 2" }, result: { ...fresh(), ...result } });
  const member = (result: Partial<AgentDialogResult> = {}, cwd: string | null = "/repo") =>
    doors.confirm({
      workspace: ref,
      target: { kind: "member", teamId: "team-1", teamName: "api", cwd },
      result: { ...fresh(), ...result },
    });
  return { doors, ref, createPane, createTeam, resumeSession, forkSession, teamsIn, enterTeam, rememberModel, team, member };
}

describe("agent doors — a new team", () => {
  it("asks for the team under the name given, at the site asked, and enters the team the machine made", async () => {
    const h = setup();
    const outcome = await h.team({
      teamName: "docs",
      location: { kind: "new", path: "/base/kd-KeepDeck-2", branch: "kd/KeepDeck/2", baseBranch: "develop" },
    });
    expect(outcome).toEqual({ kind: "done" });
    expect(h.createTeam).toHaveBeenCalledWith({
      workspace: h.ref,
      name: "docs",
      site: { kind: "new", place: { path: "/base/kd-KeepDeck-2", branch: "kd/KeepDeck/2" }, base: "develop" },
    });
    // A new worktree's place is the machine's to refuse: nothing asks who
    // works there.
    expect(h.teamsIn).not.toHaveBeenCalled();
    expect(h.enterTeam).toHaveBeenCalledWith("ws-1", "team-2");
    expect(h.createPane).not.toHaveBeenCalled();
  });

  it("falls back to the suggested name when the dialog gave none", async () => {
    const h = setup(workspace(), {});
    await h.team({ location: { kind: "existing", path: "/elsewhere", branch: "" } });
    expect(h.createTeam).toHaveBeenCalledWith(expect.objectContaining({ name: "Team 2" }));
  });

  it("says a refusal in the door's words — the machine's, or a name a team here holds — and enters nothing", async () => {
    const h = setup();
    const held: IntentOutcome = { kind: "refused", refusal: { kind: "locationHeld" } };
    h.createTeam.mockResolvedValueOnce(held);
    expect(await h.team({ teamName: "docs", location: { kind: "new", path: "/base/x", branch: "kd/x" } })).toEqual({
      kind: "refused",
      door: "team",
      message: intentOutcomeText(held),
    });
    expect(await h.team({ teamName: " api " })).toMatchObject({
      kind: "refused",
      door: "team",
      message: expect.stringContaining("“api” already exists"),
    });
    expect(h.createTeam).toHaveBeenCalledTimes(1);
    expect(h.enterTeam).not.toHaveBeenCalled();
  });

  it("asks instead of refusing when the directory is another team's, and issues the SAME create on the answer", async () => {
    const h = setup(workspace(), { "/repo": ["team-1"] });
    const asked = await h.team({ teamName: "docs" });
    expect(asked).toMatchObject({ kind: "ask-shared", path: "/repo", holder: { teamId: "team-1", teamName: "api" } });
    expect(h.createTeam).not.toHaveBeenCalled();
    if (asked.kind !== "ask-shared") throw new Error("expected a question");

    expect(await asked.anyway()).toEqual({ kind: "done" });
    expect(h.createTeam).toHaveBeenCalledExactlyOnceWith({ workspace: h.ref, name: "docs", site: { kind: "root" } });
    expect(h.enterTeam).toHaveBeenCalledWith("ws-1", "team-2");
  });

  it("answers the create's refusal like any other — the workspace can go while the question stands", async () => {
    const h = setup(workspace(), { "/repo": ["team-1"] });
    const asked = await h.team({ teamName: "docs" });
    if (asked.kind !== "ask-shared") throw new Error("expected a question");
    const gone: IntentOutcome = { kind: "refused", refusal: { kind: "notFound" } };
    h.createTeam.mockResolvedValueOnce(gone);
    expect(await asked.anyway()).toEqual({ kind: "refused", door: "team", message: intentOutcomeText(gone) });
    expect(h.enterTeam).not.toHaveBeenCalled();
  });

  it("refuses a workspace that is gone before the team door is even asked", async () => {
    const old = workspace();
    const h = setup({ ...workspace(), instance: createWorkspaceInstance() });
    const outcome = await h.doors.confirm({
      workspace: { id: old.id, instance: old.instance },
      target: { kind: "new-team", suggestedName: "Team 2" },
      result: { ...fresh(), teamName: "docs" },
    });
    expect(outcome).toEqual({ kind: "refused", door: "team", message: WORKSPACE_GONE_MESSAGE });
    expect(h.createTeam).not.toHaveBeenCalled();
  });

  it("makes a team that names no agent — a team needs none", async () => {
    const h = setup();
    expect(await h.team({ agentType: null, teamName: "docs" })).toEqual({ kind: "done" });
    expect(h.createTeam).toHaveBeenCalledWith(expect.objectContaining({ site: { kind: "root" } }));
  });
});

describe("agent doors — a member", () => {
  it("seats a fresh member on the team by id, under the role picked, choosing no site — asked for by the person", async () => {
    const h = setup();
    expect(await h.member({ role: "impl-1", name: " Docs ", yolo: true })).toEqual({ kind: "done" });
    // What the person typed, as typed: the member's draft at the
    // orchestrator's door is what trims it and writes it sparse.
    expect(h.createPane).toHaveBeenCalledExactlyOnceWith({
      workspace: h.ref,
      pane: { agentType: "claude", name: " Docs ", yolo: true },
      team: "team-1",
      role: "impl-1",
      asker: "user",
    });
    expect(h.createTeam).not.toHaveBeenCalled();
    // The door enters nothing itself: what the person sees of the member
    // is its landing's.
    expect(h.enterTeam).not.toHaveBeenCalled();
  });

  it("remembers what an accepted fresh member was started on, the CLI's own settings too", async () => {
    const h = setup();
    const modelChoice = { id: "opus", effort: "high" };
    await h.member({ role: "impl-1", modelChoice });
    expect(h.createPane).toHaveBeenCalledWith(expect.objectContaining({ pane: { agentType: "claude", name: "", yolo: false, modelChoice } }));
    expect(h.rememberModel).toHaveBeenLastCalledWith(h.ref, "claude", modelChoice);
    await h.member({ role: "impl-1", modelChoice: null });
    expect(h.rememberModel).toHaveBeenLastCalledWith(h.ref, "claude", null);
  });

  it("remembers nothing of a refusal, a remote start, a continuation, or a dialog that asked about no model", async () => {
    const h = setup();
    const modelChoice = { id: "opus" };
    h.createPane.mockResolvedValueOnce(refusedWith({ kind: "teamFull" }));
    await h.member({ role: "impl-1", modelChoice });
    await h.member({ role: "impl-1", modelChoice, remoteEndpoint: "wss://vps" });
    await h.member({ role: "impl-1", modelChoice, session: { mode: "resume", handle } });
    await h.member({ role: "impl-1" });
    expect(h.createPane).toHaveBeenCalledTimes(3);
    expect(h.rememberModel).not.toHaveBeenCalled();
  });

  it("says the landing's refusal in the one spelling every door uses", async () => {
    const h = setup();
    h.createPane.mockResolvedValueOnce(refusedWith({ kind: "teamFull" }));
    expect(await h.member({ role: "impl-1" })).toEqual({ kind: "refused", door: "member", message: TEAM_FULL_MESSAGE });
  });

  it("resumes a picked session in place, with the name, mode and role chosen — asked for by the person", async () => {
    const h = setup();
    const outcome = await h.member({ name: " Lead ", yolo: true, role: "impl-1", session: { mode: "resume", handle } });
    expect(outcome).toEqual({ kind: "done" });
    expect(h.resumeSession).toHaveBeenCalledWith("ws-1", handle, { team: "team-1", name: " Lead ", yolo: true, role: "impl-1", asker: "user" });
    expect(h.createPane).not.toHaveBeenCalled();
  });

  it("forks a picked session INTO the team's directory, asked for by the person, and refuses while that directory is still being created", async () => {
    const h = setup();
    expect(await h.member({ role: "impl-1", session: { mode: "fork", handle } })).toEqual({ kind: "done" });
    expect(h.forkSession).toHaveBeenCalledWith("ws-1", handle, {
      name: "",
      yolo: false,
      role: "impl-1",
      team: "team-1",
      asker: "user",
    });

    // The team's directory as it stands now — not as the dialog saw it.
    const making = setup({ ...workspace(), teams: [{ id: "team-1", name: "api", location: { kind: "provisioning", intent: { repo: "/repo", path: "/base/w", index: 2 } } }] });
    expect(await making.member({ role: "impl-1", session: { mode: "fork", handle } })).toEqual({
      kind: "refused",
      door: "fork",
      message: "the team's directory is not there yet",
    });
    expect(making.forkSession).not.toHaveBeenCalled();
  });

  it("resumes only onto the directory the team works in now — a dialog opened before it moved is only advice", async () => {
    const h = setup({ ...workspace(), teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo/b" } }] });
    // The dialog still shows the team where the session was recorded.
    expect(await h.member({ role: "impl-1", session: { mode: "resume", handle } }, "/repo")).toEqual({
      kind: "refused",
      door: "resume",
      message: resumeBlockReason("elsewhere"),
    });
    expect(h.resumeSession).not.toHaveBeenCalled();
  });

  it("reports a continuation the machine refused, by the door it came through", async () => {
    const h = setup();
    h.resumeSession.mockResolvedValueOnce(refusedWith({ kind: "sessionHeld" }));
    expect(await h.member({ role: "impl-1", session: { mode: "resume", handle } })).toEqual({
      kind: "refused",
      door: "resume",
      message: "That conversation is already open in another agent.",
    });
    h.forkSession.mockResolvedValueOnce(refusedWith({ kind: "failed" }));
    expect(await h.member({ role: "impl-1", session: { mode: "fork", handle } })).toEqual({
      kind: "refused",
      door: "fork",
      message: ownerRefusalText({ kind: "failed" }),
    });
  });

  it.each([null, "", "  "])("refuses a member with no agent id (%j)", async (agentType) => {
    const h = setup();
    expect(await h.member({ agentType })).toEqual({ kind: "refused", door: "member", message: NO_AGENT_MESSAGE });
    expect(h.createPane).not.toHaveBeenCalled();
  });

  it("refuses a workspace that is gone — or replaced under the same id — without touching the orchestrator", async () => {
    const old = workspace();
    const h = setup({ ...workspace(), instance: createWorkspaceInstance() });
    const outcome = await h.doors.confirm({
      workspace: { id: old.id, instance: old.instance },
      target: { kind: "member", teamId: "team-1", teamName: "api", cwd: "/repo" },
      result: fresh(),
    });
    expect(outcome).toEqual({ kind: "refused", door: "member", message: WORKSPACE_GONE_MESSAGE });
    expect(h.createPane).not.toHaveBeenCalled();
    expect(h.createTeam).not.toHaveBeenCalled();
  });
});

describe("agent doors — an empty team's sessions list", () => {
  const empty = (): Workspace => ({
    ...workspace(),
    panes: [],
    teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo/wt" } }],
  });
  const resumed = (h: ReturnType<typeof setup>, teamId: string, session: typeof handle = handle) =>
    h.doors.resumeSession({ workspace: h.ref, teamId, handle: session, role: "lead" });

  it("resumes onto THIS team, by id, under the role picked — asked for by the person", async () => {
    const h = setup(empty());
    const here = { ...handle, cwd: "/repo/wt/" };
    expect(await resumed(h, "team-1", here)).toEqual({ kind: "done" });
    expect(h.resumeSession).toHaveBeenCalledWith("ws-1", here, { team: "team-1", role: "lead", asker: "user" });
  });

  it("refuses to resume onto a team a session was not recorded on, whatever offered it", async () => {
    const h = setup(empty());
    expect(await resumed(h, "team-1")).toEqual({ kind: "refused", door: "resume", message: resumeBlockReason("elsewhere") });
    expect(h.resumeSession).not.toHaveBeenCalled();
  });

  it("refuses a team that is gone", async () => {
    const h = setup(empty());
    expect(await resumed(h, "team-9")).toEqual({
      kind: "refused",
      door: "resume",
      message: WORKSPACE_GONE_MESSAGE,
    });
    expect(h.resumeSession).not.toHaveBeenCalled();
  });
});
