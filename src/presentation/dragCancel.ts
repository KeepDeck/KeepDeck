import { findProject, openTeamOf, stagePanes, type DeckState, type Pane } from "../domain/deck";
import { visiblePanes } from "./stage/onStage";

/** What a pointer drag stands on: the deck's projects, which one is in
 * front, and each one's view. */
type DeckFacts = Pick<DeckState, "projects" | "activeId" | "viewByProject">;

/** Whether the deck's change from `before` to `after` cancels a pointer drag
 * holding the stage tiles `tiles`, by pane id. Yes when another project is
 * in front, when its stage has another team open or none, or when a tile the
 * drag holds left the stage's grid: closed, minimized, or put in the tray by
 * a suspend. Nothing else does: an agent added or gone, the projects' order
 * (the strip's own drag writes it), the highlight, the dock. */
export function deckCancelsDrag(
  before: DeckFacts,
  after: DeckFacts,
  tiles: readonly string[],
): boolean {
  return !stageHoldsDrag(after, { projectId: before.activeId, teamId: frontStage(before).teamId, tiles });
}

/** Whether the same stage is in front and still shows the drag's tiles. */
export function stageHoldsDrag(
  deck: DeckFacts,
  { projectId, teamId, tiles }: { projectId: string; teamId: string | null; tiles: readonly string[] },
): boolean {
  if (deck.activeId !== projectId) return false;
  const now = frontStage(deck);
  return now.teamId === teamId && tiles.every((tile) => now.panes.some((pane) => pane.id === tile));
}

/** The stage of the project in front: the team it has open — `null` at the
 * cards level, which a team no longer there reads as — and the tiles on its
 * grid. */
function frontStage(deck: DeckFacts): { teamId: string | null; panes: readonly Pane[] } {
  const project = findProject(deck.projects, deck.activeId);
  const view = deck.viewByProject[deck.activeId];
  return {
    teamId: (project && openTeamOf(project, view)?.id) ?? null,
    panes: project ? visiblePanes(stagePanes(project, view), view) : [],
  };
}
