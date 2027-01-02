/**
 * What a team's card says, decided apart from the markup that draws it.
 *
 * A card is seven things and no more: a dot, the name, the ⋯ menu, the
 * branch, how many agents, the directory, and one line about the team's
 * tasks when it has any. No agent statuses, no
 * terminal tail, no error text, no buttons — those live inside the team
 * and in the menu (the one decision the prototype rounds settled). One
 * anatomy for every state: a team whose directory is still being created,
 * or whose create failed, wears the same card with a different dot and a
 * pending rim, and a team of one is a team like any other — nothing here
 * asks how many members there are except to print the number.
 *
 * The MENU is described, not performed (the `trayChips` precedent): its lines
 * are the team's one line-set (`teamMenuView`), the crumb's too, and the
 * stage turns each into the callback it owns.
 *
 * The dot is the members' marks folded to one (`foldMarks`), with the two
 * states only a team has slotted in:
 *
 *   failed › waiting › tree failed › creating › working › done › idle ›
 *   starting › stopped
 *
 * A member needing the person outranks a directory that is not there —
 * the person can answer now, and the create is nothing to answer — and a
 * failed create outranks any quieter member, because until it is retried
 * nothing on the team can work.
 */
import {
  baseName,
  createFailed,
  membersOf,
  teamHeldPath,
  teamsOf,
  type GitPosition,
  type Team,
  type TeamActs,
  type Project,
} from "../domain/deck";
import type { TeamShape } from "../ipc/generated/arrangement/TeamShape";
import { foldMarks, type AgentMark, type MarkOf } from "./agentMark";
import type { HeldBoard } from "./tasks/boardView";
import { countsLine } from "./tasks/teamCardTasksLine";
import { teamMenuView, type TeamMenuItem } from "./teamMenuView";

export type TeamCardDot = AgentMark | "creating";

/** Every word a team card says — the card maps, it never spells. */
export const TEAM_CARD_WORDS = {
  /** The dot's tooltip, and what a screen reader says for it. */
  dot: {
    failed: "Needs attention",
    waiting: "Waiting for you",
    creating: "Creating the worktree",
    working: "Working",
    done: "Done",
    idle: "Idle",
    starting: "Starting",
    stopped: "No agent is running",
  } satisfies Record<TeamCardDot, string>,
  /** The card as a screen reader names it. */
  card: (name: string) => `Team ${name}`,
  /** How many agents are on the team. */
  agents: (size: number) => (size === 0 ? "No agents" : `${size} agent${size === 1 ? "" : "s"}`),
  /** The tasks line's tip: what a press on it opens. */
  board: (name: string) => `Open ${name}'s board`,
  /** The directory's line, as what a press on it does. */
  changeDirectory: (name: string) => `Change working directory for ${name}`,
  changeDirectoryHint: (cwd: string) => `Change working directory · ${cwd}`,
  openHint: "Open the team — double-click to rename",
} as const;

export interface TeamCardView {
  id: string;
  name: string;
  /** The branch the team works on — the live head's when one is known,
   * else the one on record, or the one its create is heading for. Null
   * for a directory with no branch to speak of. */
  branch: string | null;
  /** Where the team works: its directory, or the path its create is
   * heading for. */
  cwd: string;
  /** How many agents are on it. */
  size: number;
  dot: TeamCardDot;
  /** The directory's last segment — what the card prints; `cwd` is its
   * tooltip. */
  dir: string;
  /** Whether a press on the directory changes it: when its menu line can. */
  dirOpens: boolean;
  /** The card's line about its board, or null for a team with no tasks
   * (or while the board is not read). */
  tasksLine: string | null;
  /** The card's classes: its dot's tone, and the pending rim. */
  className: string;
  /** The ⋯ menu's lines, each with why it is refused right now. Opening is
   * not one: the whole card is the way in — though a line of the team's
   * shape opens the team, once its arrangement answered, so the shape is
   * seen. Empty for a team the orchestrator no longer holds. */
  menu: readonly TeamMenuItem[];
}

/** The branch a team works on, as every surface says it: the live head's
 * when one is known, else the one on record, or the one its create is
 * heading for. Null for a directory with no branch to speak of. */
export function teamBranchOf(team: Team, head?: GitPosition): string | null {
  const location = team.location;
  if (location.kind === "provisioning") return location.intent.branch ?? null;
  return head?.branch ?? location.branch ?? null;
}

/**
 * A team's dot — the ladder at the top of this file, and the one place it
 * is decided. The card draws it big beside a pending rim; the strip folds
 * the teams into its project mark; neither may rank these states its own way.
 */
export function teamDot(
  team: Pick<Team, "location">,
  /** The members' marks, in any order. */
  marks: readonly AgentMark[],
): TeamCardDot {
  const location = team.location;
  const creating = location.kind === "provisioning";
  const treeFailed = createFailed(location);
  const mark = foldMarks(marks);
  return mark === "failed" || mark === "waiting"
    ? mark
    : treeFailed
      ? "failed"
      : creating
        ? "creating"
        : mark;
}

/** The live git head at a team's directory — the one answer to "which
 * head belongs to this team", for the card and the bar alike. */
export function teamHead(team: Team, heads: ReadonlyMap<string, GitPosition>): GitPosition | undefined {
  return heads.get(teamHeldPath(team));
}

/** Every card of a project, in deck order, over the board as its machine
 * publishes it. */
export function teamCardsViewOn(
  project: Project,
  markOf: MarkOf,
  heads: ReadonlyMap<string, GitPosition>,
  /** The project's board as the page holds it, or null while it holds
   * none. */
  board: HeldBoard | null,
  /** Whom each team's Suspend and Resume would take — the orchestrator's
   * answer, the one its doors act on. */
  actsOf: (teamId: string) => TeamActs | null,
  /** Each team's shape — the arrangement's answer its menu offers the
   * shape's lines by — or null while it is not heard. */
  shapeOf: (teamId: string) => TeamShape | null,
): TeamCardView[] {
  return teamsOf(project).map((team) =>
    teamCardView(
      project,
      team,
      membersOf(project, team.id).map((pane) => markOf(pane.id)),
      actsOf(team.id),
      teamHead(team, heads),
      board ? countsLine(board.teams[team.id]?.counts) : null,
      shapeOf(team.id),
    ),
  );
}

function teamCardView(
  project: Project,
  team: Team,
  /** The members' marks, in any order. */
  marks: readonly AgentMark[],
  acts: TeamActs | null,
  /** The live git head at the team's directory, when the app has read one. */
  head: GitPosition | undefined,
  /** The card's line about its board, or null while the board is not read
   * or the team has no tasks. */
  tasksLine: string | null,
  /** The team's shape, or null while it is not heard. */
  shape: TeamShape | null,
): TeamCardView {
  const creating = team.location.kind === "provisioning";
  const dot = teamDot(team, marks);
  const cwd = teamHeldPath(team);
  const menu = teamMenuView(project, team, acts, "card", shape);
  return {
    id: team.id,
    name: team.name,
    branch: teamBranchOf(team, head),
    cwd,
    size: membersOf(project, team.id).length,
    dot,
    dir: baseName(cwd),
    dirOpens: menu.some((item) => item.action === "change-directory" && item.refusal === null),
    tasksLine,
    className: `team-card team-card--${dot}${creating ? " team-card--pending" : ""}`,
    menu,
  };
}
