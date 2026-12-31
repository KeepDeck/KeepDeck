import { findWorkspace, openTeamOf, stagePanes, type DeckState, type Pane } from "../domain/deck";
import { visiblePanes } from "./stage/onStage";

/** What a pointer drag stands on: the deck's workspaces, which one is in
 * front, and each one's view. */
type DeckFacts = Pick<DeckState, "workspaces" | "activeId" | "viewByWs">;

/** Whether the deck's change from `before` to `after` cancels a pointer drag
 * holding the stage tiles `tiles`, by pane id. Yes when another workspace is
 * in front, when its stage has another team open or none, or when a tile the
 * drag holds left the stage's grid: closed, minimized, or put in the tray by
 * a suspend. Nothing else does: an agent added or gone, the workspaces' order
 * (the strip's own drag writes it), the highlight, the dock. */
export function deckCancelsDrag(
  before: DeckFacts,
  after: DeckFacts,
  tiles: readonly string[],
): boolean {
  return !stageHoldsDrag(after, { workspaceId: before.activeId, teamId: frontStage(before).teamId, tiles });
}

/** Whether the same stage is in front and still shows the drag's tiles. */
export function stageHoldsDrag(
  deck: DeckFacts,
  { workspaceId, teamId, tiles }: { workspaceId: string; teamId: string | null; tiles: readonly string[] },
): boolean {
  if (deck.activeId !== workspaceId) return false;
  const now = frontStage(deck);
  return now.teamId === teamId && tiles.every((tile) => now.panes.some((pane) => pane.id === tile));
}

/** The stage of the workspace in front: the team it has open — `null` at the
 * cards level, which a team no longer there reads as — and the tiles on its
 * grid. */
function frontStage(deck: DeckFacts): { teamId: string | null; panes: readonly Pane[] } {
  const ws = findWorkspace(deck.workspaces, deck.activeId);
  const view = deck.viewByWs[deck.activeId];
  return {
    teamId: (ws && openTeamOf(ws, view)?.id) ?? null,
    panes: ws ? visiblePanes(stagePanes(ws, view), view) : [],
  };
}
