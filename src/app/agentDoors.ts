/**
 * What confirming the agent dialog DOES — the "+ Team" and "Add member"
 * doors, as one owner.
 *
 * The dialog collects; this asks. A new team is made and entered. A member
 * is seated on its team, or its recorded session is resumed, or forked into
 * the team's directory. Each is one intent to the lifecycle machine, which
 * makes the ids; every refusal comes back as WORDS the door only has to
 * show, and a directory another team already works in comes back as a
 * QUESTION carrying the create to issue once the person answers — so the
 * door holds no retry of its own.
 */
import type { ModelChoice } from "@keepdeck/plugin-api";
import type { AgentDialogResult, AgentDialogTarget, AgentLocation } from "../domain/agents";
import type { SessionHandle } from "../domain/journal";
import type { TeamTargetHead } from "../ipc/generated/lifecycle/TeamTargetHead";
import { findTeam, findWorkspaceByRef, NO_AGENT_MESSAGE, WORKSPACE_GONE_MESSAGE, type Workspace } from "../domain/deck";
import { agentDraftFromRequest, type IntentOutcome } from "../domain/lifecycle";
import type { WorkspaceRef } from "../domain/workspaceInstance";
import { intentOutcomeText } from "../presentation/lifecycleWords";
import type { AgentOrchestrator, ContinueOptions } from "./agentOrchestrator";
import type { StageActions } from "./stageActions";
import { teamBirth, type PreviewTarget } from "./teamBirth";
import { directoryUsers, unavailableTarget } from "../presentation/sharedDirectoryMessage";

/** A confirmed dialog: what it was opened for, and what the person chose. */
export interface DoorRequest {
  /** The exact workspace lifetime the dialog opened for — a replacement
   * under the same public id is not it. */
  workspace: WorkspaceRef;
  target: AgentDialogTarget;
  result: AgentDialogResult;
  /** Whether the person still waits for a new team. Asked once its place is
   * read: a form closed before that makes nothing. Asked again once it is
   * made: closed meanwhile, the team stands and the stage stays as it is. */
  wanted?(): boolean;
}

/** Which door a refusal is about — the surface picks the notice by it. */
export type DoorName = "team" | "member" | "resume" | "fork";

export type DoorOutcome =
  | { kind: "done" }
  /** Refused, in the words every door uses for that refusal. */
  | { kind: "refused"; door: DoorName; message: string }
  /** Not a refusal: the directory is another team's, and the person has
   * not been asked whether a second team may work there. `anyway` is the
   * SAME create, issued once the person says yes. */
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
}

export interface AgentDoorsDeps {
  orchestrator: Pick<AgentOrchestrator, "createTeam" | "createPane" | "resumeSession" | "forkSession">;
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

const DONE: DoorOutcome = { kind: "done" };
const refused = (door: DoorName, message: string): DoorOutcome => ({ kind: "refused", door, message });

/** A door's answer to what the machine said: done, or its refusal's words. */
function answered(door: DoorName, outcome: IntentOutcome): DoorOutcome {
  const words = intentOutcomeText(outcome);
  return words === null ? DONE : refused(door, words);
}

export function createAgentDoors(deps: AgentDoorsDeps): AgentDoors {
  const { orchestrator, deck, stage } = deps;

  /** The "+ Team" door: a team and nothing else — no agent lands here. */
  async function makeTeam(ws: Workspace, workspace: WorkspaceRef, name: string, location: AgentLocation, wanted: () => boolean): Promise<DoorOutcome> {
    const birth = await teamBirth(ws, name, location, deps.previewTeamTarget);
    if (!wanted()) return DONE;
    if (birth.kind === "taken") return refused("team", `A team called “${birth.name}” already exists here.`);
    if (birth.kind !== "ready") return refused("team", unavailableTarget(birth));
    const selected = birth.site;
    const make = async (share = false): Promise<DoorOutcome> => {
      const made = await orchestrator.createTeam({ workspace, name, site: selected.kind === "checked" ? { ...selected, share } : selected });
      if (made.kind === "accepted" && made.minted.team !== null && wanted()) void stage.enterTeam(workspace.id, made.minted.team);
      return answered("team", made);
    };
    if (selected.kind === "checked" && selected.users.length) {
      return { kind: "ask-shared", users: directoryUsers(deck.workspaces(), selected.users), path: selected.checked.cwd, head: selected.checked.git?.head ?? null, anyway: () => make(true) };
    }
    return make();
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
    resumeSession: ({ workspace, teamId, handle, role }) => continueOnto(workspace, teamId, { mode: "resume", handle }, { role }),

    async confirm({ workspace, target, result, wanted = () => true }) {
      const ws = findWorkspaceByRef(deck.workspaces(), workspace);
      if (!ws) {
        // Said rather than returned quietly: the dialog has already closed,
        // so silence is an agent the person asked for that never appears.
        return refused(target.kind === "new-team" ? "team" : "member", WORKSPACE_GONE_MESSAGE);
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
