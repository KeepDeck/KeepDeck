import { beforeEach, describe, expect, it, vi } from "vitest";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import type { SpawnPlanContext } from "../spawnSpecs/plans";
import { createContinuationPlans } from "./continuationPlans";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import { roleFormsOf } from "../../presentation/roleInstructions";

// The plans a continued session builds run on the host (history.host.test.ts):
// the resume for the pane the machine minted, the fork's scaffolding, a resume
// its agent could not plan. Here is the owner's own rule — what each build is
// made from, and when there is none to make — with the plan builders it hands
// those facts to standing in for the plugins.
const builders = vi.hoisted(() => ({ fork: vi.fn(), resume: vi.fn() }));
vi.mock("../spawnSpecs", () => ({ buildForkSpec: builders.fork, buildResumeSpec: builders.resume }));
vi.mock("../roleCatalogManager", () => ({ getRoleCatalog: () => shipped }));

const W = { id: "ws-a", instance: createWorkspaceInstance() };
const SOURCE = { agent: "cli-a", session: "s-1" };
const START = { instance: W.instance, cwd: "/recorded", binding: null };
const DISCARD = { plugin: "cli-a", onceStarted: [], ifNeverStarted: [] };
const ctx: SpawnPlanContext = { bridgeDir: "/b", bridgeSocket: "/b/s", paneBridgeDir: async (pane) => `/b/${pane}`, lastModel: async () => undefined };
const asked = (role: string, yolo?: boolean) => ({ agentType: "cli-a", role, ...(yolo !== undefined && { yolo }) });

const resuming = (role: string, yolo?: boolean) => ({ ...asked(role, yolo), session: { id: SOURCE.session } });

function plans(context: SpawnPlanContext | null = ctx) {
  return createContinuationPlans({
    plugins: { agents: () => [], installed: () => undefined, cliVersion: async () => null },
    spawnContext: { get: () => context, subscribe: () => () => {} },
    skillsAsk: () => async () => null,
    mcpAccess: async () => ({ entries: [] }),
    armCwd: async () => {},
  });
}

/** What each build was handed: its pane, its YOLO, and what it knew of the
 * conversation. */
const forks = () => builders.fork.mock.calls.map(([, , facts, , fork]) => ({ pane: facts.paneId, yolo: facts.yolo, transcript: fork.transcriptPath }));
const resumes = () => builders.resume.mock.calls.map(([, , facts]) => ({ pane: facts.paneId, yolo: facts.yolo, branch: facts.branch }));

const PLAN = { op: 6, index: 0 };

describe("createContinuationPlans", () => {
  beforeEach(() => {
    builders.fork.mockReset().mockResolvedValue(DISCARD);
    builders.resume.mockReset().mockResolvedValue(true);
  });

  it("uses each new assignment even for two plans from the same source session", async () => {
    const owner = plans();
    owner.expect("ws-a", SOURCE, { workspace: W, cwd: "/repo" });
    const common = { workspace: "ws-a", source: SOURCE, plan: PLAN };
    await owner.buildResume({ ...common, start: START, pane: "a", draft: resuming("reviewer-2") });
    await owner.buildFork({ ...common, pane: "b", cwd: "/wt", draft: asked("impl") });
    expect(builders.resume.mock.calls[0][2]).toMatchObject({ roleId: "reviewer", role: roleFormsOf(shipped, "reviewer").full });
    expect(builders.fork.mock.calls[0][2]).toMatchObject({ roleId: "impl", role: roleFormsOf(shipped, "impl").full });
  });

  it("refuses, as its own kind, a build nobody in this run asked for — before it reads the draft", async () => {
    const owner = plans(null);
    expect(await owner.buildResume({ workspace: "ws-a", pane: "pane-9", source: SOURCE, draft: null, plan: PLAN })).toEqual({ kind: "refused", why: { kind: "notAsked" } });
    expect(await owner.buildFork({ workspace: "ws-a", pane: "pane-9", source: SOURCE, cwd: "/repo", draft: asked("lead"), plan: PLAN })).toEqual({
      kind: "refused",
      why: { kind: "notAsked" },
    });
    owner.expect(W.id, SOURCE, { workspace: W, cwd: "/fork-source" });
    expect(await owner.buildResume({ workspace: W.id, pane: "pane-9", source: SOURCE, draft: resuming("lead"), plan: PLAN })).toEqual({
      kind: "refused", why: { kind: "notAsked" },
    });
    expect(builders.resume).not.toHaveBeenCalled();
    expect(builders.fork).not.toHaveBeenCalled();
  });

  it("refuses a draft it cannot read, and a build before the spawn context — never a plan from nothing", async () => {
    const owner = plans();
    expect(await owner.buildResume({ start: START, workspace: "ws-a", pane: "pane-9", source: SOURCE, draft: { agentType: "cli-a" }, plan: PLAN })).toEqual({
      kind: "refused",
      why: { kind: "unreadable", what: "agent" },
    });
    const early = plans(null);
    await expect(early.buildResume({ start: START, workspace: "ws-a", pane: "pane-9", source: SOURCE, draft: resuming("lead"), plan: PLAN })).rejects.toThrow(/spawn context/);
  });

  it("never carries a fork transcript across workspace instances", async () => {
    const owner = plans();
    owner.expect(W.id, SOURCE, { workspace: W, cwd: "/old", transcriptPath: "/old/log" });
    owner.expect(W.id, SOURCE, { workspace: { ...W, instance: createWorkspaceInstance() }, cwd: "/new" });
    const args = { workspace: W.id, source: SOURCE, draft: asked("lead"), plan: PLAN };
    await owner.buildFork({ ...args, pane: "a", cwd: "/new" });
    expect(forks()[0].transcript).toBeUndefined();
  });

  it("refuses a prepared local conversation under another agent, endpoint or session", async () => {
    const owner = plans();
    owner.expect(W.id, SOURCE, { workspace: W, cwd: "/repo" });
    for (const change of [{ agentType: "other" }, { location: { kind: "remote", endpoint: "wss://remote" } }, { session: { id: "other" } }]) {
      const args = { workspace: W.id, source: SOURCE, pane: "a", draft: { ...asked("lead"), ...change }, plan: PLAN };
      expect((await owner.buildFork({ ...args, cwd: "/repo" })).kind).toBe("refused");
      expect((await owner.buildResume({ ...args, start: START, draft: { ...resuming("lead"), ...change } })).kind).toBe("refused");
    }
    expect(builders.fork).not.toHaveBeenCalled();
    expect(builders.resume).not.toHaveBeenCalled();
  });

  it("builds each continuation of one conversation from its own ask, and keeps what is known of the conversation for every one", async () => {
    const owner = plans();
    // Only the first lookup found the transcript. The resume has its own start.
    owner.expect("ws-a", SOURCE, { workspace: W, cwd: "/repo", transcriptPath: "/t/s-1.jsonl" });
    owner.expect("ws-a", SOURCE, { workspace: W, cwd: "/repo" });

    expect(await owner.buildFork({ workspace: "ws-a", pane: "pane-1", source: SOURCE, cwd: "/wt/1", draft: asked("impl-1"), plan: PLAN })).toEqual({ kind: "built", value: DISCARD });
    await owner.buildFork({ workspace: "ws-a", pane: "pane-2", source: SOURCE, cwd: "/wt/2", draft: asked("impl-2", true), plan: PLAN });
    expect(await owner.buildResume({ workspace: "ws-a", pane: "pane-3", source: SOURCE, start: { ...START, branch: "main" }, draft: resuming("impl-3", true), plan: PLAN })).toEqual({ kind: "built", value: null });
    // The machine's retry of a step finds the same facts.
    await owner.buildFork({ workspace: "ws-a", pane: "pane-1", source: SOURCE, cwd: "/wt/1", draft: asked("impl-1"), plan: PLAN });

    // Each plan named by the machine's command it was built for.
    expect(builders.fork.mock.calls[0][5]).toEqual(PLAN);
    expect(builders.resume.mock.calls[0][7]).toEqual(PLAN);
    expect(builders.resume.mock.calls[0][2].cwd).toBe(START.cwd);
    expect(forks()).toEqual([
      { pane: "pane-1", yolo: undefined, transcript: "/t/s-1.jsonl" },
      { pane: "pane-2", yolo: true, transcript: "/t/s-1.jsonl" },
      { pane: "pane-1", yolo: undefined, transcript: "/t/s-1.jsonl" },
    ]);
    expect(resumes()).toEqual([{ pane: "pane-3", yolo: true, branch: "main" }]);
  });
});
