/**
 * The orchestrator's lifecycle doors. Making, closing, suspending, resuming,
 * archiving, restoring, restarting, continuing a session, moving a member:
 * each is one intent to the lifecycle machine, and nothing else. What the
 * machine does after reaches the deck as its commands; the page drafts what
 * the person chose and mints the ids of what it asks to be made, and reads
 * the answer as an [`IntentOutcome`].
 *
 * One thing stays the page's at the door: a reference that outlived its
 * project's lifetime reaches nothing. A picker keeps the settings its
 * dialog saw, so an edit elsewhere cannot silently change its target.
 */
import {
  findPane,
  findProject,
  findProjectByRef,
  nextAutoTeamName,
  sessionClaimant,
  startFromTeam,
  teamIdsOf,
  type PaneSuspendRefusal,
  type TeamActs,
  type Project,
} from "../../domain/deck";
import { memberDraft, type MemberAnswer, type IntentOutcome, type ResumeOutcome, type SuspendResult } from "../../domain/lifecycle";
import type { SessionHandle } from "../../domain/journal";
import { projectInstanceOf, type ProjectRef } from "../../domain/projectInstance";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { RestartTarget } from "../../ipc/generated/lifecycle/RestartTarget";
import type { RunId } from "../../ipc/generated/lifecycle/RunId";
import type { StartPane } from "../../ipc/generated/lifecycle/StartPane";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { DeckStore } from "../deckStore";
import { mintTeamId, mintProjectId } from "../ids";
import type { ContinuationPlans } from "../lifecycle/continuationPlans";
import { sameFact, projectSettingsOf } from "../lifecycle/startFacts";
import { currentBindings } from "../lifecycle/recordedStart";
import { intentOutcomeOf } from "../lifecycle/outcome";
import type {
  AgentOrchestrator,
  ContinueOptions,
  CreatePaneRequest,
  CreateTeamRequest,
  LifecycleMachinePort,
  TranscriptLocatorPort,
  WorktreeProbePort,
} from ".";

export interface LifecycleDoorsDeps {
  deck: DeckStore;
  send(intent: Intent): Promise<Reply>;
  watchProjectCreation: LifecycleMachinePort["watchProjectCreation"];
  restartTarget(paneId: string): RestartTarget | null;
  startRun(paneId: string): RunId | null;
  startPane(paneId: string): StartPane | undefined;
  probe: WorktreeProbePort;
  supportsResume(agent: string): boolean;
  busyOutside(agent: string, session: string): Promise<boolean>;
  published(): Promise<number | null>;
  /** Note what a continued session's plan is built from, before its intent
   * goes. */
  continuations: Pick<ContinuationPlans, "expect">;
  transcripts: TranscriptLocatorPort;
  teamActs(projectId: string, teamId: string): TeamActs | null;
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
  | "changeTeamTarget"
  | "createProject"
  | "addFolder"
  | "detachFolder"
  | "changeFolder"
  | "retryProvisioning"
  | "stop"
  | "suspend"
  | "suspendTeam"
  | "close"
  | "archive"
  | "updateProject"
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

/** A reference that outlived its project's lifetime. */
const GONE: IntentOutcome = { kind: "refused", refusal: { kind: "notFound" } };

/** A suspend the machine took is under way; anything else is its answer. */
function suspendResultOf(outcome: IntentOutcome): SuspendResult {
  return outcome.kind === "accepted" ? { kind: "suspending" } : outcome;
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
  const projects = () => deps.deck.getSnapshot().projects;
  const lifetime = (ref: ProjectRef) => findProjectByRef(projects(), ref);
  // A dependent intent must not overtake an edit still crossing the IPC boundary.
  const edits = new Map<string, Promise<IntentOutcome>>();
  const creatingProjects = new Set<string>();
  const send = async (intent: Intent): Promise<IntentOutcome> => intentOutcomeOf(await deps.send(intent));
  const ask = async (intent: Intent): Promise<IntentOutcome> => {
    if (intent.kind === "archive" || intent.kind === "closeProject" || intent.kind === "removeUnheld") {
      await edits.get(intent.project);
    }
    return send(intent);
  };
  const newTeamId = () => mintTeamId(teamIdsOf(projects()));

  function edit(project: ProjectRef, intent: (page: number) => Intent): Promise<IntentOutcome> {
    const run = async (): Promise<IntentOutcome> => {
      const page = await deps.published();
      if (page === null) return { kind: "unanswered", reply: { kind: "unavailable" } };
      if (!lifetime(project)) return GONE;
      return send(intent(page));
    };
    const pending = Promise.resolve(edits.get(project.id)).then(run)
      .catch((): IntentOutcome => ({ kind: "unanswered", reply: { kind: "unknown" } }));
    edits.set(project.id, pending);
    void pending.then(() => {
      if (edits.get(project.id) === pending) edits.delete(project.id);
    });
    return pending;
  }

  async function createPane(request: CreatePaneRequest): Promise<IntentOutcome> {
    await edits.get(request.project.id);
    const project = lifetime(request.project);
    if (!project) return GONE;
    return send({ kind: "seat", project: project.id, team: request.team, member: memberDraft(request.pane, request.role, request.asker) });
  }

  async function createTeam(request: CreateTeamRequest): Promise<IntentOutcome> {
    await edits.get(request.project.id);
    const project = lifetime(request.project);
    if (!project) return GONE;
    const name = request.name.trim() || nextAutoTeamName(project);
    const members = request.member ? [memberDraft(request.member.pane, request.member.role, request.member.asker)] : [];
    return send({ kind: "createTeam", project: project.id, team: newTeamId(), site: request.site, draft: { name }, members });
  }

  /** The member of `team` in `project` holding the conversation `record` is —
   * the one a fork of it stands right after — or none: a conversation no
   * member of that team holds. The arrangement checks the member again. */
  function holderOn(project: Project, team: string, record: SessionHandle): string | undefined {
    const holder = sessionClaimant([project], { agent: record.agent, sessionId: record.sessionId }, () => false, deps.transcripts.storeId);
    return holder?.pane.team.teamId === team ? holder.pane.id : undefined;
  }

  /** A journal session continued into a new pane of `projectId`, on the team
   * it names — a fork right after the member of that team holding it. */
  async function continueSession(projectId: string, record: SessionHandle, how: "resume" | "fork", opts: ContinueOptions): Promise<IntentOutcome> {
    const project = findProject(projects(), projectId);
    if (!project) return GONE;
    const yolo = opts.yolo ?? record.yolo;
    const member = memberDraft(
      { agentType: record.agent, name: opts.name, yolo },
      opts.role,
      opts.asker,
      how === "resume" ? record.sessionId : undefined,
      how === "fork" ? holderOn(project, opts.team, record) : undefined,
    );
    const transcriptPath = how === "fork" ? await forkTranscriptOf(record, deps.transcripts.locateTranscript) : undefined;
    const checks = how === "resume" ? await Promise.all([
      deps.probe(record.cwd).then(result => result.exists, () => false),
      deps.busyOutside(record.agent, record.sessionId),
    ]) : null;
    // A probe, transcript lookup or edit may outlive the project. Its
    // successor must receive neither this intent nor its source notes.
    await edits.get(projectId);
    if (!lifetime(project)) return GONE;
    const source = { agent: record.agent, session: record.sessionId };
    if (checks) {
      const [dirPresent, busyOutside] = checks;
      const records = currentBindings(deps.deck.getSnapshot().journal.records, project.id, record);
      const read = {
        project: project.id, instance: project.instance, cwd: record.cwd, records,
        supportsResume: deps.supportsResume(record.agent), dirPresent, busyOutside,
      };
      return send({ kind: "continue", project: project.id, landing: { kind: "history", team: opts.team, read }, source, how, member });
    }
    // What is known of the conversation; what this ask wants — its YOLO
    // included — rides the intent's member, and comes back on the command.
    deps.continuations.expect(project.id, source, {
      project: { id: project.id, instance: project.instance },
      cwd: record.cwd,
      ...(transcriptPath !== undefined && { transcriptPath }),
    });
    return send({
      kind: "continue",
      project: project.id,
      landing: { kind: "team", team: opts.team },
      source,
      how,
      member,
    });
  }

  /** The machine owns eligibility. Its last published target can lag the
   * page's current slot or plan inputs while an edit or probe is in flight. */
  function restartFolder(projectId: string, paneId: string, target: RestartTarget, resume: boolean): string | IntentOutcome {
    const pane = deps.startPane(paneId);
    if (!pane || pane.project !== projectId) return GONE;
    if (!pane.available) return { kind: "refused", refusal: { kind: "agentUnavailable" } };
    if (!sameFact(target, deps.restartTarget(paneId)) ||
        pane.instance !== target.instance || pane.input !== target.input ||
        !sameFact(pane.slot, target.slot) || !sameFact(pane.conversation, target.conversation)) {
      return { kind: "refused", refusal: { kind: "changed" } };
    }
    if (resume && (!target.canResume || !pane.supportsResume)) {
      return { kind: "refused", refusal: { kind: "agentUnavailable" } };
    }
    const unavailable = { kind: "refused", refusal: { kind: "provisioning" } } as const;
    if (resume) return pane.cwd ?? unavailable;
    // Before stopping the current process, probe the same team destination
    // that BeginFresh will validate again after the slot is released.
    const project = findProject(projects(), projectId);
    if (!project || project.instance !== pane.instance) return GONE;
    const member = project.panes.find((row) => row.id === paneId);
    if (!member || member.team.teamId !== pane.team) return GONE;
    const start = startFromTeam(project, member);
    return start?.kind === "fixed" ? start.cwd : unavailable;
  }

  /** Ask a pane back up — the one way every door does it: the machine's
   * wake, which resumes a suspended pane and marks any other one asked for,
   * and owes it a start. */
  async function start(projectId: string, paneId: string): Promise<IntentOutcome> {
    if (!findPane(projects(), projectId, paneId)) return GONE;
    // The old notes go BEFORE the pane can rise: the machine's command may
    // reach the deck before its answer here does — a note cleared after
    // would erase the verdict of the very attempt this ask started.
    deps.askedBack([paneId]);
    return ask({ kind: "wake", project: projectId, pane: paneId });
  }

  /** Ask one stopped pane back: whether it can rise is the machine's to
   * say — its refusal comes back in its own code. */
  async function resumeOne(projectId: string, paneId: string): Promise<ResumeOutcome> {
    const project = findProject(projects(), projectId);
    if (!project?.panes.some((candidate) => candidate.id === paneId)) return { kind: "blocked", why: "gone" };
    const outcome = await start(projectId, paneId);
    return outcome.kind === "accepted" ? { kind: "resuming" } : outcome;
  }

  /** Keep the selection from the click. Only a resume can start a member. */
  async function controlTeam<T extends { kind: "suspending" | "resuming" }>(
    projectId: string,
    team: string,
    action: "suspend" | "resume",
    named: readonly string[],
    accepted: T,
  ): Promise<MemberAnswer<T | Exclude<IntentOutcome, { kind: "accepted" }>>[]> {
    const project = findProject(projects(), projectId);
    if (!project || !named.length) return [];
    if (action === "resume") {
      await edits.get(projectId);
      if (!lifetime(project)) return named.map((paneId) => ({ paneId, outcome: { kind: "refused", refusal: { kind: "notFound" } } }));
      deps.askedBack(named);
    }
    const reply = await deps.send({ kind: "controlTeam", project: projectId, instance: project.instance, team, action, named: [...named] });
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
    changeTeamTarget(project, team, site, previous) {
      return edit(project, () => ({ kind: "changeTeamTarget", project: project.id, team, site, ...(previous && { previous }) }));
    },
    async createProject(config, observer) {
      const project = mintProjectId(new Set([...creatingProjects, ...projects().map((project) => project.id)]));
      const stop = observer && deps.watchProjectCreation(project, observer);
      creatingProjects.add(project);
      try {
        return await ask({
          kind: "createProject",
          project,
          name: config.name,
          folders: [...config.folders],
          worktreeBase: config.worktreeBaseDir ?? null,
        });
      } finally {
        creatingProjects.delete(project);
        stop?.();
      }
    },
    retryProvisioning: (projectId, teamId) => ask({ kind: "retry", project: projectId, team: teamId }),
    /** The machine rechecks its offer when it takes the intent. */
    async stop(ref, paneId) {
      const project = lifetime(ref);
      if (!project?.panes.some((pane) => pane.id === paneId)) return GONE;
      return ask({ kind: "stop", project: project.id, instance: project.instance, pane: paneId });
    },
    async suspend(projectId, paneId) {
      const project = findProject(projects(), projectId);
      const pane = project?.panes.find((candidate) => candidate.id === paneId);
      if (!project || !pane) return { kind: "blocked", why: "gone" };
      const refusal = deps.suspendBlock(paneId);
      if (refusal) return { kind: "blocked", why: refusal };
      return suspendResultOf(await ask({ kind: "suspend", project: projectId, pane: paneId }));
    },
    async suspendTeam(projectId, teamId, named) {
      return controlTeam(projectId, teamId, "suspend", named, { kind: "suspending" });
    },
    async close(request) {
      const project = lifetime(request.project);
      if (!project) return GONE;
      switch (request.kind) {
        case "agent":
          return ask({ kind: "closeAgent", project: project.id, pane: request.paneId, consent: request.consent });
        case "team":
          return ask({ kind: "disband", project: project.id, team: request.teamId, consent: request.consent });
        case "project":
          return ask({ kind: "closeProject", project: project.id, consent: request.consent });
      }
    },
    async archive(ref) {
      const project = lifetime(ref);
      return project ? ask({ kind: "archive", project: project.id }) : GONE;
    },
    changeFolder(plan) {
      return edit({ id: plan.project, instance: projectInstanceOf(plan.instance) }, () => ({ kind: "changeFolder", plan }));
    },
    detachFolder(project, folderId) {
      return edit(project, (page) => ({ kind: "detachFolder", project: project.id, instance: project.instance, page, folderId }));
    },
    addFolder(project, path) {
      return edit(project, (page) => ({ kind: "addFolder", project: project.id, instance: project.instance, page, path }));
    },
    updateProject(project, patch) {
      const expected = projectSettingsOf(project);
      return edit(project, (page) => ({ kind: "editProject", project: project.id, instance: project.instance, page, expected, patch }));
    },
    async restore(ref) {
      const project = lifetime(ref);
      return project ? ask({ kind: "restore", project: project.id }) : GONE;
    },
    async removeUnheld(ref, request) {
      const project = lifetime(ref);
      if (!project) return GONE;
      return ask({ kind: "removeUnheld", project: project.id, folderId: request.folderId, path: request.path, selection: request.selection, tag: request.keepHeadAs ?? null, discard: request.discardDirty });
    },
    async restart(projectId, paneId, mode, target = deps.restartTarget(paneId)) {
      if (!findPane(projects(), projectId, paneId)) return GONE;
      if (!target) {
        const available = deps.startPane(paneId)?.available;
        return { kind: "refused", refusal: { kind: available === false ? "agentUnavailable" : "busy" } };
      }
      await edits.get(projectId);
      const folder = () => restartFolder(projectId, paneId, target, mode === "resume");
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
      return send({ kind: "restart", project: projectId, pane: paneId, mode, target });
    },
    resumeSession: (projectId, record, opts) => continueSession(projectId, record, "resume", opts),
    forkSession: (projectId, record, opts) => continueSession(projectId, record, "fork", opts),
    async startFresh(projectId, paneId) {
      if (!findPane(projects(), projectId, paneId)) return GONE;
      const run = deps.startRun(paneId);
      deps.askedBack([paneId]);
      const outcome = await ask({ kind: "startFresh", project: projectId, pane: paneId, run });
      if (outcome.kind !== "accepted") deps.startRefused(paneId, outcome);
      return outcome;
    },
    start,
    resume: resumeOne,
    async resumeTeam(projectId, teamId) {
      const take = deps.teamActs(projectId, teamId)?.resume.take ?? [];
      return controlTeam(projectId, teamId, "resume", take, { kind: "resuming" });
    },
  };
}
