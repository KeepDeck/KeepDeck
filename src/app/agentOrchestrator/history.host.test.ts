// @vitest-environment happy-dom
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import type { SessionHandle } from "../../domain/journal";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import { commandsHeard, useHost } from "../../testing/host/host";
import { startDeck, type Deck } from "../../testing/host/deck";
import { STUB_AGENT, type StubAgentControl } from "../../testing/host/stubPlugin";
import { assignmentCommand, expectAssignment } from "./assignment.test-support";

/**
 * A recorded conversation continued into a new agent, end to end on the
 * app itself: what the page asks of the machine, what the plugin's hook is
 * asked to build, and the agent that rises — resumed in the conversation,
 * or forked into a new one copied from it.
 */
describe("a recorded conversation continued, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  const open = async (told: Partial<StubAgentControl> = {}) => (deck = await startDeck(host(), told));
  const expectReviewer = (d: Deck, pane: string, team: string, mark: number) => {
    const assignmentUuid = expectAssignment(d, pane, team, "reviewer-1");
    expect(assignmentCommand(commandsHeard(host(), "addPane", mark), pane)).toMatchObject({ pane, team, assignmentUuid });
  };
  const record = (over: Partial<SessionHandle> = {}): SessionHandle => ({ agent: STUB_AGENT, sessionId: "s-1", cwd: host().work, ...over });
  /** The one continue the page asked of the machine. */
  const continued = (d: Deck): Extract<Intent, { kind: "continue" }> => {
    const asked = d.intents().filter((intent): intent is Extract<Intent, { kind: "continue" }> => intent.kind === "continue");
    expect(asked).toHaveLength(1);
    return asked[0];
  };
  const minted = (outcome: Awaited<ReturnType<Deck["runtime"]["orchestrator"]["resumeSession"]>>) => {
    if (outcome.kind !== "accepted") throw new Error(`not taken: ${JSON.stringify(outcome)}`);
    const pane = outcome.minted.panes[0];
    if (!pane) throw new Error("no pane minted");
    return pane;
  };
  const folder = (name: string) => {
    const path = join(host().work, name);
    mkdirSync(path, { recursive: true });
    return path;
  };

  describe("a resume", () => {
    it("lands on the team it names, under the role picked, and rises in the conversation", async () => {
      const d = await open();
      const { project, paneId } = await d.agentUp();
      const team = d.pane(paneId).team.teamId;
      const mark = host().tape.length;
      const pane = minted(await d.runtime.orchestrator.resumeSession(project.id, record({ yolo: true }), { role: "reviewer-1", yolo: false, team, asker: "agent" }));
      // One intent, the member the machine is to make: the override is the
      // person's, and it reaches the member.
      expect(continued(d)).toEqual({
        kind: "continue",
        project: project.id,
        landing: expect.objectContaining({ kind: "history", team }),
        source: { agent: STUB_AGENT, session: "s-1" },
        how: "resume",
        member: { agentType: STUB_AGENT, role: "reviewer-1", session: { id: "s-1" }, landing: { asker: "agent" } },
      });
      expect(await d.upAndBound(pane)).toBe("s-1");
      expectReviewer(d, pane, team, mark);
      expect(d.launches(pane)).toEqual([{ pane, args: expect.arrayContaining(["--resume", "s-1"]), cwd: host().work }]);
      const plan = d.stub.plans.find((asked) => asked.hook === "resume");
      expect(plan?.input).toMatchObject({ paneId: pane, cwd: host().work });
      expect(plan?.input.yolo ?? false).toBe(false);
    });

    it("resumes in the recorded folder on the named team after it moved to a shared folder", async () => {
      const original = folder("original");
      const shared = folder("shared");
      const projectId = "ws-1";
      const team = "team-2";
      writeFileSync(join(host().home, "deck.json"), JSON.stringify({
        version: 19, minVersion: 19, activeId: projectId,
        workspaces: [{
          id: projectId, name: "Loaded", cwd: shared, worktreeBaseDir: null,
          folders: [{ id: "shared", path: shared }, { id: "original", path: original }],
          teams: ["team-1", team].map(id => ({ id, name: "k0", cwd: shared, target: { kind: "main", folderId: "shared" } })),
          panes: [],
        }],
      }));
      const source = record({ cwd: original });
      writeFileSync(join(host().home, "journal.jsonl"), JSON.stringify({
        v: 1, e: "record", wsId: projectId,
        record: { ...source, branch: "review", teamId: team, state: "closed", boundAt: "1", endedAt: "2" },
      }) + "\n");
      const path = ".stub/config";
      const d = await open({
        armPlan(_input, output) {
          output.cwd.push({ kind: "file", path, content: "ready" });
        },
      });
      await host().until("the loaded project is ready", () => d.settled());
      const opening = host().hold({ request: "pty_open" });
      const pane = minted(await d.runtime.orchestrator.resumeSession(projectId, source, { team, role: "lead", asker: "agent" }));
      try {
        await opening.caught;
        expect(readFileSync(join(original, path), "utf8")).toBe("ready");
        expect(existsSync(join(shared, path))).toBe(false);
      } finally {
        opening.release();
      }
      expect(d.pane(pane).team.teamId).toBe(team);
      expect(d.pane(pane).start).toEqual({ kind: "fixed", cwd: original, branch: "review" });
      expect(d.stub.plans.find(plan => plan.hook === "resume")?.input).toMatchObject({ cwd: original, branch: "review" });
      expect(await d.upAndBound(pane)).toBe("s-1");
      expect(d.launches(pane)[0]?.cwd).toBe(original);
    });

    it("fails a resume its agent could not plan, rather than raise an agent with no plan — or another conversation", async () => {
      const d = await open();
      const project = await d.projectUp();
      const team = await d.teamUp("api", { kind: "root" });
      d.stub.resumePlanFails = "the plugin cannot open s-1";
      const outcome = await d.runtime.orchestrator.resumeSession(project.id, record(), { role: "lead", team, asker: "agent" });
      // The plan is the machine's to ask for: its failure is the step's,
      // and the member never lands.
      await host().until("the continue is over", () => d.settled());
      expect(outcome.kind === "accepted" ? d.project().panes : []).toEqual([]);
      expect(host().tape.filter(({ line }) => line.includes('"cmd":"pty_open"'))).toEqual([]);
      expect(d.stub.plans.map((asked) => asked.hook)).toEqual(["resume"]);
    });

    it("resumes by the person's ask: a conversation its agent rejects is tried once more, never quietly started over", async () => {
      const d = await open();
      const project = await d.projectUp();
      const team = await d.teamUp("api", { kind: "root" });
      d.stub.rejectResumes = 2;
      const pane = minted(await d.runtime.orchestrator.resumeSession(project.id, record(), { role: "lead", team, asker: "agent" }));
      await host().until("its agent rejected the conversation", () => d.launches(pane).length === 1 && d.slot(pane) === "exited", 15_000);
      // Heard as the window hears an exit: one quiet retry, on the same
      // conversation…
      expect(await d.runtime.orchestrator.exitObserved(project.id, pane, 1)).toBe(true);
      await host().until("resumed again, and rejected again", () => d.launches(pane).length === 2 && d.slot(pane) === "exited", 15_000);
      expect(d.launches(pane)[1]?.args).toEqual(expect.arrayContaining(["--resume", record().sessionId]));
      // …and no further: no fresh conversation in its place.
      expect(await d.runtime.orchestrator.exitObserved(project.id, pane, 1)).toBe(false);
      await d.decidedAnew();
      expect(d.cause(pane)).toBe("exited");
      expect(d.launches(pane)).toHaveLength(2);
    });

    it("answers the machine's refusal, and the page writes nothing of its own", async () => {
      const d = await open();
      const { project, paneId, session } = await d.agentUp();
      const before = { panes: d.project().panes, teams: d.project().teams };
      // The conversation runs in an agent already: the machine refuses a
      // second one into it.
      const outcome = await d.runtime.orchestrator.resumeSession(project.id, record({ sessionId: session }), { role: "impl-1", team: d.pane(paneId).team.teamId, asker: "agent" });
      expect(outcome.kind).toBe("refused");
      expect({ panes: d.project().panes, teams: d.project().teams }).toEqual(before);
      // Nothing rose in it: the one process is the agent's own.
      expect(host().tape.filter(({ line }) => line.includes('"cmd":"pty_open"'))).toHaveLength(1);
    });
  });

  describe("a fork", () => {
    it("lands a member with no conversation yet on the team it names, in its folder; the hook forks the record into it", async () => {
      const d = await open();
      const project = await d.projectUp();
      const target = folder("elsewhere");
      const team = await d.teamUp("api", { kind: "existing", cwd: target });
      const source = record({ cwd: folder("old"), transcriptPath: "/t/s-1.jsonl" });
      const pane = minted(await d.runtime.orchestrator.forkSession(project.id, source, { role: "lead", team, asker: "agent" }));
      const intent = continued(d);
      expect(intent.how).toBe("fork");
      // The fork's new conversation arrives later, by its binding.
      expect(intent.member).toEqual({ agentType: STUB_AGENT, role: "lead", landing: { asker: "agent" } });
      expect(intent.landing).toEqual({ kind: "team", team });
      const conversation = await d.upAndBound(pane);
      expect(conversation).not.toBe("s-1");
      const plan = d.stub.plans.find((asked) => asked.hook === "fork");
      expect(plan?.input).toMatchObject({ paneId: pane, cwd: target, sessionId: "s-1", sourceCwd: source.cwd, transcriptPath: "/t/s-1.jsonl" });
      await d.type(pane, "pwd");
      await host().until("the fork runs in the selected team's folder", () => d.output(pane).split("\n").includes(`stub: cwd ${target}`));
      expect(host().tape.some(({ line }) => line.includes('"cmd":"lifecycle_hook_ended"'))).toBe(true);
      // The step answers the scaffolding the plugin declared — none, for
      // the stub — as data, under the plugin's name.
      const answered = host().tape.find(({ way, line }) => way === "page →" && line.includes('"kind":"forked"'));
      expect(answered?.line).toContain('"discard":{"plugin":"keepdeck.test-stub","onceStarted":[],"ifNeverStarted":[]}');
    });

    it("leaves the file out when nobody knows it — the plugin decides whether it needs one", async () => {
      const d = await open();
      const project = await d.projectUp();
      const team = await d.teamUp("api", { kind: "existing", cwd: folder("elsewhere") });
      const pane = minted(await d.runtime.orchestrator.forkSession(project.id, record(), { role: "lead", team, asker: "agent" }));
      await d.upAndBound(pane);
      const plan = d.stub.plans.find((asked) => asked.hook === "fork");
      expect(plan && "transcriptPath" in plan.input).toBe(false);
    });

    it("lands under the role picked, and carries the YOLO override to the plan", async () => {
      const d = await open();
      const project = await d.projectUp();
      const team = await d.teamUp("api", { kind: "existing", cwd: folder("elsewhere") });
      await d.upAndBound(await d.addAgent({ role: "lead", team }));
      const mark = host().tape.length;
      const pane = minted(await d.runtime.orchestrator.forkSession(project.id, record(), { role: "reviewer-1", yolo: true, team, asker: "agent" }));
      expect(continued(d).landing).toEqual({ kind: "team", team });
      await d.upAndBound(pane);
      expectReviewer(d, pane, team, mark);
      expect(d.pane(pane).yolo).toBe(true);
      expect(d.stub.plans.find((asked) => asked.hook === "fork")?.input).toMatchObject({ yolo: true });
    });
  });
});
