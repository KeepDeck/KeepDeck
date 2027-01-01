/**
 * What confirming the agent dialog DOES — the "+ Team", "Change working
 * directory…" and "Add member" doors, as one owner.
 *
 * The dialog collects; this asks. A new team is made and entered. A standing
 * team's next sessions are sent to another place. A member
 * is seated on its team, or its recorded session is resumed, or forked into
 * the team's directory. Each is one intent to the lifecycle machine, which
 * makes the ids; every refusal comes back as WORDS the door only has to
 * show, and a directory another team already works in comes back as a
 * QUESTION carrying the request to issue once the person answers — so the
 * door holds no retry of its own.
 */
import type { ModelChoice } from "@keepdeck/plugin-api";
import type { AgentDialogTarget } from "../domain/agents";
import type { AgentDialogResult, AgentLocation } from "../presentation/agentDialog";
import type { SessionHandle } from "../domain/journal";
import type { TeamTargetHead } from "../ipc/generated/lifecycle/TeamTargetHead";
import type { TeamTargetPreview } from "../ipc/generated/lifecycle/TeamTargetPreview";
import { findTeam, findWorkspaceByRef, NO_AGENT_MESSAGE, WORKSPACE_GONE_MESSAGE, type Workspace } from "../domain/deck";
import { agentDraftFromRequest, type IntentOutcome } from "../domain/lifecycle";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import { intentOutcomeText } from "../presentation/lifecycleWords";
import { teamPlaceOutcomeText } from "../presentation/newTeamPlace";
import type { AgentOrchestrator, ContinueOptions } from "./agentOrchestrator";
import type { StageActions } from "./stageActions";
import { chosenDirectory, placeSite, teamBirth, type PreviewTarget, type TeamSite } from "./teamBirth";
import { directoryUsers, unavailableTarget } from "../presentation/sharedDirectoryMessage";

/** A confirmed dialog: what it was opened for, and what the person chose. */
export interface DoorRequest {
  /** The exact workspace lifetime the dialog opened for — a replacement
   * under the same public id is not it. */
  workspace: WorkspaceRef;
  target: AgentDialogTarget;
  result: AgentDialogResult;
  /** Whether the person still waits for the team's form. Asked once its place
   * is read: a form closed before that asks for nothing. Asked again once a
   * new team is made: closed meanwhile, the team stands and the stage stays as it is. */
  wanted?(): boolean;
}

/** Which door a refusal is about — the surface picks the notice by it. */
export type DoorName = "team" | "place" | "member" | "resume" | "fork";

export type DoorOutcome =
  | { kind: "done" }
  /** Refused, in the words every door uses for that refusal. `unsure`: what
   * was asked for may have been done all the same. */
  | { kind: "refused"; door: DoorName; message: string; unsure?: boolean }
  /** Not a refusal: the directory is another team's, and the person has
   * not been asked whether a second team may work there. `anyway` is the
   * SAME request, issued once the person says yes. */
  | { kind: "ask-shared"; users: string[]; path: string; head: TeamTargetHead | null; anyway(): Promise<DoorOutcome> };

/** A recorded session resumed onto a team without the dialog — the empty
 * team's sessions list, where the role is the one thing asked. */
export interface ResumeRequest {
  workspace: WorkspaceRef;
  teamId: string;
  handle: SessionHandle;
  role: string;
}

export interface AgentDoors {
  confirm(request: DoorRequest): Promise<DoorOutcome>;
  resumeSession(request: ResumeRequest): Promise<DoorOutcome>;
  /** The word on a folder picked for a new team, or for the standing `team`.
   * Asked while the form stands: nothing is saved by it. */
  directory(workspace: WorkspaceRef, path: string, team?: string): Promise<TeamTargetPreview>;
}

export interface AgentDoorsDeps {
  orchestrator: Pick<AgentOrchestrator, "createTeam" | "changeTeamTarget" | "createPane" | "resumeSession" | "forkSession">;
  deck: {
    workspaces(): Workspace[];
    /** The dialog opens on it next time; null = the CLI's own settings. */
    rememberModel(ref: WorkspaceRef, agentType: string, choice: ModelChoice | null): void;
  };
  /** The stage's writer: the team just made is entered — where the
   * person's attention is. */
  stage: Pick<StageActions, "enterTeam">;
  /** The checked directory and its teams, panes and sessions. */
  previewTeamTarget: PreviewTarget;
}

/** The door a dialog opened for `target` confirms through. */
export function doorOf(target: AgentDialogTarget): DoorName {
  switch (target.kind) {
    case "new-team":
      return "team";
    case "team-place":
      return "place";
    case "member":
      return "member";
  }
}

const DONE: DoorOutcome = { kind: "done" };
const refused = (door: DoorName, message: string): DoorOutcome => ({ kind: "refused", door, message });

/** A door's answer to what the machine said: done, or its refusal's words. */
function answered(door: DoorName, outcome: IntentOutcome): DoorOutcome {
  const words = door === "place" ? teamPlaceOutcomeText(outcome) : intentOutcomeText(outcome);
  if (words === null) return DONE;
  const unsure = outcome.kind === "unanswered" ? outcome.reply.kind === "unknown" : outcome.kind === "refused" && outcome.refusal.kind === "teamNotMoved";
  return { ...refused(door, words), ...(unsure && { unsure }) };
}

export function createAgentDoors(deps: AgentDoorsDeps): AgentDoors {
  const { orchestrator, deck, stage } = deps;

  /** Sends a team to the place picked for it, asking first when others work
   * in that directory. */
  async function land(door: DoorName, site: TeamSite, send: (site: TeamSite) => Promise<IntentOutcome>): Promise<DoorOutcome> {
    const go = async (share: boolean) => answered(door, await send(site.kind === "checked" ? { ...site, share } : site));
    if (site.kind === "checked" && site.users.length) {
      return { kind: "ask-shared", users: directoryUsers(deck.workspaces(), site.users, "project"), path: site.checked.cwd, head: site.checked.git?.head ?? null, anyway: () => go(true) };
    }
    return go(false);
  }

  /** The "+ Team" door: a team and nothing else — no agent lands here. */
  async function makeTeam(ws: Workspace, workspace: WorkspaceRef, name: string, location: AgentLocation, wanted: () => boolean): Promise<DoorOutcome> {
    const birth = await teamBirth(ws, name, location, deps.previewTeamTarget);
    if (!wanted()) return DONE;
    if (birth.kind === "taken") return refused("team", `A team called “${birth.name}” already exists here.`);
    if (birth.kind !== "ready") return refused("team", unavailableTarget(birth));
    return land("team", birth.site, async (site) => {
      const made = await orchestrator.createTeam({ workspace, name, site });
      if (made.kind === "accepted" && made.minted.team !== null && wanted()) void stage.enterTeam(workspace.id, made.minted.team);
      return made;
    });
  }

  /** The "Change working directory…" door: the team's next sessions start
   * there, and the ones it has keep their own folders. */
  async function moveTeam(workspace: WorkspaceRef, teamId: string, location: AgentLocation, wanted: () => boolean): Promise<DoorOutcome> {
    const place = await placeSite(workspace, location, deps.previewTeamTarget, teamId);
    if (!wanted()) return DONE;
    if (place.kind !== "ready") return refused("place", unavailableTarget(place));
    const previous = location.kind === "new" ? location.previous : undefined;
    return land("place", place.site, (site) => orchestrator.changeTeamTarget(workspace, teamId, site, previous));
  }

  /** A recorded session continued onto a member's team — resumed in place,
   * or forked INTO the team's directory. Both land on THIS team, by id: two
   * teams can share a directory. Its directory is read as the team stands
   * now, not as a dialog saw it. The role rides along, and the landing
   * honours it or refuses it. The person asked for it. */
  async function continueOnto(
    workspace: WorkspaceRef,
    teamId: string,
    session: NonNullable<AgentDialogResult["session"]>,
    opts: { name?: string; yolo?: boolean; role: string },
  ): Promise<DoorOutcome> {
    const ws = findWorkspaceByRef(deck.workspaces(), workspace);
    const live = ws ? findTeam(ws, teamId) : undefined;
    if (!live) return refused(session.mode, WORKSPACE_GONE_MESSAGE);
    const options: ContinueOptions = { ...opts, team: teamId, asker: "user" };
    if (session.mode === "resume") {
      return answered("resume", await orchestrator.resumeSession(workspace.id, session.handle, options));
    }
    if (live.location.kind !== "attached") return refused("fork", "the team's directory is not there yet");
    return answered("fork", await orchestrator.forkSession(workspace.id, session.handle, options));
  }

  return {
    directory: (workspace, path, team) => chosenDirectory(workspace, path, deps.previewTeamTarget, team),

    resumeSession: ({ workspace, teamId, handle, role }) => continueOnto(workspace, teamId, { mode: "resume", handle }, { role }),

    async confirm({ workspace, target, result, wanted = () => true }) {
      const ws = findWorkspaceByRef(deck.workspaces(), workspace);
      if (!ws) {
        // Said rather than returned quietly: the dialog has already closed,
        // so silence is an agent the person asked for that never appears.
        return refused(doorOf(target), WORKSPACE_GONE_MESSAGE);
      }
      if (target.kind === "team-place") {
        if (!result.location) throw new Error("a team's place was confirmed without one");
        return moveTeam(workspace, target.teamId, result.location, wanted);
      }
      if (target.kind === "new-team") {
        if (!result.location) throw new Error("a new team was confirmed without a place");
        return makeTeam(ws, workspace, result.teamName ?? target.suggestedName, result.location, wanted);
      }
      const { agentType } = result;
      if (!agentType?.trim()) return refused("member", NO_AGENT_MESSAGE);
      // An absent role is the role rule's to refuse, in its own words.
      const role = result.role ?? "";

      // Lifecycle rechecks the selected session at the door.
      const { session } = result;
      if (session) {
        return continueOnto(workspace, target.teamId, session, {
          name: result.name,
          yolo: result.yolo,
          role,
        });
      }
      // A fresh member, joining its team by id — the directory is the
      // team's, not the dialog's to choose. The person asked for it.
      const seated = await orchestrator.createPane({
        workspace,
        pane: agentDraftFromRequest(agentType, result),
        team: target.teamId,
        role,
        asker: "user",
      });
      const { modelChoice, remoteEndpoint } = result;
      if (seated.kind === "accepted" && modelChoice !== undefined && !remoteEndpoint) {
        deck.rememberModel(workspace, agentType, modelChoice);
      }
      return answered("member", seated);
    },
  };
}
