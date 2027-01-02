/**
 * What the stage asks the arrangement's frame for, and the key it holds the
 * answer by; and what a tile's first size is asked for.
 *
 * A frame is asked for a team of a project: the team, its members in the
 * deck's order, and the view the stage shows them in — the members it keeps
 * off the grid and the one it shows alone. The stage asks for its open team;
 * a tile's first size, for the team of its pane, open or not. Every part is
 * read through the stage's own slice (`stage.ts`, `onStage.ts`,
 * `resolveFocus`, `membersOf`), the same functions the stage reads, so
 * nothing here decides anything of its own.
 */
import {
  membersOf,
  openTeamOf,
  resolveFocus,
  visibleProjects,
  type DeckState,
  type Pane,
  type Project,
  type ProjectView,
} from "../../domain/deck";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { StageMeasure } from "../../ipc/generated/arrangement/StageMeasure";
import type { TileAsk } from "../../ipc/generated/arrangement/TileAsk";
import { visiblePanes } from "./onStage";

/** The ask of the open team of a project on the stage, and its key. */
export interface StageAsk {
  projectId: string;
  ask: FrameAsk;
  key: string;
}

/** A frame and the ask it answers. */
export interface StageFrame {
  ask: FrameAsk;
  frame: Frame;
}

/** How many members `ask` keeps on the grid: every one not hidden. A
 * maximized one is shown alone, but the others stay on the grid behind it. */
function onGrid(ask: FrameAsk): number {
  const hidden = new Set(ask.view.hidden);
  return ask.members.filter((member) => !hidden.has(member)).length;
}

/** Whether `ask` keeps at most one member on the grid (`onGrid`): a lone
 * tile fills the grid, so it has no other to be told apart from, and
 * minimizing it would leave the grid empty. */
export function aloneOnGrid(ask: FrameAsk): boolean {
  return onGrid(ask) < 2;
}

/**
 * The frame of `project`'s team `teamId`, open on the stage or not: the team's
 * members in the deck's order, those of them off the grid (minimized, or
 * asleep in the tray) and the one shown alone — as the stage shows the team
 * once it is open.
 */
export function teamAsk(project: Project, view: ProjectView | undefined, teamId: string): FrameAsk {
  const members = membersOf(project, teamId);
  const live = visiblePanes(members, view);
  const shown = new Set(live.map((pane) => pane.id));
  return {
    team: teamId,
    members: members.map((pane) => pane.id),
    view: {
      hidden: members.filter((pane) => !shown.has(pane.id)).map((pane) => pane.id),
      maximized: resolveFocus(live, view?.focus),
    },
  };
}

/** The frame `project`'s stage asks for: its open team's (`teamAsk`) — or null
 * at the cards level, where no team is open and nothing is laid out. */
export function askOf(project: Project, view: ProjectView | undefined): FrameAsk | null {
  const team = openTeamOf(project, view);
  return team === undefined ? null : teamAsk(project, view, team.id);
}

/** All first-size asks for a team share a frame. Keep just the latest
 * view per roster. A stage resize changes the tile, not its membership. */
const frames = new WeakMap<readonly Pane[], { view: ProjectView | undefined; asks: Map<string, FrameAsk> }>();

function frameOfTeam(project: Project, view: ProjectView | undefined, id: string): FrameAsk {
  let entry = frames.get(project.panes);
  if (!entry || entry.view !== view) {
    entry = { view, asks: new Map() };
    frames.set(project.panes, entry);
  }
  let frame = entry.asks.get(id);
  if (!frame) {
    frame = teamAsk(project, view, id);
    entry.asks.set(id, frame);
  }
  return frame;
}

// The size epoch belongs to one fixed pane id. Its other inputs are
// shared by the team. Encode the ordered roster only once per frame.
const sizeKeys = new WeakMap<FrameAsk, { stage: StageMeasure | null; moves: number; key: string }>();

export function firstSizeKey(project: Project, view: ProjectView | undefined, team: string, stage: StageMeasure | null, moves: number): string {
  const frame = frameOfTeam(project, view, team);
  const known = sizeKeys.get(frame);
  if (known && known.stage === stage && known.moves === moves) return known.key;
  const key = JSON.stringify([moves, stage, frame]);
  sizeKeys.set(frame, { stage, moves, key });
  return key;
}

/** What `pane`'s first size is asked for: its tile in its team's frame
 * (`teamAsk`) — open on the stage or not — at the `stage` as last measured,
 * if it was. */
export function tileAskOf(
  project: Project,
  view: ProjectView | undefined,
  pane: Pick<Pane, "id" | "team">,
  stage: StageMeasure | null,
): TileAsk {
  const frame = frameOfTeam(project, view, pane.team.teamId);
  return { ...frame, pane: pane.id, stage };
}

/** The key a frame is held by: everything its ask holds, and nothing else —
 * the frame depends on the ask alone, so the project is not in it. */
export function frameKey(ask: FrameAsk): string {
  return JSON.stringify([ask.team, ask.members, ask.view.hidden, ask.view.maximized]);
}

/** The asks of the stage over `state`: one per project it keeps mounted
 * (every one not archived) that has a team open, in the deck's order. */
export function stageAsks(state: DeckState): StageAsk[] {
  return visibleProjects(state.projects).flatMap((project) => {
    const ask = askOf(project, state.viewByProject[project.id]);
    return ask === null ? [] : [{ projectId: project.id, ask, key: frameKey(ask) }];
  });
}
