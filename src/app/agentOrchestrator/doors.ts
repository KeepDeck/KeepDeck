/**
 * The orchestrator's lifecycle doors. Making, closing, suspending, resuming,
 * archiving, restoring, restarting, continuing a session, moving a member:
 * each is one intent to the lifecycle machine, and nothing else. What the
 * machine does after reaches the deck as its commands; the page drafts what
 * the person chose and mints the ids of what it asks to be made, and reads
 * the answer as an [`IntentOutcome`].
 *
 * One thing stays the page's at the door: a reference that outlived its
 * workspace's lifetime reaches nothing — the machine knows ids, and only the
 * page knows which lifetime a stale dialog was opened against.
 */
import {
  findPane,
  findWorkspace,
  findWorkspaceByRef,
  nextAutoTeamName,
  sessionClaimant,
  teamIdsOf,
  teamWorkingIn,
  workspaceName,
  worktreeBaseDirOf,
  type PaneSuspendRefusal,
  type TeamActs,
  type Workspace,
} from "../../domain/deck";
import { memberDraft, type MemberAnswer, type IntentOutcome, type ResumeOutcome, type Site, type SuspendResult } from "../../domain/lifecycle";
import type { SessionHandle } from "../../domain/journal";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { RestartTarget } from "../../ipc/generated/lifecycle/RestartTarget";
import type { StartPane } from "../../ipc/generated/lifecycle/StartPane";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { DeckActions } from "../deckActions";
import type { DeckStore } from "../deckStore";
import { mintTeamId, mintWorkspaceId } from "../ids";
import type { ContinuationPlans } from "../lifecycle/continuationPlans";
import { sameFact } from "../lifecycle/startFacts";
import { intentOutcomeOf } from "../lifecycle/outcome";
import { log } from "../../ipc/log";
import { intentOutcomeText } from "../../presentation/lifecycleWords";
import type {
  AgentOrchestrator,
  ContinueOptions,
  CreatePaneRequest,
  CreateTeamRequest,
  TranscriptLocatorPort,
  WorktreeProbePort,
} from ".";

export interface LifecycleDoorsDeps {
  deck: DeckStore;
  actions: DeckActions;
  send(intent: Intent): Promise<Reply>;
  restartTarget(paneId: string): RestartTarget | null;
  startPane(paneId: string): StartPane | undefined;
  probe: WorktreeProbePort;
  /** Settles once the machine has opened its barrier: an edit made before
   * that is told it then, instead of being refused and lost for the launch. */
  opened(): Promise<void>;
  /** Note what a continued session's plan is built from, before its intent
   * goes. */
  continuations: Pick<ContinuationPlans, "expect">;
  transcripts: TranscriptLocatorPort;
  teamActs(wsId: string, teamId: string): TeamActs | null;
  /** The same gate a team reads for each member. */
  suspendBlock(paneId: string): PaneSuspendRefusal | null;
  /** Panes the person asked back: the page's old notes about them go. */
  askedBack(paneIds: readonly string[]): void;
  /** A start fresh that did not go ahead: the pane keeps what it had, and
   * its card says why. */
  startRefused(paneId: string, outcome: Exclude<IntentOutcome, { kind: "accepted" }>): void;
}

export type LifecycleDoors = Pick<
  AgentOrchestrator,
  | "createPane"
  | "createTeam"
  | "createWorkspace"
  | "retryProvisioning"
  | "stop"
  | "suspend"
  | "suspendTeam"
  | "close"
  | "archive"
  | "updateWorkspace"
  | "restore"
  | "removeUnheld"
  | "start"
  | "restart"
  | "resumeSession"
  | "forkSession"
  | "startFresh"
  | "resume"
  | "resumeTeam"
>;

/** A reference that outlived its workspace's lifetime. */
const GONE: IntentOutcome = { kind: "refused", refusal: { kind: "notFound" } };

/** A suspend the machine took is under way; anything else is its answer. */
function suspendResultOf(outcome: IntentOutcome): SuspendResult {
  return outcome.kind === "accepted" ? { kind: "suspending" } : outcome;
}

/** The team already working at `site` in `ws`, the one a new agent joins. */
function teamAt(ws: Workspace, site: Site): string | null {
  const cwd = site.kind === "root" ? ws.cwd : site.kind === "existing" ? site.cwd : null;
  return cwd === null ? null : (teamWorkingIn(ws, cwd)?.id ?? null);
}

/** The file a fork of `record` copies: what the binding reported, else what
 * the plugin declared to the index (`locate`, asked only then). Still
 * unknown is the plugin's to refuse — a fork that needs no file goes on
 * without it. */
export async function forkTranscriptOf(
  record: Pick<SessionHandle, "agent" | "sessionId" | "transcriptPath">,
  locate: (agent: string, sessionId: string) => Promise<string | null>,
): Promise<string | undefined> {
  return record.transcriptPath ?? (await locate(record.agent, record.sessionId)) ?? undefined;
}

export function createLifecycleDoors(deps: LifecycleDoorsDeps): LifecycleDoors {
  const workspaces = () => deps.deck.getSnapshot().workspaces;
  const lifetime = (ref: WorkspaceRef) => findWorkspaceByRef(workspaces(), ref);
  /** The machine hears a workspace's edit before anything asked after it:
   * the host takes intents concurrently, so one sent while an edit is on its
   * way could overtake it — and a team asked for right after a rename would
   * be named by the old name. Intents only: a query (a place hint) asked in
   * the very instant of an edit may still read the copy before it. */
  let edits: Promise<unknown> = Promise.resolve();
  const send = async (intent: Intent): Promise<IntentOutcome> => intentOutcomeOf(await deps.send(intent));
  const ask = async (intent: Intent): Promise<IntentOutcome> => {
    await edits;
    return send(intent);
  };
  const newTeamId = () => mintTeamId(teamIdsOf(workspaces()));

  async function createPane(request: CreatePaneRequest): Promise<IntentOutcome> {
    await edits;
    const ws = lifetime(request.workspace);
    if (!ws) return GONE;
    return send({ kind: "seat", workspace: ws.id, team: request.team, member: memberDraft(request.pane, request.role, request.asker) });
  }

  async function createTeam(request: CreateTeamRequest): Promise<IntentOutcome> {
    await edits;
    const ws = lifetime(request.workspace);
    if (!ws) return GONE;
    const name = request.name.trim() || nextAutoTeamName(ws);
    const members = request.member ? [memberDraft(request.member.pane, request.member.role, request.member.asker)] : [];
    return send({ kind: "createTeam", workspace: ws.id, team: newTeamId(), site: request.site, draft: { name }, members });
  }

  /** The member of `team` in `ws` holding the conversation `record` is —
   * the one a fork of it stands right after — or none: a conversation no
   * member of that team holds. The arrangement checks the member again. */
  function holderOn(ws: Workspace, team: string, record: SessionHandle): string | undefined {
    const holder = sessionClaimant([ws], { agent: record.agent, sessionId: record.sessionId }, () => false, deps.transcripts.storeId);
    return holder?.pane.team.teamId === team ? holder.pane.id : undefined;
  }

  /** A journal session continued into a new pane of `wsId`, on the team
   * it names — a fork right after the member of that team holding it. */
  async function continueSession(wsId: string, record: SessionHandle, how: "resume" | "fork", opts: ContinueOptions): Promise<IntentOutcome> {
    const ws = findWorkspace(workspaces(), wsId);
    if (!ws) return GONE;
    const yolo = opts.yolo ?? record.yolo;
    const member = memberDraft(
      { agentType: record.agent, name: opts.name, yolo },
      opts.role,
      opts.asker,
      how === "resume" ? record.sessionId : undefined,
      how === "fork" ? holderOn(ws, opts.team, record) : undefined,
    );
    const transcriptPath = how === "fork" ? await forkTranscriptOf(record, deps.transcripts.locateTranscript) : undefined;
    // A transcript lookup or an edit may outlive the workspace. Its
    // successor must receive neither this intent nor its source notes.
    await edits;
    if (!lifetime(ws)) return GONE;
    const source = { agent: record.agent, session: record.sessionId };
    // What is known of the conversation; what this ask wants — its YOLO
    // included — rides the intent's member, and comes back on the command.
    deps.continuations.expect(ws.id, source, {
      workspace: { id: ws.id, instance: ws.instance },
      cwd: record.cwd,
      ...(record.branch !== undefined && { branch: record.branch }),
      ...(transcriptPath !== undefined && { transcriptPath }),
    });
    return send({
      kind: "continue",
      workspace: ws.id,
      landing: { kind: "team", team: opts.team },
      source,
      how,
      member,
    });
  }

  /** The machine owns eligibility. Its last published target can lag the
   * page's current slot or plan inputs while an edit or probe is in flight. */
  function restartFolder(wsId: string, paneId: string, target: RestartTarget, resume: boolean): string | IntentOutcome {
    const pane = deps.startPane(paneId);
    if (!pane || pane.workspace !== wsId) return GONE;
    if (!pane.available) return { kind: "refused", refusal: { kind: "agentUnavailable" } };
    if (!sameFact(target, deps.restartTarget(paneId)) ||
        pane.instance !== target.instance || pane.input !== target.input ||
        !sameFact(pane.slot, target.slot) || !sameFact(pane.conversation, target.conversation)) {
      return { kind: "refused", refusal: { kind: "changed" } };
    }
    if (resume && (!target.canResume || !pane.supportsResume)) {
      return { kind: "refused", refusal: { kind: "agentUnavailable" } };
    }
    return pane.cwd ?? { kind: "refused", refusal: { kind: "provisioning" } };
  }

  /** Ask a pane back up — the one way every door does it: the machine's
   * wake, which resumes a suspended pane and marks any other one asked for,
   * and owes it a start. */
  async function start(wsId: string, paneId: string): Promise<IntentOutcome> {
    if (!findPane(workspaces(), wsId, paneId)) return GONE;
    // The old notes go BEFORE the pane can rise: the machine's command may
    // reach the deck before its answer here does — a note cleared after
    // would erase the verdict of the very attempt this ask started.
    deps.askedBack([paneId]);
    return ask({ kind: "wake", workspace: wsId, pane: paneId });
  }

  /** Ask one stopped pane back: whether it can rise is the machine's to
   * say — its refusal comes back in its own code. */
  async function resumeOne(wsId: string, paneId: string): Promise<ResumeOutcome> {
    const ws = findWorkspace(workspaces(), wsId);
    if (!ws?.panes.some((candidate) => candidate.id === paneId)) return { kind: "blocked", why: "gone" };
    const outcome = await start(wsId, paneId);
    return outcome.kind === "accepted" ? { kind: "resuming" } : outcome;
  }

  /** Keep the selection from the click. Lifecycle rechecks it in one
   * event after pending workspace edits, before changing any member. */
  async function controlTeam<T extends { kind: "suspending" | "resuming" }>(
    wsId: string,
    team: string,
    action: "suspend" | "resume",
    named: readonly string[],
    accepted: T,
  ): Promise<MemberAnswer<T | Exclude<IntentOutcome, { kind: "accepted" }>>[]> {
    const ws = findWorkspace(workspaces(), wsId);
    if (!ws || !named.length) return [];
    await edits;
    if (!lifetime(ws)) return named.map((paneId) => ({ paneId, outcome: { kind: "refused", refusal: { kind: "notFound" } } }));
    if (action === "resume") deps.askedBack(named);
    const reply = await deps.send({ kind: "controlTeam", workspace: wsId, instance: ws.instance, team, action, named: [...named] });
    if (reply.kind === "answered" && reply.answer.kind === "members") {
      return reply.answer.decisions.map(({ pane, refusal }) => ({
        paneId: pane,
        outcome: refusal ? { kind: "refused", refusal } : accepted,
      }));
    }
    const outcome = intentOutcomeOf(reply);
    if (outcome.kind === "accepted") throw new Error("Missing team member decisions");
    return named.map((paneId) => ({ paneId, outcome }));
  }

  return {
    createPane,
    createTeam,
    async createWorkspace(config) {
      const cwd = config.cwd.trim();
      const name = workspaceName(config.name, cwd);
      const base = worktreeBaseDirOf(config.worktreeBaseDir);
      return ask({
        kind: "createWorkspace",
        workspace: mintWorkspaceId(new Set(workspaces().map((ws) => ws.id))),
        name,
        cwd,
        worktreeBase: base,
        draft: { name, cwd, worktreeBaseDir: base },
      });
    },
    retryProvisioning: (wsId, teamId) => ask({ kind: "retry", workspace: wsId, team: teamId }),
    /** The machine rechecks its offer when it takes the intent. */
    async stop(ref, paneId) {
      const ws = lifetime(ref);
      if (!ws?.panes.some((pane) => pane.id === paneId)) return GONE;
      return ask({ kind: "stop", workspace: ws.id, instance: ws.instance, pane: paneId });
    },
    async suspend(wsId, paneId) {
      const ws = findWorkspace(workspaces(), wsId);
      const pane = ws?.panes.find((candidate) => candidate.id === paneId);
      if (!ws || !pane) return { kind: "blocked", why: "gone" };
      const refusal = deps.suspendBlock(paneId);
      if (refusal) return { kind: "blocked", why: refusal };
      return suspendResultOf(await ask({ kind: "suspend", workspace: wsId, pane: paneId }));
    },
    async suspendTeam(wsId, teamId, named) {
      return controlTeam(wsId, teamId, "suspend", named, { kind: "suspending" });
    },
    async close(request) {
      const ws = lifetime(request.workspace);
      if (!ws) return GONE;
      switch (request.kind) {
        case "agent":
          return ask({ kind: "closeAgent", workspace: ws.id, pane: request.paneId, consent: request.consent });
        case "team":
          return ask({ kind: "disband", workspace: ws.id, team: request.teamId, consent: request.consent });
        case "workspace":
          return ask({ kind: "closeWorkspace", workspace: ws.id, consent: request.consent });
      }
    },
    async archive(ref) {
      const ws = lifetime(ref);
      return ws ? ask({ kind: "archive", workspace: ws.id }) : GONE;
    },
    updateWorkspace(ref, patch) {
      const before = lifetime(ref);
      const result = deps.actions.updateWorkspace(ref, patch);
      const after = result.ok ? findWorkspaceByRef(result.workspaces, ref) : undefined;
      if (!before || !after) return result;
      // The machine names, roots and places new teams from its own copy of
      // these: it hears every change of them, in the order the edits land.
      const base = worktreeBaseDirOf(after.worktreeBaseDir);
      if (after.name !== before.name || after.cwd !== before.cwd || base !== worktreeBaseDirOf(before.worktreeBaseDir)) {
        const describe: Intent = { kind: "describe", workspace: after.id, name: after.name, cwd: after.cwd, worktreeBase: base };
        // After the edits before it, and once the machine is open; past the
        // barrier, which is this edit itself.
        const told = edits.then(deps.opened).then(() => send(describe)).then(
          (outcome) => {
            const why = intentOutcomeText(outcome);
            if (why !== null) log.warn("web:orchestrator", `${after.id}: the machine was not told of its edit — ${why}`);
          },
          (e: unknown) => log.warn("web:orchestrator", `${after.id}: the machine was not told of its edit — ${String(e)}`),
        );
        edits = told;
      }
      return result;
    },
    async restore(ref) {
      const ws = lifetime(ref);
      return ws ? ask({ kind: "restore", workspace: ws.id }) : GONE;
    },
    async removeUnheld(ref, request) {
      const ws = lifetime(ref);
      if (!ws) return GONE;
      return ask({ kind: "removeUnheld", workspace: ws.id, path: request.path, tag: request.keepHeadAs ?? null, discard: request.discardDirty });
    },
    async restart(wsId, paneId, mode, target = deps.restartTarget(paneId)) {
      if (!findPane(workspaces(), wsId, paneId)) return GONE;
      if (!target) {
        const available = deps.startPane(paneId)?.available;
        return { kind: "refused", refusal: { kind: available === false ? "agentUnavailable" : "busy" } };
      }
      await edits;
      const folder = () => restartFolder(wsId, paneId, target, mode === "resume");
      const cwd = folder();
      if (typeof cwd !== "string") return cwd;
      let exists: boolean;
      try {
        ({ exists } = await deps.probe(cwd));
      } catch {
        return { kind: "refused", refusal: { kind: "provisioning" } };
      }
      const current = folder();
      if (typeof current !== "string") return current;
      if (current !== cwd) return { kind: "refused", refusal: { kind: "changed" } };
      if (!exists) return { kind: "refused", refusal: { kind: "provisioning" } };
      return send({ kind: "restart", workspace: wsId, pane: paneId, mode, target });
    },
    resumeSession: (wsId, record, opts) => continueSession(wsId, record, "resume", opts),
    forkSession: (wsId, record, opts) => continueSession(wsId, record, "fork", opts),
    async startFresh(wsId, paneId, role) {
      const ws = findWorkspace(workspaces(), wsId);
      if (!ws) return GONE;
      const root = teamAt(ws, { kind: "root" }) ?? newTeamId();
      // A new conversation in the root, up again there: one ask, the
      // machine's to carry out. The old notes go before it can rise, as for
      // any ask back.
      deps.askedBack([paneId]);
      const outcome = await ask({ kind: "relocate", workspace: wsId, pane: paneId, root, role: role ?? null });
      if (outcome.kind !== "accepted") deps.startRefused(paneId, outcome);
      return outcome;
    },
    start,
    resume: resumeOne,
    async resumeTeam(wsId, teamId) {
      const take = deps.teamActs(wsId, teamId)?.resume.take ?? [];
      return controlTeam(wsId, teamId, "resume", take, { kind: "resuming" });
    },
  };
}
