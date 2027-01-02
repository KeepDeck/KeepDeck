/**
 * The deck's owner for the lifecycle machine's commands, and for the one
 * roster change an agent asks (`team.role`). Each command is one change to
 * the deck, written through the deck's one queue of writes (deckWrites) —
 * planned on a draft of the deck, and written only once the frames of the
 * deck it makes are in — and its answer names the deck revision the write
 * landed at: the machine holds it durable once a save reaches that
 * revision. A command whose change is already there — asked again after a
 * restart — answers unchanged. A write the frames' fault kept from landing
 * changed nothing, and is refused as failed, its code logged.
 *
 * Who may stand on a team, at which seat, and which seat a role change
 * comes to are the role catalog's, in Rust: asked through its doors with
 * the team's seats as they stand. So a step awaits an answer between
 * reading the deck and writing it — and every step of this owner runs in
 * ONE queue, one at a time, so what was read is still the deck when the
 * answer lands. Nothing is written before a step's last answer: a step
 * judges first (a team it is about to make holds nobody), then writes. The
 * deck's checks that guard a write are made in the write's own plan, on the
 * deck it is planned on: a deck written past the queue while the write
 * waited for its frames has the plan judged again.
 *
 * A new pane is admitted in the step it is written: its team's cap, its
 * role by the catalog, the conversation it resumes by the one claim rule —
 * the claim asked after the catalog answered, since conversations change
 * outside this queue. A refusal is answered as that rule's kind — never
 * words: the page says it — and nothing of the pane is written. A new team
 * lands with its first members whole or not at all. What the person sees of
 * a new member is written in the step that seats it, by who asked for it;
 * a fork's arrival right after the member it names is declared in that
 * step too, so the queue tells the arrangement before the deck is written;
 * that it was seated is answered once the step's write has landed — its
 * asker waits for its process, whichever project is on screen, and the
 * machine owes it a first start from that answer.
 */
import {
  findTeam,
  findProject,
  membersOf,
  remoteEndpointOf,
  sameDirectory,
  sessionClaimant,
  startFromTeam,
  teamFull,
  teamNameOf,
  teamTakes,
  type Pane,
  type Team,
  type TeamLocation,
  type Project,
} from "../../domain/deck";
import { folderFactsOf, paneDraftOf, roleRefused, teamDraftOf, type MemberLanding, type OwnerRefusal, type PaneDraft } from "../../domain/lifecycle";
import { matchesPlannedRole } from "../spawnSpecs/role";
import { roleOfSeat, seatOf, seatsOnTeam, type ReassignRefusal } from "../../domain/mail";
import { createProjectInstance } from "../../domain/projectInstance";
import type { AssignmentPort } from "./reassign";
import type { Assignment } from "../../ipc/generated/lifecycle/Assignment";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { TeamDestination } from "../../ipc/generated/lifecycle/TeamDestination";
import type { TeamPlace } from "../../ipc/generated/lifecycle/TeamPlace";
import type { Admission } from "../../ipc/generated/roles/Admission";
import type { PowerRefusal } from "../../ipc/generated/roles/PowerRefusal";
import type { RoleRefusal } from "../../ipc/generated/roles/RoleRefusal";
import type { Seat } from "../../ipc/generated/roles/Seat";
import type { Seating } from "../../ipc/generated/roles/Seating";
import type { RosterDoors } from "../../ipc/roles";
import type { DeckStore } from "../deckStore";
import { landOn } from "../../presentation/stage/landing";
import type { DeckDraft, DeckWrites } from "../deckWrites";
import { stageSteps } from "../stageActions";
import { logFrameFault } from "../stageFrames";
import { ownerRefused, type CommandOwner } from "../lifecycleSnapshot";
import { currentBindings } from "./recordedStart";
import { landingOf } from "./landingOf";
import { conversationOf, sameFact, staleStep, startIdleOf, teamSourceOf, projectSettingsOf, type StartFactsOwner } from "./startFacts";

/** A member being seated: its pane, its draft — whose role is the ask until
 * the catalog answers, then the address it gave — the role the catalog
 * named beside that address, and its landing, read off the command's draft
 * (landingOf): who asked for it, or null. */
type Member = { pane: string; start?: Pane["start"]; assignmentUuid?: string; draft: PaneDraft; roleId: string | null; landing: MemberLanding | null };

export type Reassigned =
  | { ok: true; role: string; roleId: string | null; launch?: "starting" | "running" | "stopped"; team: { id: string; name: string } }
  | { ok: false; refusal: ReassignRefusal<RoleRefusal, PowerRefusal> };

export interface DeckOwner extends CommandOwner {
  /** `target`, a member of `caller`'s team, takes `role` from now on, the
   * team's roster settled in the same step — the team, and whose it is, as
   * they stand when the step runs. */
  reassign(projectId: string, caller: string, target: string, role: string): Promise<Reassigned>;
  /** The runtime is going: a step still waiting on the catalog writes
   * nothing, and no step runs after. */
  dispose(): void;
}

/** The role catalog's no, as the owner answers it. */
function refusedFor(refusal: RoleRefusal): OwnerRefusal {
  const problem = refusal.why.kind === "misfit" ? refusal.why.problem : undefined;
  return roleRefused(refusal.why.kind, refusal.address, refusal.open.map((open) => open.address), problem);
}

/** A queued step that outlived the runtime: it writes nothing. */
class Disposed extends Error {
  constructor() {
    super("the deck's owner is gone");
  }
}

/** A deck as a check reads it: the deck as it stands, or a draft of it. */
type DeckRead = Pick<DeckStore, "getSnapshot">;

export function createDeckCommands(
  /** The deck as it stands: what a step reads before it asks the catalog. */
  store: Pick<DeckStore, "getSnapshot" | "revision">,
  /** The deck's one queue of writes: every write of a step goes through it. */
  writes: DeckWrites,
  doors: RosterDoors,
  ports: {
    storeId?(agent: string): string;
    assignments: AssignmentPort;
    confirmTeam(id: CommandId, project: Project, folderId: string,
      write: (current: () => boolean, destination: TeamDestination) => Promise<Outcome>): Promise<Outcome>;
    confirmDetach(id: CommandId, project: Project, folderId: string, write: (current: () => boolean) => Promise<Outcome>): Promise<Outcome>;
    plannedRoleId(pane: string): string | null | undefined;
    /** Whether a pane the person suspends goes to the tray: where they keep
     * suspended agents, read at each suspend. */
    suspendedToTray(paneId: string): boolean;
    /** The page's facts of its panes, as a start's step is judged by. */
    facts: Pick<StartFactsOwner, "names" | "seq" | "clearing">;
    /** The machine still asks for `id`. */
    due(id: CommandId): boolean;
  },
): DeckOwner {
  const answer = (kind: "applied" | "unchanged"): Outcome => ({ kind, revision: store.revision() });
  const rejected = ownerRefused;
  const lookupProject = (id: string, deck: DeckRead = store): Project | undefined => findProject(deck.getSnapshot().projects, id);

  let disposed = false;
  let tail: Promise<unknown> = Promise.resolve();
  /** `step` once every step before it is done — one that failed included:
   * a step that throws answers its own caller, and the queue goes on. */
  function queued<T>(step: () => T | Promise<T>): Promise<T> {
    const run = tail.then(() => {
      if (disposed) throw new Disposed();
      return step();
    });
    tail = run.catch(() => undefined);
    return run;
  }
  /** After an answer from the catalog: still the runtime's to write. */
  function live(): void {
    if (disposed) throw new Disposed();
  }

  /** What the catalog seats `members` as, asked with the team's seats. */
  async function seating(held: readonly Seat[], members: readonly Member[]): Promise<Seating> {
    return (await doors.admit(held, members.map((member) => member.draft.role))).verdict;
  }

  /**
   * One write of a step, through the deck's one queue of writes: `plan`
   * judges and writes on the draft it is given, and answers why not, or
   * null. Its refusal is answered as it stands; else applied or unchanged —
   * by whether it changed the deck — at the revision the write landed at.
   * The frames' fault wrote nothing: the command is refused as failed, the
   * fault's code logged. A write the runtime outlived wrote nothing either:
   * the step ends as every step of this owner does once it is gone. With
   * `basis`, the one fact `plan` reads besides the deck, it is planned again
   * when that moved while it waited.
   */
  async function written(plan: (deck: DeckDraft) => OwnerRefusal | null, basis?: () => boolean): Promise<Outcome> {
    const done = await writes.write(plan, undefined, basis);
    if (done.kind === "gone") throw new Disposed();
    if (done.kind === "failed") {
      logFrameFault("the deck's owner wrote nothing", done.fault);
      return rejected({ kind: "failed" });
    }
    if (done.value !== null) return rejected(done.value);
    return { kind: done.changed ? "applied" : "unchanged", revision: done.revision };
  }

  /**
   * After the catalog's `seated` answer — called in the plan of the write
   * that follows it, on the deck it is planned on: still the runtime's, the
   * members at the seats the catalog gave, and the claim rule asked against
   * that deck, with the members ahead of each on the team. Why not, or
   * null. Writes nothing.
   */
  function settled(on: DeckRead, projectId: string, teamId: string, members: readonly Member[], seated: Seating): OwnerRefusal | null {
    live();
    if (seated.kind === "refused") return refusedFor(seated.refusal);
    for (const [i, member] of members.entries()) {
      const seat = seated.seats[i];
      if (!matchesPlannedRole(ports.plannedRoleId(member.pane), seat)) {
        return { kind: "notTaken", what: "agent" };
      }
      member.draft.role = seat.address;
      member.roleId = seat.roleId;
    }
    const project = lookupProject(projectId, on);
    if (!project) return { kind: "gone", what: "project" };
    let prospective = project;
    for (const member of members) {
      const resumes = member.draft.session;
      const deck = on.getSnapshot().projects.map((other) => (other.id === project.id ? prospective : other));
      if (resumes && sessionClaimant(deck, { agent: member.draft.agentType, sessionId: resumes.id }, () => false, ports.storeId)) {
        return { kind: "sessionHeld" };
      }
      prospective = { ...prospective, panes: [...prospective.panes, paneOf(member, teamId)] };
    }
    return null;
  }

  function paneOf(member: Member, teamId: string): Pane {
    const { role, session, ...rest } = member.draft;
    return {
      id: member.pane,
      ...rest,
      team: { teamId, role, roleId: member.roleId, ...(member.assignmentUuid !== undefined && { assignmentUuid: member.assignmentUuid }) },
      ...(session && { session: { id: session.id, boundAt: new Date().toISOString() } }),
    };
  }

  /** Write `members` onto the team, on `deck`; if it refuses any of them,
   * or the project holds a pane under one's id already — another's, never
   * written over — take back every one this call wrote, and only those.
   * Once every one landed, what the person sees of them, by who asked for
   * each (stage/landing), over the deck as it stood before them — on the
   * same draft, so the view is written in the same step as the members, and
   * the frame of the deck the step makes, prepared before the deck is
   * written, is the frame of that view: a member's first size is read off
   * it. And each fork's arrival after the member its landing names,
   * declared on the draft: the queue tells the arrangement of it before
   * the frames are prepared. Whether all landed. */
  function seat(deck: DeckDraft, projectId: string, teamId: string, members: readonly Member[]): boolean {
    const before = deck.getSnapshot();
    const written: string[] = [];
    const takeBack = (): false => {
      for (const pane of written) deck.closeAgent(projectId, pane);
      return false;
    };
    for (const member of members) {
      const project = lookupProject(projectId, deck);
      if (!project || project.panes.some((pane) => pane.id === member.pane)) return takeBack();
      const pane = paneOf(member, teamId);
      deck.addAgentPane(projectId, { ...pane, start: member.start ?? startFromTeam(project, pane) });
      written.push(member.pane);
      const landed = lookupProject(projectId, deck)?.panes.find((pane) => pane.id === member.pane);
      if (landed?.team.teamId !== teamId) return takeBack();
    }
    landOn(stageSteps(deck), projectId, before, members);
    for (const member of members) {
      const after = member.landing?.after;
      if (after !== undefined) deck.arrive({ team: teamId, pane: member.pane, after });
    }
    return true;
  }

  /** `members` settled and seated on the team, on `deck`: why not, or null. */
  function seatSettled(deck: DeckDraft, projectId: string, teamId: string, members: readonly Member[], seated: Seating): OwnerRefusal | null {
    const refusal = settled(deck, projectId, teamId, members, seated);
    if (refusal !== null) return refusal;
    return seat(deck, projectId, teamId, members) ? null : { kind: "notTaken", what: "agent" };
  }

  /** The write of a step that seats `members` through `plan`, answered
   * seated with them once it has landed — after the write, never in its
   * plan, which may be judged again on a deck written past the queue: the
   * machine owes each a first start from that answer. */
  async function seatWritten(members: readonly Member[], plan: (deck: DeckDraft) => OwnerRefusal | null, basis?: () => boolean): Promise<Outcome> {
    const outcome = await written(plan, basis);
    if (outcome.kind !== "applied") return outcome;
    const remote = members.filter(({ draft }) => remoteEndpointOf(draft) !== null).map(({ pane }) => pane);
    return { kind: "seated", revision: outcome.revision, panes: members.map(({ pane }) => pane), remote };
  }

  function matchesDestination(team: Team, destination: TeamDestination): boolean {
    return team.location.kind === "attached" && team.location.cwd === destination.cwd
      && (team.location.branch ?? null) === destination.branch && sameFact(teamSourceOf(team), destination.source);
  }

  /** The team's next target only: members keep their starts. A page opened
   * after this was written finds it done, and a team sent elsewhere since
   * stays there. */
  function moveTeam(cmd: Extract<Cmd, { kind: "moveTeam" }>): Promise<Outcome> {
    return written((deck) => {
      const project = lookupProject(cmd.project, deck);
      const team = project && findTeam(project, cmd.team);
      if (!project || !team) return { kind: "gone", what: "team" };
      const at = (destination: TeamDestination) => team.location.kind === "attached"
        && sameDirectory(team.location.cwd, destination.cwd) && (team.location.branch ?? null) === destination.branch
        && sameFact(teamSourceOf(team), destination.source);
      const { cwd, branch, source } = cmd.to;
      if (at(cmd.to)) return null;
      if (!at(cmd.from)) return { kind: "failed" };
      const location = attachedAt(cwd, branch);
      deck.applyProjectEdit({ ...project, teams: project.teams?.map((row) => row === team ? { ...row, location, source } : row) });
      return null;
    });
  }

  async function changeTeamTarget(id: CommandId, cmd: Extract<Cmd, { kind: "changeTeamTarget" }>): Promise<Outcome> {
    const project = lookupProject(cmd.project);
    if (!project || project.archived) return rejected({ kind: "gone", what: "project" });
    const team = findTeam(project, cmd.team);
    if (!team) return rejected({ kind: "gone", what: "team" });
    const { place, previous } = cmd;
    if (place.kind !== "checking") return rejected({ kind: "failed" });
    if (place.replay) {
      return matchesDestination(team, place.replay) ? answer("unchanged") : rejected({ kind: "failed" });
    }
    if (project.instance !== place.instance || team.location.kind !== "attached"
      || !sameDirectory(team.location.cwd, previous.cwd) || (team.location.branch ?? null) !== previous.branch) {
      return rejected({ kind: "historyUnavailable" });
    }
    return ports.confirmTeam(id, project, place.folderId, (fresh, { cwd, branch, source }) => {
      const stands = () => ports.due(id) && fresh();
      return written((deck) => {
        if (!stands() || lookupProject(cmd.project, deck) !== project) return { kind: "historyUnavailable" };
        const location = attachedAt(cwd, branch);
        const teams = project.teams?.map((row) => row === team ? { ...row, location, source } : row);
        deck.applyProjectEdit({ ...project, teams });
        return null;
      }, stands);
    });
  }

  async function addTeam(id: CommandId, cmd: Extract<Cmd, { kind: "addTeam" }>): Promise<Outcome> {
    const project = lookupProject(cmd.project);
    if (!project) return rejected({ kind: "gone", what: "project" });
    const members: Member[] = [];
    for (const member of cmd.members) {
      const draft = paneDraftOf(member.draft);
      if (!draft) return rejected({ kind: "unreadable", what: "agent" });
      members.push({ pane: member.pane, assignmentUuid: member.assignmentUuid, draft, roleId: null, landing: landingOf(member.draft) });
    }
    const place = cmd.place;
    const existing = findTeam(project, cmd.team);
    const attach = place.kind === "checking" ? place.attach : undefined;
    if (place.kind === "checking" && place.replay) {
      const { cwd, branch } = place.replay;
      const complete = existing && existing.name === teamDraftOf(cmd.draft)?.name && matchesDestination(existing, place.replay)
        && (!attach || sameFact(folderFactsOf(project.folders.filter((folder) => folder.id === attach.id)), [attach]))
        && project.panes.filter((pane) => pane.team.teamId === cmd.team).length === members.length
        && members.every(({ pane, assignmentUuid, draft }) => {
          const row = project.panes.find((candidate) => candidate.id === pane);
          return row?.team.teamId === cmd.team && row.team.assignmentUuid === assignmentUuid
            && row.team.role === draft.role && row.agentType === draft.agentType
            && row.start?.kind === "fixed" && row.start.cwd === cwd && (row.start.branch ?? null) === branch;
        });
      return complete ? answer("unchanged") : rejected({ kind: "failed" });
    }
    if (existing) {
      if (place.kind === "checking") return rejected({ kind: "failed" });
      // Asked again: the team is there. Unchanged only if its first members
      // are too — a deck that kept the team without some of them gets them
      // now, or the command would be settled with its members never seated.
      const missing = members.filter((member) => !project.panes.some((pane) => pane.id === member.pane));
      if (missing.length === 0) return answer("unchanged");
      if (!teamTakes(project, cmd.team, missing.length)) return rejected({ kind: "teamFull" });
      const seated = await seating(seatsOnTeam(project, cmd.team), missing);
      return seatWritten(missing, (deck) => seatSettled(deck, cmd.project, cmd.team, missing, seated));
    }
    const team = teamDraftOf(cmd.draft);
    if (!team) return rejected({ kind: "unreadable", what: "team" });
    // Judged before the team is drawn: it holds nobody yet.
    if (!teamTakes({ panes: [] }, cmd.team, members.length)) return rejected({ kind: "teamFull" });
    const seated = await seating([], members);
    const apply = (place: Pick<Team, "location" | "source">, stands?: () => boolean) => seatWritten(members, (deck) => {
      if (stands && (!stands() || lookupProject(cmd.project, deck) !== project)) return { kind: "historyUnavailable" };
      const refusal = settled(deck, cmd.project, cmd.team, members, seated);
      if (refusal !== null) return refusal;
      if (!lookupProject(cmd.project, deck)) return { kind: "gone", what: "project" };
      deck.createTeam(cmd.project, { id: cmd.team, name: team.name, ...place });
      const created = lookupProject(cmd.project, deck);
      if (!created || !findTeam(created, cmd.team) || !seat(deck, cmd.project, cmd.team, members)) {
        deck.dissolveTeam(cmd.project, cmd.team);
        return { kind: "notTaken", what: created && findTeam(created, cmd.team) ? "agent" : "team" };
      }
      // Publish the attachment in the same draft, only after all seats succeeded.
      if (attach) {
        const ready = lookupProject(cmd.project, deck);
        if (!ready) return { kind: "gone", what: "project" };
        deck.applyProjectEdit({ ...ready, folders: [...ready.folders, attach] });
      }
      return null;
    }, stands);
    if (place.kind === "attached") {
      return apply({ location: attachedAt(place.cwd, place.branch), source: place.source ?? null });
    }
    if (place.kind === "provisioning") {
      // The machine says where the worktree is made from, or nothing does.
      return place.repo === undefined ? rejected({ kind: "failed" }) : apply({ location: birthAt(place.repo, place) });
    }
    if (project.instance !== place.instance) return rejected({ kind: "historyUnavailable" });
    return ports.confirmTeam(id, project, place.folderId, (fresh, { cwd, branch, source }) =>
      apply({ location: attachedAt(cwd, branch), source }, () => ports.due(id) && fresh()));
  }

  async function addPane(cmd: Extract<Cmd, { kind: "addPane" }>): Promise<Outcome> {
    const project = lookupProject(cmd.project);
    if (!project) return rejected({ kind: "gone", what: "project" });
    if (project.panes.some((pane) => pane.id === cmd.pane)) return answer("unchanged");
    if (!findTeam(project, cmd.team)) return rejected({ kind: "gone", what: "team" });
    const draft = paneDraftOf(cmd.draft);
    if (!draft) return rejected({ kind: "unreadable", what: "agent" });
    // The team's own cap, before the role is asked.
    if (teamFull(project, cmd.team)) return rejected({ kind: "teamFull" });
    const member: Member = { pane: cmd.pane, assignmentUuid: cmd.assignmentUuid, draft, roleId: null, landing: landingOf(cmd.draft) };
    const { start } = cmd;
    if (start) member.start = { kind: "fixed", cwd: start.cwd, branch: start.branch };
    const seated = await seating(seatsOnTeam(project, cmd.team), [member]);
    return seatWritten([member], (deck) => {
      // Check inside the write, including any replan after a queued frame.
      if (start) {
        if (!draft.session || lookupProject(cmd.project, deck)?.instance !== start.instance) return { kind: "historyUnavailable" };
        const key = { agent: draft.agentType, sessionId: draft.session.id };
        const records = currentBindings(deck.getSnapshot().journal.records, cmd.project, key);
        if (!sameFact(records, start.binding ? [start.binding] : [])) return { kind: "historyUnavailable" };
      }
      return seatSettled(deck, cmd.project, cmd.team, [member], seated);
    });
  }

  /** A member to another standing team, under the role the person picked
   * there, or carrying its own when they picked none; its old conversation
   * reset in the same step. */
  async function movePane(cmd: Extract<Cmd, { kind: "movePane" }>): Promise<Outcome> {
    const project = lookupProject(cmd.project);
    const pane = project?.panes.find((candidate) => candidate.id === cmd.pane);
    if (!project || !pane) return rejected({ kind: "gone", what: "agent" });
    if (pane.team.teamId === cmd.to) return answer("unchanged");
    if (!findTeam(project, cmd.to)) return rejected({ kind: "notTaken", what: "move" });
    if (teamFull(project, cmd.to)) return rejected({ kind: "teamFull" });
    const held = seatsOnTeam(project, cmd.to, pane.id);
    const admitted: Admission =
      cmd.role !== null ? admission((await doors.admit(held, [cmd.role])).verdict) : (await doors.carry(held, seatOf(pane))).verdict;
    live();
    if (admitted.kind === "refused") return rejected(refusedFor(admitted.refusal));
    return written((deck) => {
      if (!lookupProject(cmd.project, deck)) return { kind: "gone", what: "agent" };
      deck.joinTeam(cmd.project, cmd.pane, cmd.to, admitted.seat.address, admitted.seat.roleId);
      const moved = lookupProject(cmd.project, deck)?.panes.find((candidate) => candidate.id === cmd.pane)?.team.teamId === cmd.to;
      if (!moved) return { kind: "notTaken", what: "move" };
      if (cmd.assignmentUuid) deck.identifyAssignments({ [cmd.pane]: cmd.assignmentUuid });
      deck.resetPaneSession(cmd.project, cmd.pane);
      return null;
    });
  }

  function removeTeam(projectId: string, teamId: string): Outcome | Promise<Outcome> {
    return written((deck) => {
      const now = lookupProject(projectId, deck);
      if (!now) return null;
      const members = membersOf(now, teamId);
      if (!members.length && !findTeam(now, teamId)) return null;
      for (const member of members) deck.closeAgent(projectId, member.id);
      deck.dissolveTeam(projectId, teamId);
      const after = lookupProject(projectId, deck);
      return after && (findTeam(after, teamId) || members.some((member) => after.panes.some((pane) => pane.id === member.id)))
        ? { kind: "notTaken", what: "team" }
        : null;
    });
  }

  /** One change through `act` on the draft, answered by whether the deck
   * moved. */
  function through(act: (deck: DeckDraft) => void): Promise<Outcome> {
    return written((deck) => {
      act(deck);
      return null;
    });
  }

  /**
   * A start's change of a pane's marker, or of its conversation: written
   * only while the machine still asks it, of the pane its facts named, the
   * marker and the conversation as the machine read them — judged on the
   * deck the write is planned on, and judged again if that deck, the
   * command or the facts moved before it landed. Otherwise nothing is
   * written, and the step is stale as of the newest facts: one written
   * before a restart shows in them. A conversation cleared is the machine's
   * own once the write lands, and only then.
   */
  async function setWake(id: CommandId, cmd: Extract<Cmd, { kind: "setWake" }>): Promise<Outcome> {
    const { target } = cmd;
    const judged: { stale: Outcome | null } = { stale: null };
    const stands = () => ports.due(id) && ports.facts.names(target);
    const done = await written((deck) => {
      const project = lookupProject(target.project, deck);
      const pane = project?.instance === target.instance ? project.panes.find((candidate) => candidate.id === target.pane) : undefined;
      const read = pane !== undefined && sameFact(startIdleOf(pane.idle), cmd.expected) && sameFact(conversationOf(pane), cmd.conversation);
      judged.stale = staleStep(ports.facts, ports.due(id) && read, target);
      if (judged.stale) return null;
      switch (cmd.edit) {
        case "beginManual":
          deck.requestPanesWake(target.project, [target.pane]);
          break;
        case "park":
          deck.parkPane(target.project, target.pane, "restore");
          break;
        case "clearIdle":
          deck.clearPaneIdle(target.project, target.pane);
          break;
        case "failWake":
          deck.failPaneWake(target.project, target.pane);
          break;
        case "clearConversation": {
          const { conversation } = cmd;
          if (conversation) {
            // The pane moves on: its old conversation is history now, sealed
            // in the journal as its header showed it.
            deck.setPaneSession(target.project, target.pane, null);
            deck.landing(() => ports.facts.clearing(target.pane, conversation));
          } else {
            // A binding no conversation of the pane's stands behind — a
            // server pane's, left from before: let go of, and the journal's
            // record of that id, perhaps another pane's, left as it is.
            deck.resetPaneSession(target.project, target.pane);
          }
          break;
        }
      }
      return null;
    }, stands);
    return judged.stale ?? done;
  }

  /** Compare and write the whole change in one draft. An in-memory bound
   * still in the append queue cannot stand in for the saved conversation. */
  async function beginFresh(id: CommandId, { change }: Extract<Cmd, { kind: "beginFresh" }>): Promise<Outcome> {
    const { target, team, assignmentUuid, expected, conversation, from, cwd, branch } = change;
    const stands = () => ports.due(id) && ports.facts.names(target);
    const judged: { stale: Outcome | null } = { stale: null };
    const done = await written((deck) => {
      const project = lookupProject(target.project, deck);
      const pane = project?.panes.find((candidate) => candidate.id === target.pane);
      const original = pane?.start;
      const start = project && pane && startFromTeam(project, pane);
      const current = project && !project.archived && project.instance === target.instance && ports.due(id)
        && pane && pane.team.teamId === team && (pane.team.assignmentUuid ?? null) === assignmentUuid
        && original?.kind === "fixed" && start?.kind === "fixed" && start.cwd === cwd && (start.branch ?? null) === branch;
      const idle = startIdleOf(pane?.idle);
      // A replay after the write sees a new input version and the exact
      // requested result. A later binding is never part of that result.
      const waking = expected.kind === "ready" ? expected : { kind: "waking", origin: "manual", from: expected };
      if (current && !pane.session && sameFact(idle, waking) && sameFact(original, start)) {
        judged.stale = null;
        return null;
      }
      const read = current && original.cwd === from && sameFact(idle, expected) && sameFact(conversationOf(pane), conversation)
        && (pane.session?.id ?? null) === (conversation?.session ?? null);
      judged.stale = staleStep(ports.facts, !!read, target);
      if (!current || judged.stale) return null;
      if (conversation) {
        const { journal } = deck.getSnapshot();
        const matches = (record: { agent: string; sessionId: string }) =>
          record.agent === conversation.agent && record.sessionId === conversation.session;
        const saved = journal.records[project.id]?.find(matches);
        if (!saved || saved.cwd !== from || saved.branch !== original.branch ||
            (saved.state === "live" && saved.paneId !== pane.id) ||
            journal.tail.some((event) => event.projectId === project.id && event.e === "bound" && matches(event.record))) {
          return { kind: "historyUnavailable" };
        }
      }
      deck.applyProjectEdit({ ...project, panes: project.panes.map((p) => p === pane ? { ...p, start } : p) });
      if (conversation) deck.setPaneSession(project.id, pane.id, null);
      deck.requestPanesWake(project.id, [pane.id]);
      return null;
    }, stands);
    return judged.stale ?? done;
  }

  async function editFolders(id: CommandId, cmd: Extract<Cmd, { kind: "detachFolder" | "changeFolder" }>): Promise<Outcome> {
    const project = lookupProject(cmd.project);
    if (!project || project.archived || (cmd.instance !== null && project.instance !== cmd.instance)) {
      return rejected({ kind: "gone", what: "project" });
    }
    const original = project.folders;
    const current = folderFactsOf(original);
    const target = cmd.kind === "changeFolder" ? cmd.target : cmd.expected.filter((folder) => folder.id !== cmd.folderId);
    const followers = cmd.kind === "changeFolder" && cmd.movedTeams ? new Set(cmd.movedTeams) : null;
    const moved = followers && target.find((folder) => folder.id === cmd.folderId);
    if (followers) {
      // A replay must find the complete write, including the teams. A team
      // can name exactly the same directory without following the folder.
      const from = current.find((folder) => folder.id === cmd.folderId);
      const pending = new Set(followers);
      if (!from || !moved) return rejected({ kind: "failed" });
      for (const team of project.teams ?? []) {
        const source = teamSourceOf(team);
        const follows = source?.folderId === cmd.folderId && source.registration === undefined;
        if (pending.delete(team.id) !== follows ||
            (follows && (team.location.kind !== "attached" || !sameDirectory(team.location.cwd, from.path)))) {
          return rejected({ kind: "failed" });
        }
      }
      if (pending.size) return rejected({ kind: "failed" });
    }
    if (cmd.instance === null && sameFact(current, target)) return answer("unchanged");
    if (!sameFact(current, cmd.expected)) return rejected({ kind: "failed" });
    // Preserve fields from newer versions, also inside the Git stamp.
    const folders = target.map((folder) => {
      const row = original.find((row) => row.id === folder.id);
      if (!row || folder !== moved) return row ?? folder;
      return {
        ...row, ...folder,
        ...(folder.gitIdentity && { gitIdentity: { ...row.gitIdentity, ...folder.gitIdentity } }),
      };
    });

    return ports.confirmDetach(id, project, cmd.folderId, (fresh) => {
      const stands = () => ports.due(id) && fresh();
      return written((deck) => {
        if (!stands() || lookupProject(cmd.project, deck) !== project) return { kind: "historyUnavailable" };
        const teams = !moved || !followers?.size ? project.teams : project.teams?.map((team) =>
          followers.has(team.id) && team.location.kind === "attached"
            ? { ...team, location: { ...team.location, cwd: moved.path } }
            : team);
        deck.applyProjectEdit({ ...project, folders, teams });
        return null;
      }, stands);
    });
  }

  function carry(id: CommandId, cmd: Cmd): Outcome | Promise<Outcome> {
    switch (cmd.kind) {
      case "addProject":
        return written((deck) => {
          const { name, worktreeBaseDir, folders } = cmd.draft;
          const project = lookupProject(cmd.project, deck);
          if (project) {
            const settings = { name, worktreeBaseDir, mark: null };
            if (project.archived || project.panes.length || project.teams?.length ||
              !sameFact(projectSettingsOf(project), settings) || !sameFact(project.folders, folders)) return { kind: "failed" };
            return null;
          }
          deck.createProject({ id: cmd.project, instance: createProjectInstance(), name, worktreeBaseDir, folders, panes: [] });
          return null;
        });
      case "changeFolder":
      case "detachFolder":
        return editFolders(id, cmd);
      case "addFolder":
        return written((deck) => {
          const project = lookupProject(cmd.project, deck);
          if (!project || project.archived || (cmd.instance !== null && project.instance !== cmd.instance)) return { kind: "gone", what: "project" };
          const current = folderFactsOf(project.folders);
          if (sameFact(current, [...cmd.expected, cmd.folder])) return null;
          if (!sameFact(current, cmd.expected)) return { kind: "failed" };
          deck.applyProjectEdit({ ...project, folders: [...project.folders, cmd.folder] });
          return null;
        });
      case "applyProjectEdit":
        return written((deck) => {
          const project = lookupProject(cmd.project, deck);
          if (!project || project.archived || (cmd.instance !== null && project.instance !== cmd.instance)) return { kind: "gone", what: "project" };
          const current = projectSettingsOf(project);
          if (sameFact(current, cmd.target)) return null;
          if (!sameFact(current, cmd.expected)) return { kind: "failed" };
          const { mark, ...fields } = cmd.target;
          const next = { ...project, ...fields };
          if (mark === null) delete next.mark;
          else next.mark = mark;
          deck.applyProjectEdit(next);
          return null;
        });
      case "changeTeamTarget":
        return changeTeamTarget(id, cmd);
      case "moveTeam":
        return moveTeam(cmd);
      case "addTeam":
        return addTeam(id, cmd);
      case "retryTeam":
        return through((deck) => deck.setTeamProvisioningError(cmd.project, cmd.team, null));
      case "settleTeam": {
        const branch = cmd.branch;
        if (branch === null) return rejected({ kind: "noBranch" });
        const { cwd, source } = cmd;
        return through((deck) => deck.resolveTeamProvisioning(cmd.project, cmd.team, { cwd, branch, source: source ?? null }));
      }
      case "failTeam":
        return through((deck) => deck.setTeamProvisioningError(cmd.project, cmd.team, cmd.reason));
      case "addPane":
        return addPane(cmd);
      case "identifyAssignments":
        return through((deck) => deck.identifyAssignments(cmd.assignments));
      case "assignSeat": {
        const pane = lookupProject(cmd.project)?.panes.find((candidate) => candidate.id === cmd.pane);
        if (cmd.assignmentUuid && pane?.team.assignmentUuid === cmd.assignmentUuid) return answer("unchanged");
        const { caller, role } = cmd.assignment;
        return reassign(cmd.project, caller, cmd.pane, role, cmd.assignment, cmd.assignmentUuid).then((result) =>
          "ok" in result && result.ok ? answer("applied") : rejected({ kind: "notTaken", what: "agent" }),
        );
      }
      case "movePane":
        return movePane(cmd);
      case "removePane":
        return written((deck) => {
          if (!lookupProject(cmd.project, deck)?.panes.some((pane) => pane.id === cmd.pane)) return null;
          deck.closeAgent(cmd.project, cmd.pane);
          return lookupProject(cmd.project, deck)?.panes.some((pane) => pane.id === cmd.pane) ? { kind: "notTaken", what: "agent" } : null;
        });
      case "removeTeam":
        return removeTeam(cmd.project, cmd.team);
      case "removeProject":
        return written((deck) => {
          if (!lookupProject(cmd.project, deck)) return null;
          deck.closeProject(cmd.project);
          return lookupProject(cmd.project, deck) ? { kind: "failed" } : null;
        });
      case "markArchived":
        return written((deck) => {
          deck.archiveProject(cmd.project, cmd.panes, cmd.park);
          const project = lookupProject(cmd.project, deck);
          return project && !project.archived ? { kind: "failed" } : null;
        });
      case "settleArchive":
        // Put away, no longer being put away — owing, when the machine says
        // so, what its next launch tries again. Every agent the archive stops
        // the machine stops: no reap is ever owed.
        return written((deck) => {
          deck.settleArchive(cmd.project, { reaps: [], disarm: cmd.disarmOwed });
          const project = lookupProject(cmd.project, deck);
          return project && (project.archived?.phase !== "archived" || !!project.archived.warnings?.disarm !== cmd.disarmOwed) ? { kind: "failed" } : null;
        });
      case "clearArchived":
        return through((deck) => deck.restoreProject(cmd.project));
      case "markStopped":
        return written((deck) => {
          if (lookupProject(cmd.project, deck)?.instance !== cmd.instance) return { kind: "notTaken", what: "agent" };
          deck.parkPane(cmd.project, cmd.pane, "stop");
          const pane = lookupProject(cmd.project, deck)?.panes.find((pane) => pane.id === cmd.pane);
          return pane?.idle?.reason === "parked" ? null : { kind: "notTaken", what: "agent" };
        });
      case "markSuspended":
        // The marker first; the tray entry only ever follows a marker that
        // landed — and never for a pane put back after a wake that failed,
        // which stays where it rose, with its card.
        return written((deck) => {
          deck.suspendPanes(cmd.project, [cmd.pane]);
          const pane = lookupProject(cmd.project, deck)?.panes.find((pane) => pane.id === cmd.pane);
          if (pane?.idle?.reason !== "suspended") return { kind: "notTaken", what: "agent" };
          if (cmd.putBack !== true && ports.suspendedToTray(cmd.pane)) deck.moveSuspendedToTray(cmd.project, cmd.pane);
          return null;
        });
      case "clearSuspended":
        return through((deck) => deck.requestPanesWake(cmd.project, [cmd.pane]));
      case "beginFresh":
        return beginFresh(id, cmd);
      case "setWake":
        return setWake(id, cmd);
      default:
        return rejected({ kind: "wrongOwner", command: cmd.kind });
    }
  }

  /** The caller's team as it stands when the step runs: the seat `target`
   * takes under `role`, asked of the catalog beside every other member as it
   * sits, then written as one change through the deck's queue — under the
   * team's name as it is then — and answered by what landed. A write the
   * frames' fault kept from landing is not taken, its code logged. */
  type Change = { assignment: Assignment; previous: string | undefined };
  async function reassign(projectId: string, caller: string, target: string, role: string, assignment?: Assignment, assignmentUuid?: string): Promise<Reassigned | Change> {
    const gone: Reassigned = { ok: false, refusal: { kind: "gone" } };
    const project = lookupProject(projectId);
    const mine = project?.panes.find((pane) => pane.id === caller);
    const theirs = project?.panes.find((pane) => pane.id === target);
    if (!project || !mine || !theirs) return gone;
    if (assignment && (theirs.team.role !== assignment.from || theirs.team.roleId !== assignment.fromRoleId)) return gone;
    // An address is one member inside one team: the caller's, as it stands now.
    if (theirs.team.teamId !== mine.team.teamId) {
      return { ok: false, refusal: { kind: "elsewhere", team: teamNameOf(project, theirs), mine: teamNameOf(project, mine) } };
    }
    const teamId = mine.team.teamId;
    const members = membersOf(project, teamId);
    // Judged by the caller's seat as well: whether its role may change roles,
    // and give the one asked.
    const { verdict } = await doors.reassign(seatOf(mine), seatsOnTeam(project, teamId, target), seatOf(theirs), role);
    live();
    if (verdict.kind === "refused") return { ok: false, refusal: { kind: "refused", refusal: verdict.refusal } };
    if (verdict.kind === "power") return { ok: false, refusal: { kind: "power", refusal: verdict.refusal } };
    // Only the target's seat is new; every other member keeps its own as it
    // is held — an address is what the board and mail know it by.
    const given = verdict.seat;
    const before = seatOf(theirs);
    const current = roleOfSeat(before)?.role.id;
    const same = (given.address === before.address && given.roleId === before.roleId)
      || (current !== undefined && roleOfSeat(given)?.role.id === current);
    if (!assignment && !same) {
      const observed = ports.assignments.observe(target);
      if (!observed) return { ok: false, refusal: { kind: caller === target ? "selfBusy" : "busy" } };
      return { previous: theirs.session?.id, assignment: { caller, from: before.address, fromRoleId: before.roleId, role, ...observed } };
    }
    if (assignment && same) return { ok: false, refusal: { kind: "notTaken" } };
    const seatOn = (pane: Pane) => (pane.id === target ? given : { address: pane.team.role, roleId: pane.team.roleId });
    const roster = members.map((pane) => ({ paneId: pane.id, role: seatOn(pane).address, roleId: seatOn(pane).roleId }));
    const done = await writes.write((deck): Reassigned => {
      const team = findTeam(lookupProject(projectId, deck) ?? project, teamId);
      if (!team) return gone;
      deck.settleRoster(projectId, teamId, team.name, roster);
      const landed = lookupProject(projectId, deck)?.panes.find((pane) => pane.id === target)?.team;
      if (landed?.teamId !== teamId || landed.role !== given.address || landed.roleId !== given.roleId) return { ok: false, refusal: { kind: "notTaken" } };
      // Renumbering an address keeps its owner. Only AssignSeat replaces it.
      const identity = assignment ? assignmentUuid : theirs.team.assignmentUuid;
      if (identity !== undefined) deck.identifyAssignments({ [target]: identity });
      if (assignment) deck.setPaneSession(projectId, target, null);
      return { ok: true, role: given.address, roleId: given.roleId, team: { id: teamId, name: team.name } };
    });
    if (done.kind === "written") return done.value;
    if (done.kind === "gone") throw new Disposed();
    logFrameFault("the deck's owner wrote no role", done.fault);
    return { ok: false, refusal: { kind: "notTaken" } };
  }

  return {
    carry: (due) => queued(() => carry(due.id, due.cmd)),
    async reassign(projectId, caller, target, role) {
      const prepared = await queued(() => reassign(projectId, caller, target, role));
      if ("ok" in prepared) return prepared;
      // Release the queue before waiting. The machine will need this very
      // owner to recheck the caller and actually perform the write.
      const launch = await ports.assignments.assign({
        kind: "reassign", project: projectId, pane: target, assignment: prepared.assignment,
      }, prepared.previous);
      live();
      if (launch === "failed") return { ok: false, refusal: { kind: "launchFailed" } };
      if (launch === "busy") return { ok: false, refusal: { kind: caller === target ? "selfBusy" : "busy" } };
      if (launch === "refused") return { ok: false, refusal: { kind: "notTaken" } };
      if (launch === "unknown") return { ok: false, refusal: { kind: "unknown" } };
      const project = lookupProject(projectId);
      const seat = project?.panes.find((pane) => pane.id === target)?.team;
      const team = project && seat && findTeam(project, seat.teamId);
      if (!team || !seat) return { ok: false, refusal: { kind: "gone" } };
      return { ok: true, role: seat.role, roleId: seat.roleId, team: { id: team.id, name: team.name }, launch };
    },
    dispose() {
      disposed = true;
    },
  };
}

/** One member's seating, as an admission. */
function admission(seating: Seating): Admission {
  return seating.kind === "refused" ? seating : { kind: "admitted", seat: seating.seats[0] };
}

/** A directory a team runs in, as the deck draws it. */
function attachedAt(cwd: string, branch: string | null): TeamLocation {
  return { kind: "attached", cwd, ...(branch !== null && { branch }) };
}

/** A worktree still being made: it carries the machine's own ticket, its
 * branch named by the machine — the intent's `index` fed only the page's own
 * branch naming, which a named branch never reaches. */
function birthAt(repo: string, place: Extract<TeamPlace, { kind: "provisioning" }>): TeamLocation {
  return {
    kind: "provisioning",
    intent: { repo, path: place.path, branch: place.branch, ...(place.base !== null && { base: place.base }), index: 0 },
  };
}
