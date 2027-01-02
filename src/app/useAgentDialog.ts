import { useCallback, useRef, useState } from "react";
import {
  agentSupportsYolo,
  dialogStartingYolo,
  type AgentDialogTarget,
  type AgentInfo,
  type AgentType,
  type SessionPickRow,
} from "../domain/agents";
import type { AgentDialogResult } from "../presentation/agentDialog";
import { log } from "../ipc/log";
import {
  findTeam,
  findProject,
  findProjectByRef,
  nextAutoTeamName,
  paneSessionHandle,
  sessionClaimant,
  teamFolder,
  type GitPosition,
  type Pane,
  type SessionClaimKey,
  type Project,
} from "../domain/deck";
import { handleFromHit, type SessionHandle } from "../domain/journal";
import { folderHolders, startOfTeam, teamPlace, type NewTeamAsk, type PlaceStart, type TeamPlace } from "../presentation/newTeamPlace";
import { presetPick, resumeDropsYolo, sessionYolo, type SessionPreset } from "../presentation/sessionPickView";
import { seatsOnTeam, type TeamSeat } from "../domain/mail";

import { indexSearch } from "../ipc/history";
import { claimsOn, locationFor } from "../ipc/lifecycle";
import type { Page } from "./usePagedSessionSearch";
import { inspectRepo, listBranches, listLinkedWorktrees } from "../ipc/worktree";
import type { TeamTargetHead } from "../ipc/generated/lifecycle/TeamTargetHead";
import type { ProjectRef } from "../domain/projectInstance";
import type { Place } from "../domain/lifecycle";
import { getSettings } from "./settingsManager";
import { nextAgentType, nextYolo } from "./newAgentDefaults";
import { doorOf, type AgentDoors, type DoorName, type DoorOutcome } from "./agentDoors";
import type { Deck } from "./useDeck";
import { errorMessage, type ModelChoice } from "@keepdeck/plugin-api";
import type { ModelsAnswer } from "../ipc/generated/model-catalog/ModelsAnswer";
import type { ModelsWant } from "../ipc/generated/model-catalog/ModelsWant";
import type { ModelCatalogs } from "./modelCatalogs";

/** Where a door's refusal is heard. A door the person opened must fail
 * VISIBLY — a dialog that just closes reads as success — and `confirm`
 * answers nothing, so the notice is a callback rather than a rejected
 * promise the caller would have to remember to catch. Which door refused,
 * and in what words, is the owner's answer (`agentDoors`); this only says
 * where each is heard. */
export interface AgentDialogNotices {
  onResumeFailed(message: string): void;
  onForkFailed(message: string): void;
  /** The project refused the pane — it filled up, or it is gone. The
   * dialog has already closed by then, so without this the agent the user
   * asked for simply never appears. */
  onCreateFailed(message: string): void;
  /** The team was refused after its form was closed. While the form stands
   * the refusal is said there. */
  onTeamFailed(message: string): void;
  /** The same for a standing team that was to change its place. */
  onPlaceFailed(message: string): void;
}

/**
 * The consent a team asks for when its directory is in use.
 *
 * Teams sharing a directory is a way of working, not a mistake — so the door
 * does not refuse, it names who is there and asks. `confirm` re-issues the
 * SAME request carrying the answer. `cancel` drops it and goes back to the
 * form, which stands behind the question as it was filled in.
 */
export interface SharedDirectoryAsk {
  users: string[];
  /** The directory both teams would work in, as the request spelled it. */
  path: string;
  /** What is checked out there. */
  head: TeamTargetHead | null;
  confirm(): void;
  cancel(): void;
}

/** The deck as the dialog reads it: the projects its suggestions and its
 * checks are taken against. Everything the dialog CHANGES goes through the
 * doors, so the deck's actions are not its to hold. */
export type AgentDialogDeck = Pick<Deck, "projects"> & {
  /** What the picker learns about a found session: how it ran. */
  journal: Pick<Deck["journal"], "records">;
};

/** What the dialog is opened FOR, as the caller says it: a new team, a
 * standing team's next place, or a member of the team `teamId`. */
export type AgentDialogOpening =
  /** `start`: the folder or the worktree it was asked from. `onMade`: the team
   * was made while this form stood. */
  | { kind: "new-team"; start?: PlaceStart; onMade?(): void }
  /** Where the team `teamId` starts its next sessions. `onDone`: what the form
   * asked for is over without a refusal. `watched` is false when the form was
   * closed before that, and the team may then stand where it stood. */
  | { kind: "team-place"; teamId: string; onDone?(watched: boolean): void }
  /** `session`: a recorded session the dialog opens already picked.
   * `role`: a role picked before it opened, where one was. */
  | { kind: "member"; teamId: string; session?: SessionPreset; role?: string };


/** Everything the agent dialog ("+ Team" / "Add member") needs to render,
 * captured at open time. */
/** The seats the dialog's team holds on the deck as it stands now — none
 * for a new team, or for a team gone: what the role catalog is asked which
 * roles the team takes, kept current while the dialog stands. */
export function dialogHeld(spec: AgentDialogSpec, projects: Project[]): TeamSeat[] {
  if (spec.target.kind !== "member") return [];
  const project = findProjectByRef(projects, spec.project);
  return project ? seatsOnTeam(project, spec.target.teamId) : [];
}

export interface AgentDialogSpec {
  project: ProjectRef;
  /** What the dialog is for — a new team with a suggested name, or a member
   * of a team that exists, named so the title can say so. */
  target: AgentDialogTarget;
  /** The agent the picker opens on — null when there is none to offer (the
   * catalog loading, or no agent plugin installed): the dialog says so. */
  defaultAgentType: AgentType | null;
  /** A session the dialog opens with, already picked. */
  preset?: SessionPreset;
  /** The role the picker opens on — none unless the person picked it. */
  role?: string;
  /** What a person last started each agent on here. */
  lastModels?: Readonly<Record<string, ModelChoice>>;
  /** The global YOLO preference ([F6]): where the toggle starts for a fresh
   * session; a continued one starts as it ran ([`dialogStartingYolo`]). */
  defaultYolo: boolean;
  /** Whether the Experimental “Remote agents” setting is on — gates the
   *  dialog's "Where: Remote" option regardless of an agent's capability. */
  remoteEnabled: boolean;
  /** The form of a team's place. Null for a member. */
  newTeam: NewTeamAsk | null;
  /** What follows once this form is answered without a refusal. */
  onDone?(watched: boolean): void;
}

/** The standing team a dialog is for, on the deck as it is now. */
function dialogTeam(spec: AgentDialogSpec, projects: Project[]) {
  const project = findProjectByRef(projects, spec.project);
  const team = project && "teamId" in spec.target ? findTeam(project, spec.target.teamId) : undefined;
  return project && team ? { project, team } : null;
}

/** What the dialog is for, with its team's directory as it is now: it can
 * change while a member's form stands. */
export function dialogTarget(spec: AgentDialogSpec, projects: Project[]): AgentDialogTarget {
  const found = dialogTeam(spec, projects);
  if (spec.target.kind !== "member" || !found) return spec.target;
  const { location } = found.team;
  return { ...spec.target, cwd: location.kind === "attached" ? location.cwd : null };
}

/** Where the team stands now, for the form that changes it. Null for any
 * other dialog. */
export function dialogPlace(spec: AgentDialogSpec, projects: Project[], heads: ReadonlyMap<string, GitPosition>): TeamPlace | null {
  const found = spec.target.kind === "team-place" ? dialogTeam(spec, projects) : null;
  return found && teamPlace(found.project, found.team, heads);
}

/** Who a dialog's log lines are about: the team it is for, or the
 * project a team is made in — the agent's id is the machine's, after. */
const dialogTag = (spec: AgentDialogSpec) => ("teamId" in spec.target ? spec.target.teamId : spec.project.id);

/**
 * The agent dialog's presentation: opens it with per-project suggestions,
 * hands a confirmed result to the doors (`agentDoors` — what a confirmed
 * dialog DOES lives there, with its landings and its refusal words), and
 * shows the answer — a notice for a refusal, a standing question for a
 * directory in use. What this hook holds is UI state and the
 * form's data sources; it decides nothing about teams, roles or landings.
 */
export function useAgentDialog(
  deck: AgentDialogDeck,
  agents: AgentInfo[],
  /** Where a "Start from" continuation reports its failure. Explicit rather
   * than optional: an optional here is what forced the argument below to
   * carry a default, and that default is the bug it exists to prevent. */
  notices: AgentDialogNotices,
  /** paneId → the missing directory, from the revive sweep. A pane stuck on a
   * gone folder is going nowhere, so the picker must call its session stopped
   * like the tile and the tray already do — the model alone still reads that
   * pane as rising. */
  blockedPanes: Record<string, string>,
  /** Where a confirmed dialog goes — the "+ Team" and "Add member" doors. */
  agentDoors: AgentDoors,
  /** Which store an agent's sessions are in: two clients of one history
   * name the same. */
  storeId: (agent: string) => string,
  /** Whether a pane's agent runs in YOLO now — its badge's answer. */
  runsYolo: (pane: Pane) => boolean,
  /** The agents' lists of models. */
  modelCatalogs: Pick<ModelCatalogs, "ask">,
) {
  const [dialog, setDialog] = useState<AgentDialogSpec | null>(null);
  /** The open "create anyway?" question, if one is standing. */
  const [sharedAsk, setSharedAsk] = useState<SharedDirectoryAsk | null>(null);
  /** The standing question as the LATE half of `openFor` sees it: that half
   * runs after its IPC awaits, by which time a form opened before the
   * question could otherwise mount on top of it. */
  const askRef = useRef<SharedDirectoryAsk | null>(null);
  askRef.current = sharedAsk;
  /** What a team's form asked for. Closing the form drops it, and with it
   * every answer meant for that form. */
  const sent = useRef<object | null>(null);
  const deckRef = useRef(deck);
  deckRef.current = deck;

  /** How sessions run, asked from the project `home`, as the deck stands. */
  const ranYoloIn = (home: string) =>
    sessionYolo(
      { projects: deckRef.current.projects, journal: deckRef.current.journal.records },
      home,
      storeId,
      runsYolo,
    );

  const openFor = async (project: Project, opening: AgentDialogOpening = { kind: "new-team" }) => {
    // Nothing opens over this form: the choice made in it would be lost.
    if (dialog?.target.kind === "team-place") return;
    const projectRef = { id: project.id, instance: project.instance };
    const defaultType = nextAgentType(agents, project);
    if (opening.kind === "member") {
      // A member runs in its team's directory: nothing to inspect, no
      // location to suggest — the dialog asks for the agent and nothing
      // about where. A team gone by the time the door is pressed opens no
      // dialog at all.
      const team = findTeam(project, opening.teamId);
      if (!team) return;
      const spec: AgentDialogSpec = {
        project: projectRef,
        target: {
          kind: "member",
          teamId: team.id,
          teamName: team.name,
          // Null while the create is out: nothing to resume in or fork into.
          cwd: team.location.kind === "attached" ? team.location.cwd : null,
        },
        // A preset session is one agent's: the dialog opens on that agent.
        defaultAgentType: opening.session?.handle.agent ?? defaultType,
        ...(opening.session && { preset: opening.session }),
        ...(opening.role !== undefined && { role: opening.role }),
        ...(project.lastModels && { lastModels: project.lastModels }),
        defaultYolo: nextYolo(),
        remoteEnabled: getSettings()?.remoteAgents === true,
        newTeam: null,
      };
      // The first line of the dialog's YOLO trail: where the toggle starts
      // and what put it there. The person's flips and the confirm continue
      // it, so a member that came up without the YOLO its person saw can be
      // traced step by step (task-576). Asked the way the dialog itself
      // will ask it, so the line cannot claim a start the toggle does not
      // show.
      const pick = opening.session ? presetPick(opening.session) : null;
      const starts = dialogStartingYolo(spec.defaultYolo, opening.session?.mode ?? "new", pick);
      log.info(
        "web:agents",
        `${dialogTag(spec)}: member dialog opened — YOLO starts ${starts ? "on" : "off"}, ` +
          (pick?.ranYolo === undefined ? "the global default" : "as its source session ran"),
      );
      setDialog(spec);
      return;
    }
    // A question about a directory is standing: the person answers it first.
    if (askRef.current) return;
    const folders = project.folders;
    const openForm = (target: AgentDialogTarget, from: Pick<NewTeamAsk, "start" | "project">, onDone?: AgentDialogSpec["onDone"]) => {
      sent.current = null;
      setDialog({
        project: projectRef,
        target,
        defaultAgentType: defaultType,
        defaultYolo: nextYolo(),
        remoteEnabled: getSettings()?.remoteAgents === true,
        newTeam: { folders, ...from, sending: false, refusal: null, revision: 0 },
        onDone,
      });
    };
    if (opening.kind === "team-place") {
      const team = findTeam(project, opening.teamId);
      // A team still being made has no place to leave.
      if (team?.location.kind !== "attached") return;
      openForm({ kind: "team-place", teamId: team.id, teamName: team.name }, { start: startOfTeam(team, folders) }, opening.onDone);
      return;
    }
    const { start, onMade } = opening;
    // A folder gone from the project by now opens no form on another one.
    if (start && !folders.some(({ id }) => id === start.folderId)) return;
    // Named the way the deck would name it unasked, so the field opens
    // filled and a person who does not care presses Create.
    openForm({ kind: "new-team", suggestedName: nextAutoTeamName(project) }, start ? { start, project: project.name } : {}, (watched) => {
      if (watched) onMade?.();
    });
  };

  /** Which notice a refused door reports through — the one presentation
   * decision left here: the owner says WHICH door refused and in what
   * words; the surface says where that is heard. */
  const notice = (door: DoorName, message: string) => {
    switch (door) {
      case "team":
        notices.onTeamFailed(message);
        return;
      case "place":
        notices.onPlaceFailed(message);
        return;
      case "member":
        notices.onCreateFailed(message);
        return;
      case "resume":
        notices.onResumeFailed(message);
        return;
      case "fork":
        notices.onForkFailed(message);
        return;
      default: {
        const unhandled: never = door;
        throw new Error(`unhandled door: ${JSON.stringify(unhandled)}`);
      }
    }
  };

  /** Show a door's answer: nothing for done, a notice for a refusal. */
  const show = (outcome: DoorOutcome): void => {
    switch (outcome.kind) {
      case "done":
      // Asked of a team's place alone, whose form answers it (`askTeam`).
      case "ask-shared":
        return;
      case "refused":
        notice(outcome.door, outcome.message);
        return;
      default: {
        const unhandled: never = outcome;
        throw new Error(`unhandled door outcome: ${JSON.stringify(unhandled)}`);
      }
    }
  };

  /** Ask for what a team's form holds while it stands: closed once done,
   * told of a refusal, and behind the question about a directory in use. */
  const askTeam = (dlg: AgentDialogSpec, result: AgentDialogResult) => {
    const mine = {};
    sent.current = mine;
    const standing = () => sent.current === mine;
    const form = (change: Partial<NewTeamAsk>) =>
      setDialog((open) => open?.newTeam ? { ...open, newTeam: { ...open.newTeam, ...change } } : open);
    const refused = (message: string, unsure = false) => {
      if (!standing()) return notice(doorOf(dlg.target), message);
      sent.current = null;
      setDialog((open) => open?.newTeam
        ? { ...open, newTeam: { ...open.newTeam, sending: false, refusal: message, unsure, revision: open.newTeam.revision + 1 } }
        : open);
    };
    const answer = (outcome: DoorOutcome): void => {
      if (outcome.kind === "refused") return refused(outcome.message, outcome.unsure);
      const watched = standing();
      if (outcome.kind === "done") {
        if (watched) {
          sent.current = null;
          setDialog(null);
        }
        dlg.onDone?.(watched);
        return;
      }
      if (!watched) return;
      setSharedAsk({
        users: outcome.users,
        path: outcome.path,
        head: outcome.head,
        confirm: () => {
          setSharedAsk(null);
          void outcome.anyway().then(answer, (error: unknown) => refused(errorMessage(error)));
        },
        cancel: () => {
          sent.current = null;
          setSharedAsk(null);
          form({ sending: false });
        },
      });
    };
    form({ sending: true, refusal: null });
    void agentDoors
      .confirm({ project: dlg.project, target: dlg.target, result, wanted: standing })
      .then(answer, (error: unknown) => refused(errorMessage(error)));
  };

  const confirm = (result: AgentDialogResult) => {
    const dlg = dialog;
    if (!dlg || dlg.newTeam?.sending) return;
    // What the dialog asked for, in the log: the agent, and the YOLO it sent
    // beside whether that agent can take one at all — an agent that started
    // without the YOLO the person meant can then be traced to the toggle or
    // to the agent (task-576). "+ Team" lands no agent, whatever its hidden
    // picker holds, so it has no YOLO to report. A continued session is
    // named: the toggle starts as that session ran, which no flip shows.
    const landed = dlg.target.kind === "member" ? result.agentType : null;
    const yolo = landed === null
      ? "n/a"
      : result.yolo
        ? "on"
        : agentSupportsYolo(agents, landed) ? "off" : "off (the agent declares no YOLO)";
    const continued = landed !== null && result.session
      ? `, ${result.session.mode} of ${result.session.handle.sessionId}`
      : "";
    log.info("web:agents", `${dialogTag(dlg)}: ${dlg.target.kind} dialog confirmed — ${landed ?? "no agent"}${continued}, YOLO ${yolo}`);
    if (dlg.newTeam) {
      askTeam(dlg, result);
      return;
    }
    // Closed first, whatever the door answers: a refusal is a notice, and it
    // does not stack on top of this dialog.
    setDialog(null);
    void agentDoors
      .confirm({ project: dlg.project, target: dlg.target, result })
      .then(show, (error: unknown) =>
        // The owner answers refusals as outcomes; a throw is a defect on its
        // side. Heard rather than swallowed — the dialog is already closed,
        // and an unhandled rejection is silence to the person.
        notice("member", errorMessage(error)),
      );
  };

  /** The standing team whose place is being chosen. */
  const moving = dialog?.target.kind === "team-place" ? dialog.target.teamId : undefined;
  /** What a team's form asks of the folder picked in it. */
  const placeReads = {
    inspect: inspectRepo,
    trees: listLinkedWorktrees,
    branches: listBranches,
    holders: async (path: string) =>
      folderHolders(await claimsOn(path), dialog?.project.id ?? "", deckRef.current.projects, moving),
    place: (folderId: string, candidate: Place | null) => {
      if (!dialog) return Promise.reject(new Error("the form is closed"));
      return locationFor(dialog.project.id, candidate, folderId, moving);
    },
    directory: (path: string) => {
      if (!dialog) return Promise.reject(new Error("the form is closed"));
      return agentDoors.directory(dialog.project, path, moving);
    },
  };

  /**
   * The "Start from" picker's paged option source: one agent's sessions from
   * the search index, newest first (an empty query) or content/title-matched
   * (FTS — the same engine as the global browser). The dialog drives paging
   * through the shared engine ([[usePagedSessionSearch]]); this maps one page
   * of hits into pick rows and forwards the full match count.
   *
   * The index knows nothing of how a session ran; the pane holding it does,
   * and the journal for the sessions KeepDeck ran in any project, the
   * dialog's own asked first. That is what a continuation's YOLO starts from.
   */
  const searchSessions = async (
    agent: AgentType,
    query: string,
    limit: number,
    offset: number,
  ): Promise<Page<SessionPickRow>> => {
    const page = await indexSearch(query, limit, offset, storeId(agent));
    const ranYoloOf = dialog ? ranYoloIn(dialog.project.id) : null;
    return {
      rows: page.hits.map((hit) => {
        // The index key says where to search. The picker owns which CLI to launch.
        const handle = handleFromHit({ ...hit, agent });
        const ranYolo = ranYoloOf?.(handle);
        return { handle, mtime: hit.mtime, ...(ranYolo !== undefined && { ranYolo }) };
      }),
      total: page.total,
    };
  };

  /** How a session is already held by a pane: running behind a live PTY,
   * stopped (idle — restored, parked or suspended), or not at all — the picker
   * dims claimed rows for resume with the honest wording. */
  // Stable across the app's renders (the deck is read through its ref):
  // the picker memoizes its rows on it.
  const sessionClaim = useCallback(
    (session: SessionClaimKey): "running" | "stopped" | null =>
      sessionClaimant(
        deckRef.current.projects,
        session,
        (paneId) => paneId in blockedPanes,
        storeId,
      )?.reads ?? null,
    [blockedPanes, storeId],
  );

  /** What `agent` offers where the dialog's member would run. */
  const askModels = async (agent: AgentType, want: ModelsWant, choice: ModelChoice | null): Promise<ModelsAnswer> => {
    const project = dialog ? findProjectByRef(deckRef.current.projects, dialog.project) : undefined;
    const team = project && dialog?.target.kind === "member" ? findTeam(project, dialog.target.teamId) : undefined;
    if (!project || !team) return { kind: "failed" };
    const place = { agent, project: { id: project.id, instance: project.instance }, cwd: teamFolder(team) };
    try {
      return await modelCatalogs.ask(place, want, choice ?? undefined);
    } catch (error) {
      log.warn("web:models", `the models of ${agent} were not asked for: ${errorMessage(error)}`);
      return { kind: "failed" };
    }
  };

  /** What was already asked of the lifecycle is still done: its refusal is
   * then a notice. */
  const cancel = () => {
    sent.current = null;
    setDialog(null);
  };

  /** The person flipped the dialog's YOLO toggle: a step of the trail its
   * opening starts and its confirm ends (task-576). */
  const yoloToggled = (on: boolean) => {
    if (!dialog) return;
    log.info("web:agents", `${dialogTag(dialog)}: YOLO toggled ${on ? "on" : "off"} in the dialog`);
  };

  /** A busy or stalled card's Fork: the member dialog for the pane's team,
   * its bound session already picked to fork — the role still the person's
   * to choose. A pane with nothing bound has nothing to open it for. */
  const forkPaneSession = (projectId: string, paneId: string) => {
    const project = findProject(deckRef.current.projects, projectId);
    const pane = project?.panes.find((candidate) => candidate.id === paneId);
    if (!project || !pane) return;
    const handle = paneSessionHandle(project, pane);
    if (!handle) return;
    void openFor(project, { kind: "member", teamId: pane.team.teamId, session: { mode: "fork", handle, ranYolo: runsYolo(pane) } });
  };

  /** The empty team's sessions list: a recorded session continued onto the
   * team under the role picked there. A fork opens the member dialog on that
   * session and role, so the YOLO it starts with is seen before it runs. A
   * resume does so only to bring back a YOLO its row does not carry
   * ([`resumeDropsYolo`]); any other goes straight to its door, its answer
   * shown the same way. */
  const continueSession = (
    project: Project,
    teamId: string,
    mode: "resume" | "fork",
    handle: SessionHandle,
    role: string,
  ) => {
    if (mode === "fork") {
      const ranYolo = ranYoloIn(project.id)(handle);
      void openFor(project, { kind: "member", teamId, role, session: { mode, handle, ranYolo } });
      return;
    }
    if (
      agentSupportsYolo(agents, handle.agent) &&
      resumeDropsYolo(handle, deckRef.current.journal.records, project.id, storeId)
    ) {
      void openFor(project, { kind: "member", teamId, role, session: { mode, handle, ranYolo: true } });
      return;
    }
    void agentDoors
      .resumeSession({ project: { id: project.id, instance: project.instance }, teamId, handle, role })
      .then(show, (error: unknown) => notice("resume", errorMessage(error)));
  };

  // A team's form lists the project's folders as they are now.
  const shown: AgentDialogSpec | null = dialog?.newTeam
    ? { ...dialog, newTeam: { ...dialog.newTeam, folders: findProjectByRef(deck.projects, dialog.project)?.folders ?? [] } }
    : dialog;

  return {
    dialog: shown,
    sharedAsk,
    placeReads,
    openFor,
    confirm,
    cancel,
    yoloToggled,
    continueSession,
    forkPaneSession,
    searchSessions,
    sessionClaim,
    askModels,
  };
}
