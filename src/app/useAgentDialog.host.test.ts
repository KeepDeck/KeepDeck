// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { flushed } from "../testing/host/stage";
import { afterEach, describe, expect, it } from "vitest";
import { dialogHeld, type useAgentDialog as UseAgentDialog } from "./useAgentDialog";
import { rosterDoors } from "../ipc/roles";
import { callsOf, pageLogged, useHost } from "../testing/host/host";
import { quitAfter, startDeck, type Deck } from "../testing/host/deck";
import { mountInPage } from "../testing/host/page";
import { field } from "../testing/host/tails";
import { STUB_AGENT, type StubAgentControl } from "../testing/host/stubPlugin";

/** What the agent dialog hook holds, as the app's controller hands it. */
type Flow = ReturnType<typeof UseAgentDialog>;

/**
 * The agent dialog on the app itself: the hook mounted in the deck's own
 * page over what the app's controller hands it — the deck, the agents its
 * plugins declare, the panes its run view holds back, and the doors that
 * land a confirmed dialog — with the machine answering where a team goes.
 */
describe("the agent dialog, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;
  let unmount: (() => void) | null = null;

  afterEach(() => {
    unmount?.();
    unmount = null;
    deck?.dispose();
    deck = null;
  });

  const open = async (told: Partial<StubAgentControl> = {}) => (deck = await startDeck(host(), told));
  const until = (label: string, ok: () => boolean, ms = 15_000) => host().until(label, ok, ms);
  /** The page's own log lines that carry `text`, in order. */
  const logged = (text: string) => pageLogged(host(), text);

  /** Mount the hook in the deck's page, as `useAppController` does — its
   * modules the deck's own, loaded after it started. What it reports a
   * failure with is kept. */
  async function dialogOn(d: Deck) {
    const { useAgentDialog } = await import("./useAgentDialog");
    const { useDeck } = await import("./useDeck");
    const { useAgentsFrom } = await import("./useAgents");
    const { useAgentRunView } = await import("./useAgentRunView");
    const { paneYoloReader } = await import("./usePaneRunsYolo");
    const runsYolo = paneYoloReader(d.runtime.statusTracker, d.runtime.orchestrator);
    const failures: string[] = [];
    const notices = {
      onResumeFailed: (message: string) => failures.push(`resume: ${message}`),
      onForkFailed: (message: string) => failures.push(`fork: ${message}`),
      onCreateFailed: (message: string) => failures.push(`create: ${message}`),
      onTeamFailed: (message: string) => failures.push(`team: ${message}`),
      onPlaceFailed: (message: string) => failures.push(`place: ${message}`),
    };
    const mounted = await mountInPage(d, (): Flow => {
      const shown = useDeck(d.runtime.deckStore);
      const { agents } = useAgentsFrom(d.runtime.plugins);
      const view = useAgentRunView(d.runtime.orchestrator);
      return useAgentDialog(shown, agents, notices, view.blocked, d.runtime.agentDoors, d.runtime.sessionIndex.storeId, runsYolo, d.runtime.modelCatalogs);
    });
    unmount = mounted.unmount;
    return { flow: mounted.current, failures };
  }

  /** A new worktree where the machine puts one, as the form takes it. */
  const freePlace = async (d: Deck) => {
    const { locationFor } = await import("../ipc/lifecycle");
    const { place, source } = await locationFor(d.workspace().id, null, d.workspace().folders[0].id);
    if (!place || !source) throw new Error("no free place");
    return { kind: "new" as const, ...place, source };
  };
  /** The workspace's own folder, picked in the form. */
  const mainFolder = (d: Deck) => ({ kind: "main" as const, folderId: d.workspace().folders[0].id });

  /** The first workspace's first team. */
  const teamOf = (d: Deck) => {
    const teamId = d.workspace().teams?.[0]?.id;
    if (!teamId) throw new Error("no team on the deck");
    return teamId;
  };
  /** The dialog's lines about `teamId`'s dialogs, as said: what opened, each
   * flip, what was sent. */
  const trail = (teamId: string) => logged(`${teamId}: `).map((line) => line.replace(/^.*?\] /, "")).filter((line) => /dialog (opened|confirmed)|toggled/.test(line));
  /** The panes the deck holds now that it did not before. */
  const newPanes = (d: Deck, before: readonly string[]) => d.workspace().panes.filter((pane) => !before.includes(pane.id));

  describe("what a confirmed dialog says", () => {
    it("says in the log what YOLO a confirmed member dialog sent", async () => {
      const d = await open({ yolo: true });
      await d.agentUp();
      const teamId = teamOf(d);
      const { flow } = await dialogOn(d);
      for (const [yolo, role] of [[true, "impl-1"], [false, "impl-2"]] as const) {
        await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
        await act(async () => {
          flow().confirm({ agentType: "stub", name: "", yolo, role });
        });
      }
      await until("both are said", () => logged("dialog confirmed").length === 2);
      expect(trail(teamId).filter((line) => line.includes("confirmed"))).toEqual([
        `${teamId}: member dialog confirmed — stub, YOLO on`,
        `${teamId}: member dialog confirmed — stub, YOLO off`,
      ]);
    });

    it("says why YOLO is off for an agent whose plugin declares none", async () => {
      const d = await open({ yolo: false });
      await d.agentUp();
      const teamId = teamOf(d);
      const { flow } = await dialogOn(d);
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", yolo: false, role: "impl-1" });
      });
      await until("it is said", () => logged("dialog confirmed").length === 1);
      expect(trail(teamId).filter((line) => line.includes("confirmed"))).toEqual([`${teamId}: member dialog confirmed — stub, YOLO off (the agent declares no YOLO)`]);
    });

    it("says no YOLO either way for a dialog that lands no agent", async () => {
      const d = await open({ yolo: true });
      d.gitRepo();
      await d.agentUp();
      const teamId = teamOf(d);
      const { flow } = await dialogOn(d);
      // "+ Team" submits its hidden picker's agent and the YOLO default; it
      // lands an empty team, so neither is what happened.
      await act(async () => flow().openFor(d.workspace()));
      const location = await freePlace(d);
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", location, yolo: true, teamName: "docs" });
      });
      await until("the form is closed", () => flow().dialog === null);
      // A member confirmed with no agent picked is refused: no YOLO either.
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
      await act(async () => {
        flow().confirm({ agentType: null, name: "", yolo: false });
      });
      await until("both are said", () => logged("dialog confirmed").length === 2);
      expect(logged("dialog confirmed")).toEqual([expect.stringMatching(/new-team dialog confirmed — no agent, YOLO n\/a$/), expect.stringMatching(/member dialog confirmed — no agent, YOLO n\/a$/)]);
    });

    it("traces a member dialog's YOLO from where it started, through every flip, to what it sent", async () => {
      // The lead ran in YOLO, so its Fork opens on, and the reviewer's opens
      // off; a fresh member opens on the global default — off.
      const d = await open({ yolo: true });
      await d.workspaceUp();
      const lead = await d.addAgent({ role: "lead", yolo: true });
      const session = await d.upAndBound(lead);
      const teamId = teamOf(d);
      const reviewer = await d.memberUp(teamId, "reviewer");
      const { flow } = await dialogOn(d);
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
      act(() => flow().yoloToggled(true));
      act(() => flow().yoloToggled(false));
      act(() => flow().yoloToggled(true));
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", yolo: true, role: "impl-1" });
      });
      // A flip with no dialog open belongs to no trail.
      act(() => flow().yoloToggled(false));
      await act(async () => flow().forkPaneSession(d.workspace().id, lead));
      const fork = flow().dialog?.preset;
      if (!fork) throw new Error("no fork dialog");
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", yolo: true, role: "impl-2", session: { mode: "fork", handle: fork.handle } });
      });
      await act(async () => flow().forkPaneSession(d.workspace().id, reviewer));
      await until("the last dialog opened", () => trail(teamId).length === 8);
      expect(trail(teamId)).toEqual([
        `${teamId}: member dialog opened — YOLO starts off, the global default`,
        `${teamId}: YOLO toggled on in the dialog`,
        `${teamId}: YOLO toggled off in the dialog`,
        `${teamId}: YOLO toggled on in the dialog`,
        `${teamId}: member dialog confirmed — stub, YOLO on`,
        `${teamId}: member dialog opened — YOLO starts on, as its source session ran`,
        `${teamId}: member dialog confirmed — stub, fork of ${session}, YOLO on`,
        `${teamId}: member dialog opened — YOLO starts off, as its source session ran`,
      ]);
    });
  });

  describe("what the machine answers", () => {
    it("says so when the machine refuses the member it was asked for", async () => {
      // The dialog has closed by the time the answer comes back: a refusal
      // dropped is an agent the person asked for that never appears.
      const d = await open();
      await d.agentUp();
      const teamId = teamOf(d);
      const { flow, failures } = await dialogOn(d);
      const before = d.workspace().panes.map((pane) => pane.id);
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
      // Its lead is the one lead the team has.
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", yolo: false, role: "lead" });
      });
      await until("the refusal is said", () => failures.length > 0);
      expect(failures).toEqual([expect.stringMatching(/^create: .+/)]);
      expect(newPanes(d, before)).toEqual([]);
    });

    it("sends a picked base branch with the new team's site, and lands the team alone", async () => {
      const d = await open();
      d.gitRepo();
      execFileSync("git", ["branch", "develop"], { cwd: host().work });
      await d.workspaceUp();
      const { flow } = await dialogOn(d);
      await act(async () => flow().openFor(d.workspace()));
      const place = await freePlace(d);
      const asked = d.intents().length;
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", location: { ...place, baseBranch: "develop" }, yolo: false, teamName: "docs" });
      });
      await until("the team is asked for", () => d.intents().length > asked);
      expect(d.intents().slice(asked)).toEqual([
        expect.objectContaining({ site: { kind: "new", place: { path: place.path, branch: place.branch }, base: "develop", source: place.source } }),
      ]);
      await until("the team stands", () => (d.workspace().teams ?? []).some((made) => made.name === "docs"));
      expect(d.workspace().panes).toEqual([]);
    });
  });

  describe("starting from a session", () => {
    /** A session the stub can take up — as a CLI's own store holds one
     * recorded in the team's directory. */
    const handle = () => ({ agent: "stub", sessionId: "s-old", cwd: host().work, title: "auth" });
    /** The continuations the page asked of the machine since `from`. */
    const continued = (d: Deck, from: number) => d.intents().slice(from).filter((intent) => intent.kind === "continue");
    const history = (ws: ReturnType<Deck["workspace"]>, team: string) => ({
      kind: "history", team,
      read: expect.objectContaining({ workspace: ws.id, instance: ws.instance, cwd: host().work, records: [] }),
    });
    /** A member dialog confirmed to start from the session, as `mode`. */
    const startFrom = async (d: Deck, flow: () => Flow, mode: "resume" | "fork", over: { name?: string; yolo?: boolean; role: string }) => {
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId: teamOf(d) }));
      await act(async () => {
        flow().confirm({ agentType: "stub", name: over.name ?? "", yolo: over.yolo ?? false, role: over.role, session: { mode, handle: handle() } });
      });
    };

    it("resumes onto the team with the pane's name and YOLO", async () => {
      const d = await open({ yolo: true });
      await d.agentUp();
      const teamId = teamOf(d);
      const { flow } = await dialogOn(d);
      const from = d.intents().length;
      await startFrom(d, flow, "resume", { name: "  api  ", yolo: true, role: "impl-1" });
      await until("it is asked for", () => continued(d, from).length === 1);
      expect(continued(d, from)).toEqual([
        expect.objectContaining({ how: "resume", landing: history(d.workspace(), teamId), source: { agent: "stub", session: "s-old" }, member: expect.objectContaining({ name: "api", yolo: true, role: "impl-1" }) }),
      ]);
      expect(d.intents().slice(from).some((intent) => intent.kind === "seat")).toBe(false);
    });

    it("asks for a continued member trimmed and sparse: no name for a blank one, no YOLO for one off", async () => {
      // The continue door hands its YOLO on as an explicit false; what is
      // written is the member's draft at the door's.
      const d = await open({ yolo: true });
      await d.agentUp();
      const { flow } = await dialogOn(d);
      const from = d.intents().length;
      await startFrom(d, flow, "resume", { name: "   ", yolo: false, role: "impl-1" });
      await until("it is asked for", () => continued(d, from).length === 1);
      const [intent] = continued(d, from);
      const member = intent?.kind === "continue" ? intent.member : undefined;
      expect(member).toMatchObject({ role: "impl-1" });
      expect(member).not.toHaveProperty("yolo");
      expect(member).not.toHaveProperty("name");
    });

    it("tells the picker, and an empty team's Fork, how each found session ran, as the journal recorded it — the dialog's own workspace first", async () => {
      // The index knows sessions, not modes: what a continuation's YOLO
      // starts from is the journal's, in any workspace — the dialog's own
      // answering first, whichever is active — and a session no journal
      // recorded stays unknown.
      const d = await open({ history: true, yolo: true });
      const one = await d.workspaceUp();
      const team = await d.teamUp("one", { kind: "root" }, one);
      const ran = async (yolo: boolean) => {
        const paneId = await d.addAgent({ role: "lead", team, yolo });
        const session = await d.upAndBound(paneId);
        const mark = host().tape.length;
        await d.closeAgent(paneId);
        await until("Close has released the session", () => d.over(mark));
        return session;
      };
      const inYolo = await ran(true);
      const without = await ran(false);
      const twice = await ran(false);
      // Taken up again in another workspace, in YOLO this time.
      const elsewhere = join(host().home, "two");
      mkdirSync(elsewhere);
      const two = await d.anotherWorkspace("two", elsewhere);
      await flushed(host(), d);
      await d.deckSaved();
      await until("the previous operation has settled", () => d.decided());
      const there = await d.teamUp("there", { kind: "existing", cwd: host().work }, two, { share: true });
      const resumed = await d.runtime.orchestrator.resumeSession(two.id, { agent: STUB_AGENT, sessionId: twice, cwd: host().work }, { team: there, role: "lead", yolo: true, asker: "agent" });
      expect(resumed.kind).toBe("accepted");
      await until("it ran there in YOLO", () => (d.runtime.deckStore.getSnapshot().journal.records[two.id] ?? []).some((record) => record.sessionId === twice && record.yolo === true));
      // A team with nobody on it, in a folder none of them ran in.
      await flushed(host(), d);
      await d.deckSaved();
      await until("the previous operation has settled", () => d.decided());
      const empty = await d.teamUp("empty", { kind: "root" }, two);
      // One the agent's store holds that never ran on this deck.
      writeFileSync(join(d.stub.storeDir, "never-here.jsonl"), `${JSON.stringify({ type: "turn", role: "user", text: "never on a deck" })}\n`);
      // The journal lists the first workspace first, and it is the active one.
      const { createDeckActions } = await import("./deckActions");
      createDeckActions(d.runtime.deckStore).selectWorkspace(one.id);
      const { flow } = await dialogOn(d);
      const dialogWs = d.runtime.deckStore.getSnapshot().workspaces.find((ws) => ws.id === two.id);
      if (!dialogWs) throw new Error("the second workspace left the deck");
      await act(async () => flow().openFor(dialogWs, { kind: "member", teamId: there }));
      // Read fresh, as the picker asks for its agent's store.
      const index = d.runtime.sessionIndex;
      const before = index.snapshot().revision;
      index.ensureFresh(STUB_AGENT);
      await until("the agent's store is read", () => !index.snapshot().scanning && index.snapshot().revision > before);
      const page = await flow().searchSessions(STUB_AGENT, "", 50, 0);
      expect(Object.fromEntries(page.rows.map((row) => [row.handle.sessionId, row.ranYolo ?? "unknown"]))).toEqual({
        [inYolo]: true,
        [without]: false,
        [twice]: true,
        "never-here": "unknown",
      });

      // The empty team's list forks the same finds: each opens the dialog on
      // that session and the role picked there, and launches nothing itself.
      act(() => flow().cancel());
      const from = d.intents().length;
      const opened: Record<string, boolean | "unknown"> = {};
      for (const { handle: found } of page.rows) {
        await act(async () => flow().continueSession(dialogWs, empty, "fork", found, "lead"));
        const dialog = flow().dialog;
        expect(dialog).toMatchObject({ workspace: { id: two.id }, target: { kind: "member", teamId: empty }, role: "lead", preset: { mode: "fork", handle: found } });
        expect(dialog && dialogHeld(dialog, [dialogWs])).toEqual([]);
        opened[found.sessionId] = dialog?.preset?.ranYolo ?? "unknown";
        act(() => flow().cancel());
      }
      expect(opened).toEqual({ [inYolo]: true, [without]: false, [twice]: true, "never-here": "unknown" });
      expect(continued(d, from)).toEqual([]);

      // Resume asks nothing more: it goes to the team in the session's folder.
      const resumable = page.rows.find((row) => row.handle.sessionId === without);
      if (!resumable) throw new Error("the session is not in the list");
      await act(async () => flow().continueSession(dialogWs, there, "resume", { ...resumable.handle, cwd: host().work }, "impl"));
      expect(flow().dialog).toBeNull();
      await until("the resume is asked for", () => continued(d, from).length === 1);
      expect(continued(d, from)).toEqual([expect.objectContaining({ how: "resume", landing: history(dialogWs, there), source: { agent: "stub", session: without }, member: expect.objectContaining({ role: "impl" }) })]);

      // One that ran in YOLO is shown first, its row not saying so: found in
      // its own workspace or from another, on the session and role picked.
      const ranOn = page.rows.find((row) => row.handle.sessionId === inYolo);
      const own = d.runtime.deckStore.getSnapshot().workspaces.find((ws) => ws.id === one.id);
      if (!ranOn || !own) throw new Error("the first workspace or its session is gone");
      const found = { ...ranOn.handle, cwd: host().work };
      const shown = { role: "impl", preset: { mode: "resume", handle: found, ranYolo: true } };
      await act(async () => flow().continueSession(own, team, "resume", found, "impl"));
      expect(flow().dialog).toMatchObject({ workspace: { id: one.id }, target: { teamId: team }, ...shown });
      act(() => flow().cancel());
      await act(async () => flow().continueSession(dialogWs, there, "resume", found, "impl"));
      expect(flow().dialog).toMatchObject({ workspace: { id: two.id }, target: { teamId: there }, ...shown });
      expect(continued(d, from)).toHaveLength(1);
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", yolo: true, role: "impl", session: { mode: "resume", handle: found } });
      });
      await until("the confirmed resume is asked for", () => continued(d, from).length === 2);
      expect(continued(d, from)[1]).toMatchObject({ how: "resume", landing: history(dialogWs, there), source: { agent: STUB_AGENT, session: inYolo }, member: { role: "impl", yolo: true } });
    });

    it("forks into the team's own directory, each with the YOLO picked for it", async () => {
      const d = await open({ yolo: true });
      await d.agentUp();
      const teamId = teamOf(d);
      const { flow, failures } = await dialogOn(d);
      const from = d.intents().length;
      // The machine's fork steps wait until all three are asked: what each
      // fork is built from is noted before the first of them is built.
      const forking = host().hold({ heard: '"kind":"fork"' });
      for (const n of [1, 2, 3]) {
        await startFrom(d, flow, "fork", { yolo: n === 1, role: `impl-${n}` });
      }
      await until("each is asked for", () => continued(d, from).length === 3);
      await forking.caught;
      forking.release();
      // Each fork looks its transcript up before it is asked for, so the
      // three go out in no set order: each is told by the role it took.
      const byRole = Object.fromEntries(
        continued(d, from).flatMap((intent) =>
          intent.kind === "continue" ? [[String(field(intent.member, "role")), { how: intent.how, landing: intent.landing, yolo: field(intent.member, "yolo") === true }]] : [],
        ),
      );
      expect(byRole).toEqual({
        "impl-1": { how: "fork", landing: { kind: "team", team: teamId }, yolo: true },
        "impl-2": { how: "fork", landing: { kind: "team", team: teamId }, yolo: false },
        "impl-3": { how: "fork", landing: { kind: "team", team: teamId }, yolo: false },
      });

      // Each pane up, launched as its own ask said — its card, and the plan
      // its fork was built with — and no fork refused.
      const forked = () => d.workspace().panes.filter((pane) => /^impl-/.test(pane.team.role));
      await until("the three forks are up", () => forked().length === 3);
      for (const pane of forked()) await d.upAndBound(pane.id);
      const launched = Object.fromEntries(
        forked().map((pane) => {
          const plan = d.stub.plans.find((asked) => asked.hook === "fork" && asked.input.paneId === pane.id);
          return [pane.team.role, { card: pane.yolo === true, plan: plan?.input.yolo === true }];
        }),
      );
      expect(launched).toEqual({
        "impl-1": { card: true, plan: true },
        "impl-2": { card: false, plan: false },
        "impl-3": { card: false, plan: false },
      });
      expect(failures).toEqual([]);
    });

    it("says a refused resume through the resume's notice, and a refused fork through the fork's own", async () => {
      const d = await open();
      await d.agentUp();
      const { flow, failures } = await dialogOn(d);
      // Its lead is the one lead the team has: each is refused.
      await startFrom(d, flow, "resume", { role: "lead" });
      await until("the resume's refusal is said", () => failures.length === 1);
      await startFrom(d, flow, "fork", { role: "lead" });
      await until("the fork's refusal is said", () => failures.length === 2);
      expect(failures).toEqual([expect.stringMatching(/^resume: .+/), expect.stringMatching(/^fork: .+/)]);
    });
  });

  describe("who holds a session", () => {
    it("reads the panes' bindings: a running one, a suspended one, none, another agent's", async () => {
      const d = await open();
      const { ws, paneId, session } = await d.agentUp();
      const other = await d.memberUp(teamOf(d), "reviewer");
      const dormant = d.pane(other).session?.id;
      if (!dormant) throw new Error("the reviewer bound nothing");
      expect(await d.runtime.orchestrator.suspend(ws.id, other)).toEqual({ kind: "suspending" });
      await until("suspended", () => d.phase(other) === "suspended" && d.settled() && d.slot(other) === "none");
      const { flow } = await dialogOn(d);
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId: teamOf(d) }));
      expect(flow().sessionClaim({ agent: "stub", sessionId: session })).toBe("running");
      expect(flow().sessionClaim({ agent: "stub", sessionId: dormant })).toBe("stopped");
      expect(flow().sessionClaim({ agent: "stub", sessionId: "s-free" })).toBeNull();
      // Another CLI's session of the same id is no stub pane's.
      expect(flow().sessionClaim({ agent: "codex", sessionId: session })).toBeNull();
      expect(paneId).not.toBe(other);
    });

    it("calls a pane stuck on a folder that is gone stopped, and one merely on its way up running", async () => {
      // An agent in a worktree of its team's own, and a second in the root.
      const { stuck, rising } = await quitAfter(
        host(),
        async (d) => {
          d.gitRepo();
          const root = await d.agentUp();
          const elsewhere = await d.addAgent({ role: "lead", site: { kind: "new", place: null, base: null } });
          await d.upAndBound(elsewhere);
          const cwd = d.launches(elsewhere)[0]?.cwd;
          if (!cwd) throw new Error("no worktree");
          return { stuck: { paneId: elsewhere, session: d.pane(elsewhere).session?.id ?? "", cwd }, rising: root };
        },
        (onDisk, made) => onDisk.includes(made.stuck.session) && onDisk.includes(made.rising.session),
        // While the app is down, the worktree goes.
        (made) => rmSync(made.stuck.cwd, { recursive: true, force: true }),
      );
      const d = (deck = await startDeck(host()));
      await d.resumeParked(stuck.paneId);
      await until("the gone folder is seen", () => stuck.paneId in d.runtime.orchestrator.getView().blocked && d.decided());
      // Hold the other pane between the accepted request and the running process.
      const opening = host().hold({ request: "pty_open" });
      await d.resumeParked(rising.paneId);
      await opening.caught;
      const { flow } = await dialogOn(d);
      expect(flow().sessionClaim({ agent: "stub", sessionId: stuck.session })).toBe("stopped");
      expect(flow().sessionClaim({ agent: "stub", sessionId: rising.session })).toBe("running");
      opening.release();
    });
  });

  describe("who the dialog opens for", () => {
    const teamOpen = (d: Deck) => d.runtime.deckStore.getSnapshot().viewByWs[d.workspace().id]?.teamOpen;

    it("preselects the agent for the first member of an empty workspace", async () => {
      const d = await open();
      const ws = await d.workspaceUp();
      const teamId = await d.teamUp("one", { kind: "root" }, ws);
      const { flow } = await dialogOn(d);
      expect(d.workspace().panes).toHaveLength(0);
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
      expect(flow().dialog).toMatchObject({ target: { kind: "member", teamId }, defaultAgentType: "stub" });
    });

    it("opens a card's Fork as the member dialog, its bound session picked on its agent, the role left to choose", async () => {
      const d = await open();
      const { paneId, session } = await d.agentUp();
      const teamId = teamOf(d);
      const { flow } = await dialogOn(d);
      await act(async () => flow().forkPaneSession(d.workspace().id, paneId));
      expect(flow().dialog).toMatchObject({
        target: { kind: "member", teamId },
        defaultAgentType: "stub",
        preset: { mode: "fork", handle: { agent: "stub", sessionId: session, cwd: host().work } },
      });
      const dialog = flow().dialog;
      expect(dialog && dialogHeld(dialog, [d.workspace()])).toEqual([{ address: "lead", roleId: null }]);
    });

    it("opens a Fork carrying how its source pane runs now: the toggle starts there, not at the global default", async () => {
      const d = await open({ yolo: true });
      await d.workspaceUp();
      const lead = await d.addAgent({ role: "lead", yolo: true });
      await d.upAndBound(lead);
      const reviewer = await d.memberUp(teamOf(d), "reviewer");
      const { flow } = await dialogOn(d);
      const opensOn = () => {
        const dialog = flow().dialog;
        if (!dialog?.preset) throw new Error("no fork dialog");
        expect(dialog.defaultYolo).toBe(false);
        return dialog.preset.ranYolo;
      };
      await act(async () => flow().forkPaneSession(d.workspace().id, lead));
      expect(opensOn()).toBe(true);
      act(() => flow().cancel());
      await act(async () => flow().forkPaneSession(d.workspace().id, reviewer));
      expect(opensOn()).toBe(false);
      act(() => flow().cancel());

      // Each changed its mode inside the CLI since: the Fork follows what the
      // agent says it runs in now, from the card and from a sessions list.
      const tracker = d.runtime.statusTracker;
      tracker.registerNormalizer("mode", (payload, at) => ({ kind: "permission-mode", at, mode: field(payload, "mode") === "yolo" ? "yolo" : "ask" }));
      tracker.report(lead, { agent: "mode", mode: "ask" });
      tracker.report(reviewer, { agent: "mode", mode: "yolo" });
      const sessionOf = (paneId: string) => ({ agent: STUB_AGENT, sessionId: d.pane(paneId).session?.id ?? "", cwd: host().work });
      for (const [paneId, on] of [[lead, false], [reviewer, true]] as const) {
        await act(async () => flow().forkPaneSession(d.workspace().id, paneId));
        expect(opensOn()).toBe(on);
        act(() => flow().cancel());
        await act(async () => flow().continueSession(d.workspace(), teamOf(d), "fork", sessionOf(paneId), "impl"));
        expect(opensOn()).toBe(on);
        act(() => flow().cancel());
      }
    });

    it("opens for a member with nothing to ask about where, lands it on the team under the role picked, and shows it", async () => {
      const d = await open();
      const { ws } = await d.agentUp();
      const teamId = teamOf(d);
      const teamName = d.workspace().teams?.[0]?.name;
      const { flow } = await dialogOn(d);
      const before = d.workspace().panes.map((pane) => pane.id);
      expect(teamOpen(d)).not.toBe(teamId);
      const from = host().tape.length;
      const asked = d.intents().length;
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
      // No repo inspection, no suggestion: a member runs where its team runs.
      expect(callsOf(host(), "worktree_inspect", from)).toEqual([]);
      expect(flow().dialog).toMatchObject({ target: { kind: "member", teamId, teamName, cwd: host().work }, newTeam: null });
      // The picker asks the catalog with the roster the team holds, and the
      // catalog answers what it is open to.
      const dialog = flow().dialog;
      const held = dialog ? dialogHeld(dialog, [d.workspace()]) : [];
      expect(held).toEqual([{ address: "lead", roleId: null }]);
      const offered = (await rosterDoors.open(held)).verdict.map((role) => role.address);
      expect(offered).toContain("impl-1");
      expect(offered).not.toContain("lead");
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", yolo: false, role: "impl-1" });
      });
      await until("it is seated", () => newPanes(d, before).length > 0);
      // The person asked for it, and the member's draft says so.
      expect(d.intents().slice(asked)).toEqual([expect.objectContaining({ kind: "seat", team: teamId, member: expect.objectContaining({ role: "impl-1", landing: { asker: "user" } }) })]);
      // So it lands shown, in the write that seats it: its team open, its
      // workspace on screen, and it selected.
      const [member] = newPanes(d, before);
      const { activeId, viewByWs } = d.runtime.deckStore.getSnapshot();
      expect(activeId).toBe(ws.id);
      expect(teamOpen(d)).toBe(teamId);
      expect(viewByWs[ws.id]?.select).toBe(member.id);
    });

    it("opens no dialog for a member of a team that is gone, and offers no directory for one still being made", async () => {
      const d = await open();
      d.gitRepo();
      await d.agentUp();
      const { flow } = await dialogOn(d);
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId: "team-gone" }));
      expect(flow().dialog).toBeNull();
      // A team whose worktree is still being made: its settling is held.
      const settling = host().hold({ heard: '"kind":"settleTeam"' });
      const made = d.teamUp("web", { kind: "new", place: null, base: null });
      await until("the team stands, still being made", () => (d.workspace().teams ?? []).some((team) => team.name === "web"));
      const web = d.workspace().teams?.find((team) => team.name === "web")?.id;
      if (!web) throw new Error("no team web");
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId: web }));
      expect(flow().dialog).toMatchObject({ target: { kind: "member", teamId: web, cwd: null } });
      settling.release();
      await made;
      await until("the team settles in its worktree", () => d.workspace().teams?.find((team) => team.id === web)?.location?.kind === "attached");
    });

  });

  describe("a new team", () => {
    const teamOpen = (d: Deck) => d.runtime.deckStore.getSnapshot().viewByWs[d.workspace().id]?.teamOpen;
    /** "+ Team" confirmed with `over` on its form — on a new worktree, returned
     * as `place`, unless `over` says where. */
    const plusTeam = async (flow: () => Flow, d: Deck, over: Partial<Parameters<Flow["confirm"]>[0]>) => {
      await act(async () => flow().openFor(d.workspace()));
      const team = flow().dialog;
      if (!team) throw new Error("no team dialog");
      // Only a repository has a new worktree to offer.
      const place = over.location ? null : await freePlace(d);
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "", yolo: false, ...over, ...(place && { location: place }) });
      });
      return { target: team.target, place };
    };
    /** The team is on the deck with its worktree made — not still being
     * created, when git may yet be writing into the repository the row's
     * teardown removes. */
    const made = (d: Deck, name: string) =>
      (d.workspace().teams ?? []).some((team) => team.name === name && team.location?.kind === "attached");

    it("is named the deck's next auto name, is made with nothing on it, and is entered", async () => {
      const d = await open();
      d.gitRepo();
      await d.agentUp();
      const names = (d.workspace().teams ?? []).map((team) => team.name);
      const { flow } = await dialogOn(d);
      const asked = d.intents().length;
      const team = await plusTeam(flow, d, { teamName: "docs" });
      const { place } = team;
      if (!place) throw new Error("no new worktree asked for");
      expect(team.target).toMatchObject({ kind: "new-team", suggestedName: expect.stringMatching(/\S/) });
      if (team.target.kind === "new-team") expect(names).not.toContain(team.target.suggestedName);
      await until("the team is made", () => made(d, "docs"));
      expect(d.intents().slice(asked)).toEqual([
        expect.objectContaining({ kind: "createTeam", draft: { name: "docs" }, site: { kind: "new", place: { path: place.path, branch: place.branch }, base: null, source: place.source }, members: [] }),
      ]);
      const docs = d.workspace().teams?.find((made) => made.name === "docs")?.id;
      await until("it is entered", () => teamOpen(d) === docs);
    });

    it("says so when the name is taken, and when the machine refuses the place, and enters nothing", async () => {
      const d = await open();
      d.gitRepo();
      await d.agentUp();
      const taken = d.workspace().teams?.[0]?.name ?? "";
      const { flow, failures } = await dialogOn(d);
      const refusal = () => flow().dialog?.newTeam?.refusal ?? null;
      const before = teamOpen(d);
      await plusTeam(flow, d, { teamName: taken });
      await until("the taken name is said in the form", () => refusal() !== null);
      expect(refusal()).toContain(`“${taken}” already exists`);
      expect(teamOpen(d)).toBe(before);
      // A worktree another team already stands in: its place is held.
      const { place } = await plusTeam(flow, d, { teamName: "docs" });
      if (!place) throw new Error("no new worktree asked for");
      const docsId = () => d.workspace().teams?.find((made) => made.name === "docs")?.id;
      await until("docs is made, entered", () => made(d, "docs") && teamOpen(d) === docsId());
      await plusTeam(flow, d, { teamName: "web", location: { ...place, branch: "kd/web" } });
      await until("the held place is said in the form", () => refusal() !== null);
      // Its form is there to say it: no notice over it.
      expect(failures).toEqual([]);
      expect((d.workspace().teams ?? []).some((made) => made.name === "web")).toBe(false);
      expect(teamOpen(d)).toBe(docsId());
    });

    it("asks instead of failing when the folder is another team's, and makes the team on the answer", async () => {
      const d = await open();
      await d.agentUp();
      await flushed(host(), d);
      await d.deckSaved();
      await until("the previous bindings are published", () => d.decided());
      const holder = d.workspace().teams?.[0];
      if (!holder) throw new Error("no team");
      const { flow, failures } = await dialogOn(d);
      const asked = d.intents().length;
      await plusTeam(flow, d, { teamName: "docs", location: mainFolder(d) });
      await until("the question is asked", () => flow().sharedAsk !== null);
      // Not a failure: nobody has been asked yet, and nothing was made.
      expect(failures).toEqual([]);
      expect(flow().sharedAsk).toMatchObject({ path: host().work, users: expect.arrayContaining([expect.stringContaining(holder.id)]) });
      expect(flow().dialog?.newTeam).toMatchObject({ sending: true, refusal: null });
      expect(d.intents().slice(asked).some((intent) => intent.kind === "createTeam")).toBe(false);
      await act(async () => flow().sharedAsk?.confirm());
      await until("the team stands", () => (d.workspace().teams ?? []).some((made) => made.name === "docs"));
      expect(d.intents().slice(asked)).toEqual([expect.objectContaining({ kind: "createTeam", draft: { name: "docs" }, site: expect.objectContaining({ kind: "checked", share: true, checked: expect.objectContaining({ cwd: host().work }) }) })]);
      expect(flow().sharedAsk).toBeNull();
      await until("it is entered", () => teamOpen(d) === d.workspace().teams?.find((made) => made.name === "docs")?.id);
      expect(flow().dialog).toBeNull();
    });

    it("goes back to the form, with nothing made, when that question is cancelled", async () => {
      const d = await open();
      d.gitRepo();
      await d.agentUp();
      await flushed(host(), d);
      await d.deckSaved();
      await until("the previous bindings are published", () => d.decided());
      const { flow } = await dialogOn(d);
      const asked = d.intents().length;
      await plusTeam(flow, d, { teamName: "docs", location: mainFolder(d) });
      await until("the question is asked", () => flow().sharedAsk !== null);
      act(() => flow().sharedAsk?.cancel());
      expect(flow().sharedAsk).toBeNull();
      expect(flow().dialog?.newTeam).toMatchObject({ sending: false, refusal: null });
      // A team asked for after it does go out — and by then a create the
      // cancel let through would have gone first.
      await plusTeam(flow, d, { teamName: "web" });
      await until("the next team is made", () => made(d, "web"));
      expect(d.intents().slice(asked)).toEqual([expect.objectContaining({ kind: "createTeam", draft: { name: "web" } })]);
    });
  });

  describe("what lands on the pane", () => {
    it("lands the YOLO choice on the member — sparsely, only when armed", async () => {
      const d = await open({ yolo: true });
      await d.agentUp();
      const teamId = teamOf(d);
      const { flow } = await dialogOn(d);
      /** The member a confirm landed, and the pane the page asked the
       * machine to seat for it. */
      const confirmed = async (yolo: boolean, role: string) => {
        const before = d.workspace().panes.map((pane) => pane.id);
        const asked = d.intents().length;
        await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
        await act(async () => {
          flow().confirm({ agentType: "stub", name: "", yolo, role });
        });
        await until("the member lands", () => newPanes(d, before).length === 1);
        const seated = d.intents().slice(asked).find((intent) => intent.kind === "seat");
        return { pane: newPanes(d, before)[0], draft: seated?.kind === "seat" ? seated.member : undefined };
      };
      const on = await confirmed(true, "impl-1");
      expect(on.pane?.yolo).toBe(true);
      expect(on.draft).toMatchObject({ yolo: true });
      // Off never goes as an explicit false: the pane asked for stays sparse.
      const off = await confirmed(false, "impl-2");
      expect(off.draft).not.toHaveProperty("yolo");
      expect(off.pane).not.toHaveProperty("yolo");
    });

    it("lands a remote member as a bare pane carrying its endpoint, on the team it joins, asking no folder", async () => {
      const d = await open();
      await d.agentUp();
      const teamId = teamOf(d);
      const { flow } = await dialogOn(d);
      const before = d.workspace().panes.map((pane) => pane.id);
      const asked = d.intents().length;
      await act(async () => flow().openFor(d.workspace(), { kind: "member", teamId }));
      await act(async () => {
        flow().confirm({ agentType: "stub", name: "vps agent", yolo: false, role: "impl-1", remoteEndpoint: "ws://127.0.0.1:9" });
      });
      await until("the member lands", () => newPanes(d, before).length === 1);
      expect(newPanes(d, before)[0]).toMatchObject({ agentType: "stub", location: { kind: "remote", endpoint: "ws://127.0.0.1:9" }, team: { teamId } });
      expect(d.intents().slice(asked).some((intent) => "site" in intent)).toBe(false);
    });
  });
});
