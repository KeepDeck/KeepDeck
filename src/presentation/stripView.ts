/**
 * What the left strip says, decided apart from the markup that draws it:
 * one mark per workspace in use, in deck order — the way between them; an
 * archived workspace has no mark, and the places a mark moves to are among
 * the marks there are —
 * and, when the strip slides open, each workspace's teams under it (user
 * decision 2026-10-01: the reveal is the team switcher; at rest the strip
 * stays marks only).
 *
 * A mark is the only view into a workspace that is not on screen, so it
 * wears that workspace's loudest state, whatever it is — failed, waiting,
 * working, done, idle, starting, or a hollow ring while none of its agents
 * runs — and no dot only when nobody is there. The dots are folded HERE:
 * each team's from its own members' marks ([`teamDot`]), then the
 * workspace's from its teams'.
 *
 * It also names the ACTIVE workspace and where it sits, for the bar's crumb
 * (`workspaceCrumbView`).
 */
import {
  membersOf,
  openTeamOf,
  stepPlaces,
  teamsOf,
  visibleWorkspaces,
  type Workspace,
  type WorkspacePlace,
  type WorkspaceView,
} from "../domain/deck";
import { foldMarks, type AgentMark, type MarkOf } from "./agentMark";
import { badgeCount, counted } from "./countWords";
import { workspaceMarks } from "./workspaceMark";
import { NEW_PROJECT_LABEL } from "./deckPresence";
import type { ActiveWorkspace } from "./workspaceCrumbView";
import { TEAM_CARD_WORDS, teamDot, type TeamCardDot } from "./teamCardView";

/** One team under its workspace in the slid-open strip. */
export interface StripTeam {
  id: string;
  name: string;
  /** The team's own dot, UNREDUCED — creating says itself here, where the
   * mark has it as starting. */
  dot: TeamCardDot;
  /** The team the workspace has open (its stage shows it). */
  open: boolean;
  /** The row's accessible name: the team and how it is doing. */
  label: string;
}

/** One workspace's mark in the column. */
export interface WorkspaceMark {
  id: string;
  name: string;
  /** Up to two letters, what the mark itself says. */
  initials: string;
  active: boolean;
  /** Its workspace's loudest state; null only for one nobody is in. */
  dot: AgentMark | null;
  /** The mark's tooltip and accessible name. */
  label: string;
  /** Its teams in deck order — what the slid-open strip lists under it. */
  teams: readonly StripTeam[];
  /** Where its menu can move it, as for the active one's crumb. */
  moveUp: WorkspacePlace | null;
  moveDown: WorkspacePlace | null;
}

/** The door at the strip's foot into the archived workspaces (the
 * Workspaces window). */
export interface ArchivedDoor {
  /** How many are archived, as the badge on its corner says it. */
  count: string;
  /** Its tooltip and accessible name. */
  label: string;
}

export interface StripView {
  marks: readonly WorkspaceMark[];
  /** Null while no workspace is archived: then there is no door. */
  archivedDoor: ArchivedDoor | null;
  /** The page to return to from settings. Null when no project is on screen. */
  active: (ActiveWorkspace & { teamOpen?: string }) | null;
}

export const STRIP_WORDS = {
  /** The strip as a screen reader names it. */
  nav: "Projects",
  addWorkspace: NEW_PROJECT_LABEL,
  projectSettings: "Project settings",
  projectSettingsLabel: (name: string) => `Project settings for ${name}`,
  projectSettingsTitle: (name: string) => `Project settings · ${name}`,
  /** The build at the strip's foot, in full. */
  build: (version: string) => `KeepDeck ${version}`,
  /** The chevron that opens or closes a workspace's team list. */
  showTeams: (workspace: string) => `Show teams of ${workspace}`,
  hideTeams: (workspace: string) => `Hide teams of ${workspace}`,
  /** The strip foot's door into the archived workspaces: its name beside it
   * while the strip is open, and its tooltip and accessible name. */
  archivedDoor: "Archived",
  archivedDoorLabel: (count: number) => `${counted(count, "archived project")} — open the Projects window`,
} as const;

const DOT_WORDS: Record<AgentMark, string> = {
  failed: "something failed",
  waiting: "someone needs you",
  working: "working",
  done: "done",
  idle: "idle",
  starting: "starting",
  stopped: "no agent is running",
};

/** A workspace's dot from its teams' dots, through the ONE ladder
 * (`foldMarks`). A failed create is `failed`, loud as a failed turn; a
 * create in flight is a team on its way up. None with no agent there to be
 * stopped. */
function markDot(teamDots: readonly TeamCardDot[], agents: number): AgentMark | null {
  const mark = foldMarks(teamDots.map((dot) => (dot === "creating" ? "starting" : dot)));
  return mark === "stopped" && agents === 0 ? null : mark;
}

export function stripView(
  workspaces: readonly Workspace[],
  markOf: MarkOf,
  activeId: string,
  /** Each workspace's view — which team its stage has open. */
  viewByWs: Readonly<Record<string, WorkspaceView>>,
): StripView {
  let active: StripView["active"] = null;
  const shown = visibleWorkspaces(workspaces);
  // Over every workspace, archived ones included: letters stay put when one
  // is put away or restored.
  const letters = workspaceMarks(workspaces);
  const order = shown.map((ws) => ws.id);
  const marks = shown.map((ws, position): WorkspaceMark => {
    const openTeam = openTeamOf(ws, viewByWs[ws.id]);
    // ONE pass: each team's dot is the row's, and the same dots fold into
    // the mark's — the two can never rank a team differently.
    const teams = teamsOf(ws).map((team): StripTeam => {
      const teamState = teamDot(team, membersOf(ws, team.id).map((pane) => markOf(pane.id)));
      return {
        id: team.id,
        name: team.name,
        dot: teamState,
        open: team.id === openTeam?.id,
        label: `${team.name} — ${TEAM_CARD_WORDS.dot[teamState]}`,
      };
    });
    const dot = markDot(teams.map((team) => team.dot), ws.panes.length);
    const steps = stepPlaces(order, ws.id, position);
    if (ws.id === activeId) {
      active = { id: ws.id, name: ws.name, moveUp: steps.up, moveDown: steps.down, teamOpen: openTeam?.id };
    }
    return {
      id: ws.id,
      name: ws.name,
      initials: letters.get(ws.id) ?? "?",
      active: ws.id === activeId,
      dot,
      label: dot ? `${ws.name} — ${DOT_WORDS[dot]}` : ws.name,
      teams,
      moveUp: steps.up,
      moveDown: steps.down,
    };
  });
  return { marks, active, archivedDoor: archivedDoor(workspaces.length - shown.length) };
}

/** The door into the archived workspaces, while there is any to go to. */
function archivedDoor(count: number): ArchivedDoor | null {
  return count > 0 ? { count: badgeCount(count), label: STRIP_WORDS.archivedDoorLabel(count) } : null;
}
