/**
 * What the left strip says, decided apart from the markup that draws it:
 * one mark per project in use, in deck order — the way between them; an
 * archived project has no mark, and the places a mark moves to are among
 * the marks there are —
 * and, when the strip slides open, each project's teams under it (user
 * decision 2026-10-01: the reveal is the team switcher; at rest the strip
 * stays marks only).
 *
 * A mark is the only view into a project that is not on screen, so it
 * wears that project's loudest state, whatever it is — failed, waiting,
 * working, done, idle, starting, or a hollow ring while none of its agents
 * runs — and no dot only when nobody is there. The dots are folded HERE:
 * each team's from its own members' marks ([`teamDot`]), then the
 * project's from its teams'.
 *
 * It also names the ACTIVE project and where it sits, for the bar's crumb
 * (`projectCrumbView`).
 */
import {
  membersOf,
  openTeamOf,
  stepPlaces,
  teamsOf,
  visibleProjects,
  type Project,
  type ProjectPlace,
  type ProjectView,
} from "../domain/deck";
import { foldMarks, type AgentMark, type MarkOf } from "./agentMark";
import { badgeCount, counted } from "./countWords";
import { projectMarks } from "./projectMark";
import { NEW_PROJECT_LABEL } from "./deckPresence";
import type { ActiveProject } from "./projectCrumbView";
import { TEAM_CARD_WORDS, teamDot, type TeamCardDot } from "./teamCardView";

/** One team under its project in the slid-open strip. */
export interface StripTeam {
  id: string;
  name: string;
  /** The team's own dot, UNREDUCED — creating says itself here, where the
   * mark has it as starting. */
  dot: TeamCardDot;
  /** The team the project has open (its stage shows it). */
  open: boolean;
  /** The row's accessible name: the team and how it is doing. */
  label: string;
}

/** One project's mark in the column. */
export interface ProjectMark {
  id: string;
  name: string;
  /** Up to two letters, what the mark itself says. */
  initials: string;
  active: boolean;
  /** Its project's loudest state; null only for one nobody is in. */
  dot: AgentMark | null;
  /** The mark's tooltip and accessible name. */
  label: string;
  /** Its teams in deck order — what the slid-open strip lists under it. */
  teams: readonly StripTeam[];
  /** Where its menu can move it, as for the active one's crumb. */
  moveUp: ProjectPlace | null;
  moveDown: ProjectPlace | null;
}

/** The door at the strip's foot into the archived projects (the
 * Projects window). */
export interface ArchivedDoor {
  /** How many are archived, as the badge on its corner says it. */
  count: string;
  /** Its tooltip and accessible name. */
  label: string;
}

export interface StripView {
  marks: readonly ProjectMark[];
  /** Null while no project is archived: then there is no door. */
  archivedDoor: ArchivedDoor | null;
  /** The page to return to from settings. Null when no project is on screen. */
  active: (ActiveProject & { teamOpen?: string }) | null;
}

export const STRIP_WORDS = {
  /** The strip as a screen reader names it. */
  nav: "Projects",
  addProject: NEW_PROJECT_LABEL,
  projectSettings: "Project settings",
  projectSettingsLabel: (name: string) => `Project settings for ${name}`,
  projectSettingsTitle: (name: string) => `Project settings · ${name}`,
  /** The build at the strip's foot, in full. */
  build: (version: string) => `KeepDeck ${version}`,
  /** The chevron that opens or closes a project's team list. */
  showTeams: (project: string) => `Show teams of ${project}`,
  hideTeams: (project: string) => `Hide teams of ${project}`,
  /** The strip foot's door into the archived projects: its name beside it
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

/** A project's dot from its teams' dots, through the ONE ladder
 * (`foldMarks`). A failed create is `failed`, loud as a failed turn; a
 * create in flight is a team on its way up. None with no agent there to be
 * stopped. */
function markDot(teamDots: readonly TeamCardDot[], agents: number): AgentMark | null {
  const mark = foldMarks(teamDots.map((dot) => (dot === "creating" ? "starting" : dot)));
  return mark === "stopped" && agents === 0 ? null : mark;
}

export function stripView(
  projects: readonly Project[],
  markOf: MarkOf,
  activeId: string,
  /** Each project's view — which team its stage has open. */
  viewByProject: Readonly<Record<string, ProjectView>>,
): StripView {
  let active: StripView["active"] = null;
  const shown = visibleProjects(projects);
  // Over every project, archived ones included: letters stay put when one
  // is put away or restored.
  const letters = projectMarks(projects);
  const order = shown.map((project) => project.id);
  const marks = shown.map((project, position): ProjectMark => {
    const openTeam = openTeamOf(project, viewByProject[project.id]);
    // ONE pass: each team's dot is the row's, and the same dots fold into
    // the mark's — the two can never rank a team differently.
    const teams = teamsOf(project).map((team): StripTeam => {
      const teamState = teamDot(team, membersOf(project, team.id).map((pane) => markOf(pane.id)));
      return {
        id: team.id,
        name: team.name,
        dot: teamState,
        open: team.id === openTeam?.id,
        label: `${team.name} — ${TEAM_CARD_WORDS.dot[teamState]}`,
      };
    });
    const dot = markDot(teams.map((team) => team.dot), project.panes.length);
    const steps = stepPlaces(order, project.id, position);
    if (project.id === activeId) {
      active = { id: project.id, name: project.name, moveUp: steps.up, moveDown: steps.down, teamOpen: openTeam?.id };
    }
    return {
      id: project.id,
      name: project.name,
      initials: letters.get(project.id) ?? "?",
      active: project.id === activeId,
      dot,
      label: dot ? `${project.name} — ${DOT_WORDS[dot]}` : project.name,
      teams,
      moveUp: steps.up,
      moveDown: steps.down,
    };
  });
  return { marks, active, archivedDoor: archivedDoor(projects.length - shown.length) };
}

/** The door into the archived projects, while there is any to go to. */
function archivedDoor(count: number): ArchivedDoor | null {
  return count > 0 ? { count: badgeCount(count), label: STRIP_WORDS.archivedDoorLabel(count) } : null;
}
