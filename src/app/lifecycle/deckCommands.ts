/**
 * The deck's owner for the lifecycle machine's commands, and for the one
 * roster change an agent asks (`team.role`). Each command is one change to
 * the deck, made through the deck's own actions, and its answer names the
 * deck revision the change landed at: the machine holds it durable once a
 * save reaches that revision. A command whose change is already there —
 * asked again after a restart — answers unchanged.
 *
 * Who may stand on a team, at which seat, and which seat a role change
 * comes to are the role catalog's, in Rust: asked through its doors with
 * the team's seats as they stand. So a step awaits an answer between
 * reading the deck and writing it — and every step of this owner runs in
 * ONE queue, one at a time, so what was read is still the deck when the
 * answer lands. Nothing is written before a step's last answer: a step
 * judges first (a team it is about to make holds nobody), then writes.
 *
 * A new pane is admitted in the step it is written: its team's cap, its
 * role by the catalog, the conversation it resumes by the one claim rule —
 * the claim asked after the catalog answered, since conversations change
 * outside this queue. A refusal is answered as that rule's kind — never
 * words: the page says it — and nothing of the pane is written. A new team
 * lands with its first members whole or not at all.
 */
import {
  findTeam,
  findWorkspace,
  membersOf,
  nextAutoTeamName,
  sessionClaimant,
  teamFull,
  teamNameOf,
  teamTakes,
  type Pane,
  type TeamLocation,
  type Workspace,
} from "../../domain/deck";
import { paneDraftOf, roleRefused, teamDraftOf, workspaceDraftOf, type OwnerRefusal, type PaneDraft } from "../../domain/lifecycle";
import { seatOf, seatsOnTeam, type ReassignRefusal } from "../../domain/mail";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import type { Cmd } from "../../ipc/generated/lifecycle/Cmd";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { TeamPlace } from "../../ipc/generated/lifecycle/TeamPlace";
import type { Admission } from "../../ipc/generated/roles/Admission";
import type { PowerRefusal } from "../../ipc/generated/roles/PowerRefusal";
import type { RoleRefusal } from "../../ipc/generated/roles/RoleRefusal";
import type { Seat } from "../../ipc/generated/roles/Seat";
import type { Seating } from "../../ipc/generated/roles/Seating";
import type { RosterDoors } from "../../ipc/roles";
import type { DeckActions } from "../deckActions";
import type { DeckStore } from "../deckStore";
import { ownerRefused, type CommandOwner } from "../lifecycleSnapshot";

/** A member being seated: its pane, its draft — whose role is the ask until
 * the catalog answers, then the address it gave — and the role the catalog
 * named beside that address. */
type Member = { pane: string; draft: PaneDraft; roleId: string | null };

export type Reassigned =
  | { ok: true; role: string; roleId: string | null; team: { id: string; name: string } }
  | { ok: false; refusal: ReassignRefusal<RoleRefusal, PowerRefusal> };

export interface DeckOwner extends CommandOwner {
  /** `target`, a member of `caller`'s team, takes `role` from now on, the
   * team's roster settled in the same step — the team, and whose it is, as
   * they stand when the step runs. */
  reassign(workspaceId: string, caller: string, target: string, role: string): Promise<Reassigned>;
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

export function createDeckCommands(
  store: DeckStore,
  actions: DeckActions,
  doors: RosterDoors,
  /** Whether this pane's suspension goes to the tray: where the person keeps
   * suspended agents, read at each suspend — and never for a pane put back
   * after a wake that failed, which stays where it rose, with its card. */
  placement: { suspendedToTray(paneId: string): boolean } = { suspendedToTray: () => false },
): DeckOwner {
  const answer = (kind: "applied" | "unchanged"): Outcome => ({ kind, revision: store.revision() });
  const changed = (before: number): Outcome => answer(store.revision() === before ? "unchanged" : "applied");
  const rejected = ownerRefused;
  const workspace = (id: string): Workspace | undefined => findWorkspace(store.getSnapshot().workspaces, id);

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
   * After the catalog's `seated` answer — called in the same synchronous run
   * as the write that follows it, nothing awaited between: still the
   * runtime's, the members at the seats the catalog gave, and the claim rule
   * asked against the deck as it stands now, with the members ahead of each
   * on the team. Why not, or null. Writes nothing.
   */
  function settled(wsId: string, teamId: string, members: readonly Member[], seated: Seating): OwnerRefusal | null {
    live();
    if (seated.kind === "refused") return refusedFor(seated.refusal);
    members.forEach((member, i) => {
      member.draft.role = seated.seats[i].address;
      member.roleId = seated.seats[i].roleId;
    });
    const ws = workspace(wsId);
    if (!ws) return { kind: "gone", what: "workspace" };
    let prospective = ws;
    for (const member of members) {
      const resumes = member.draft.session;
      const deck = store.getSnapshot().workspaces.map((other) => (other.id === ws.id ? prospective : other));
      if (resumes && sessionClaimant(deck, { agent: member.draft.agentType, sessionId: resumes.id }, () => false)) {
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
      team: { teamId, role, roleId: member.roleId },
      ...(session && { session: { id: session.id, boundAt: new Date().toISOString() } }),
    };
  }

  /** Write `members` onto the team; if the deck refuses any of them, take
   * back every one this call wrote. Whether all landed. */
  function seat(wsId: string, teamId: string, members: readonly Member[]): boolean {
    const written: string[] = [];
    for (const member of members) {
      actions.addAgentPane(wsId, paneOf(member, teamId));
      const landed = findWorkspace(store.getSnapshot().workspaces, wsId)?.panes.find((pane) => pane.id === member.pane);
      if (landed?.team.teamId !== teamId) {
        for (const pane of [...written, member.pane]) actions.closeAgent(wsId, pane);
        return false;
      }
      written.push(member.pane);
    }
    return true;
  }

  async function addTeam(cmd: Extract<Cmd, { kind: "addTeam" }>): Promise<Outcome> {
    const ws = workspace(cmd.workspace);
    if (!ws) return rejected({ kind: "gone", what: "workspace" });
    const members: Member[] = [];
    for (const member of cmd.members) {
      const draft = paneDraftOf(member.draft);
      if (!draft) return rejected({ kind: "unreadable", what: "agent" });
      members.push({ pane: member.pane, draft, roleId: null });
    }
    if (findTeam(ws, cmd.team)) {
      // Asked again: the team is there. Unchanged only if its first members
      // are too — a deck that kept the team without some of them gets them
      // now, or the command would be settled with its members never seated.
      const missing = members.filter((member) => !ws.panes.some((pane) => pane.id === member.pane));
      if (missing.length === 0) return answer("unchanged");
      if (!teamTakes(ws, cmd.team, missing.length)) return rejected({ kind: "teamFull" });
      const seated = await seating(seatsOnTeam(ws, cmd.team), missing);
      const refusal = settled(cmd.workspace, cmd.team, missing, seated);
      if (refusal !== null) return rejected(refusal);
      const before = store.revision();
      return seat(cmd.workspace, cmd.team, missing) ? changed(before) : rejected({ kind: "notTaken", what: "agent" });
    }
    const team = teamDraftOf(cmd.draft);
    if (!team) return rejected({ kind: "unreadable", what: "team" });
    // Judged before the team is drawn: it holds nobody yet.
    if (!teamTakes({ panes: [] }, cmd.team, members.length)) return rejected({ kind: "teamFull" });
    const seated = await seating([], members);
    const refusal = settled(cmd.workspace, cmd.team, members, seated);
    if (refusal !== null) return rejected(refusal);
    const now = workspace(cmd.workspace);
    if (!now) return rejected({ kind: "gone", what: "workspace" });
    const before = store.revision();
    actions.createTeam(cmd.workspace, { id: cmd.team, name: team.name, location: locationOf(now, cmd.place) });
    const created = workspace(cmd.workspace);
    if (!created || !findTeam(created, cmd.team) || !seat(cmd.workspace, cmd.team, members)) {
      actions.dissolveTeam(cmd.workspace, cmd.team);
      return rejected({ kind: "notTaken", what: created && findTeam(created, cmd.team) ? "agent" : "team" });
    }
    return changed(before);
  }

  async function addPane(cmd: Extract<Cmd, { kind: "addPane" }>): Promise<Outcome> {
    const ws = workspace(cmd.workspace);
    if (!ws) return rejected({ kind: "gone", what: "workspace" });
    if (ws.panes.some((pane) => pane.id === cmd.pane)) return answer("unchanged");
    if (!findTeam(ws, cmd.team)) return rejected({ kind: "gone", what: "team" });
    const draft = paneDraftOf(cmd.draft);
    if (!draft) return rejected({ kind: "unreadable", what: "agent" });
    // The team's own cap, before the role is asked.
    if (teamFull(ws, cmd.team)) return rejected({ kind: "teamFull" });
    const member: Member = { pane: cmd.pane, draft, roleId: null };
    const seated = await seating(seatsOnTeam(ws, cmd.team), [member]);
    const refusal = settled(cmd.workspace, cmd.team, [member], seated);
    if (refusal !== null) return rejected(refusal);
    const before = store.revision();
    return seat(cmd.workspace, cmd.team, [member]) ? changed(before) : rejected({ kind: "notTaken", what: "agent" });
  }

  /** A member to the workspace's root team — the team made here under the
   * machine's id when there is none yet — under the role the person picked
   * there, or carrying its own when they picked none; its old conversation
   * reset in the same step. */
  async function movePane(cmd: Extract<Cmd, { kind: "movePane" }>): Promise<Outcome> {
    const ws = workspace(cmd.workspace);
    const pane = ws?.panes.find((candidate) => candidate.id === cmd.pane);
    if (!ws || !pane) return rejected({ kind: "gone", what: "agent" });
    if (pane.team.teamId === cmd.to) return answer("unchanged");
    const mints = cmd.newRoot && !findTeam(ws, cmd.to);
    if (!mints && !findTeam(ws, cmd.to)) return rejected({ kind: "notTaken", what: "move" });
    if (!mints && teamFull(ws, cmd.to)) return rejected({ kind: "teamFull" });
    // A team the move makes holds nobody yet: judged so, before it is drawn.
    const held = mints ? [] : seatsOnTeam(ws, cmd.to, pane.id);
    const admitted: Admission =
      cmd.role !== null ? admission((await doors.admit(held, [cmd.role])).verdict) : (await doors.carry(held, seatOf(pane))).verdict;
    live();
    if (admitted.kind === "refused") return rejected(refusedFor(admitted.refusal));
    const now = workspace(cmd.workspace);
    if (!now) return rejected({ kind: "gone", what: "agent" });
    const before = store.revision();
    if (mints) {
      actions.createTeam(cmd.workspace, { id: cmd.to, name: nextAutoTeamName(now), location: { kind: "attached", cwd: now.cwd } });
    }
    actions.joinTeam(cmd.workspace, cmd.pane, cmd.to, admitted.seat.address, admitted.seat.roleId);
    const moved = workspace(cmd.workspace)?.panes.find((candidate) => candidate.id === cmd.pane)?.team.teamId === cmd.to;
    if (!moved) {
      if (mints) actions.dissolveTeam(cmd.workspace, cmd.to);
      return rejected({ kind: "notTaken", what: "move" });
    }
    actions.resetPaneSession(cmd.workspace, cmd.pane);
    return changed(before);
  }

  function removeTeam(wsId: string, teamId: string): Outcome {
    const ws = workspace(wsId);
    if (!ws || !findTeam(ws, teamId)) return answer("unchanged");
    const before = store.revision();
    for (const member of membersOf(ws, teamId)) actions.closeAgent(wsId, member.id);
    actions.dissolveTeam(wsId, teamId);
    return changed(before);
  }

  /** One change through `act`, answered by whether the deck moved. */
  function through(act: () => void): Outcome {
    const before = store.revision();
    act();
    return changed(before);
  }

  function carry(cmd: Cmd): Outcome | Promise<Outcome> {
    switch (cmd.kind) {
      case "addWorkspace": {
        if (workspace(cmd.workspace)) return answer("unchanged");
        const draft = workspaceDraftOf(cmd.draft);
        if (!draft) return rejected({ kind: "unreadable", what: "workspace" });
        return through(() => actions.createWorkspace({ id: cmd.workspace, instance: createWorkspaceInstance(), ...draft, panes: [] }));
      }
      case "addTeam":
        return addTeam(cmd);
      case "retryTeam":
        return through(() => actions.setTeamProvisioningError(cmd.workspace, cmd.team, null));
      case "settleTeam": {
        const branch = cmd.branch;
        if (branch === null) return rejected({ kind: "noBranch" });
        return through(() => actions.resolveTeamProvisioning(cmd.workspace, cmd.team, { cwd: cmd.cwd, branch }));
      }
      case "failTeam":
        return through(() => actions.setTeamProvisioningError(cmd.workspace, cmd.team, cmd.reason));
      case "addPane":
        return addPane(cmd);
      case "movePane":
        return movePane(cmd);
      case "removePane":
        if (!workspace(cmd.workspace)?.panes.some((pane) => pane.id === cmd.pane)) return answer("unchanged");
        return through(() => actions.closeAgent(cmd.workspace, cmd.pane));
      case "removeTeam":
        return removeTeam(cmd.workspace, cmd.team);
      case "removeWorkspace":
        if (!workspace(cmd.workspace)) return answer("unchanged");
        return through(() => actions.closeWorkspace(cmd.workspace));
      case "markArchived":
        return through(() => actions.archiveWorkspace(cmd.workspace, cmd.panes));
      case "settleArchive":
        // Put away, no longer being put away — owing, when the machine says
        // so, what its next launch tries again. Every agent the archive stops
        // the machine stops: no reap is ever owed.
        return through(() => actions.settleArchive(cmd.workspace, { reaps: [], disarm: cmd.disarmOwed }));
      case "clearArchived":
        return through(() => actions.restoreWorkspace(cmd.workspace));
      case "markSuspended":
        // The marker first; the tray entry only ever follows a marker that
        // landed.
        return through(() => {
          actions.suspendPanes(cmd.workspace, [cmd.pane]);
          if (placement.suspendedToTray(cmd.pane)) actions.moveSuspendedToTray(cmd.workspace, cmd.pane);
        });
      case "clearSuspended":
        return through(() => actions.requestPanesWake(cmd.workspace, [cmd.pane]));
      default:
        return rejected({ kind: "wrongOwner", command: cmd.kind });
    }
  }

  /** The caller's team as it stands when the step runs: the seat `target`
   * takes under `role`, asked of the catalog beside every other member as it
   * sits, then written as one change — under the team's name as it is then
   * — and answered by what landed. */
  async function reassign(workspaceId: string, caller: string, target: string, role: string): Promise<Reassigned> {
    const gone: Reassigned = { ok: false, refusal: { kind: "gone" } };
    const ws = workspace(workspaceId);
    const mine = ws?.panes.find((pane) => pane.id === caller);
    const theirs = ws?.panes.find((pane) => pane.id === target);
    if (!ws || !mine || !theirs) return gone;
    // An address is one member inside one team: the caller's, as it stands now.
    if (theirs.team.teamId !== mine.team.teamId) {
      return { ok: false, refusal: { kind: "elsewhere", team: teamNameOf(ws, theirs), mine: teamNameOf(ws, mine) } };
    }
    const teamId = mine.team.teamId;
    const members = membersOf(ws, teamId);
    // Judged by the caller's seat as well: whether its role may change roles,
    // and give the one asked.
    const { verdict } = await doors.reassign(seatOf(mine), seatsOnTeam(ws, teamId, target), seatOf(theirs), role);
    live();
    if (verdict.kind === "refused") return { ok: false, refusal: { kind: "refused", refusal: verdict.refusal } };
    if (verdict.kind === "power") return { ok: false, refusal: { kind: "power", refusal: verdict.refusal } };
    const team = findTeam(workspace(workspaceId) ?? ws, teamId);
    if (!team) return gone;
    // Only the target's seat is new; every other member keeps its own as it
    // is held — an address is what the board and mail know it by.
    const written = verdict.seat;
    const seatOn = (pane: Pane) => (pane.id === target ? written : { address: pane.team.role, roleId: pane.team.roleId });
    const roster = members.map((pane) => ({ paneId: pane.id, role: seatOn(pane).address, roleId: seatOn(pane).roleId }));
    actions.settleRoster(workspaceId, teamId, team.name, roster);
    const landed = workspace(workspaceId)?.panes.find((pane) => pane.id === target)?.team;
    if (landed?.teamId !== teamId || landed.role !== written.address || landed.roleId !== written.roleId) return { ok: false, refusal: { kind: "notTaken" } };
    return { ok: true, role: written.address, roleId: written.roleId, team: { id: teamId, name: team.name } };
  }

  return {
    carry: (due) => queued(() => carry(due.cmd)),
    reassign: (workspaceId, caller, target, role) => queued(() => reassign(workspaceId, caller, target, role)),
    dispose() {
      disposed = true;
    },
  };
}

/** One member's seating, as an admission. */
function admission(seating: Seating): Admission {
  return seating.kind === "refused" ? seating : { kind: "admitted", seat: seating.seats[0] };
}

/** Where a new team runs, as the deck draws it. A worktree still being made
 * carries the machine's own ticket, its branch named by the machine — the
 * intent's `index` fed only the page's own branch naming, which a named
 * branch never reaches. */
function locationOf(ws: Workspace, place: TeamPlace): TeamLocation {
  if (place.kind === "attached") return { kind: "attached", cwd: place.cwd, ...(place.branch !== null && { branch: place.branch }) };
  return {
    kind: "provisioning",
    intent: { repo: ws.cwd, path: place.path, branch: place.branch, ...(place.base !== null && { base: place.base }), index: 0 },
  };
}
