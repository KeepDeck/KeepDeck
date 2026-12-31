/**
 * The view after a team's shape changed, or was asked to: what the person
 * sees once the arrangement answered an item of the team's ⋯, a divider's
 * release or double-click, a tile's release by its header, or the plaque's
 * Undo — the team opened when its card asked, the members the outcome
 * brings back shown, those a divider's release took past their minimum
 * minimized, the team's maximize ended, so the shape is seen, and the tile
 * moved given the keyboard. The machine decides the shape; this decides the
 * view around it, and the stage's writer takes the steps.
 */
import { findPane, hiddenBy } from "../../domain/deck";
import type { Intent } from "../../ipc/generated/arrangement/Intent";
import type { Outcome } from "../../ipc/generated/arrangement/Outcome";
import type { Refusal } from "../../ipc/generated/arrangement/Refusal";
import type { FrameFaultCode } from "../arrangementWords";
import type { RevealSteps } from "../paneViewActions";
import { afterMoveOn } from "./afterMove";
import { minimizeOn, type MinimizeSteps } from "./minimize";
import { endMaximizeOn, keepOn, settleLoneLoanOn, unhideOn, type UnhideSteps } from "./unhide";

/** Where a shape's item was chosen: a team card's ⋯ (the team is not
 * open), the crumb's ⋯, a divider between the open team's tiles, or the
 * plaque's Undo. */
export type ShapeAsker = "card" | "crumb" | "divider" | "plaque";

/** What an item of a team's shape asks: its `intent`, and where it was
 * chosen. */
export interface ShapeAsk {
  intent: Intent;
  asker: ShapeAsker;
  /** A header move can still update the layout after its selection is stale. */
  moveSelectionIsCurrent?: () => boolean;
}

/** The outcome and its written view, or what kept the action from finishing.
 * A confirming action has already written its view and can retry the fact. */
export type ShapeResult =
  | { kind: "done"; outcome: Exclude<Outcome, { kind: "refused" | "visibility" }> }
  | { kind: "refused"; refusal: Refusal }
  | { kind: "unanswered" }
  | { kind: "confirming" }
  | { kind: "failed"; fault: FrameFaultCode; outcome: Exclude<Outcome, { kind: "refused" }> }
  | { kind: "gone" };

/** The steps the view after a shape is taken by: a pane brought back, a
 * pane minimized, and the team opened. */
export type ShapeSteps = UnhideSteps & MinimizeSteps & Pick<RevealSteps, "open">;

/** The view after an outcome the machine did not refuse: the team opened
 * when its card asked — unless the person has opened a team since; a
 * member on loan standing alone on its grid kept on the stage
 * (`settleLoneLoanOn`), as a show keeps it; the members it brings back
 * shown without the keyboard — the wide tile of Focus, those Undo
 * unhides; the side a divider's release took past its minimum minimized,
 * each member as View ▸ Minimize Agent minimizes it (`minimizeOn`) — by its
 * one rule, the last on its grid kept there — the keyboard of one selected
 * going to the first member left on the grid; the team's maximize ended,
 * so the shape is seen; and the keyboard given to a tile moved by its
 * header (`afterMoveOn`) while its selection is still current. */
export function afterShapeOn(
  steps: ShapeSteps,
  workspaceId: string,
  team: string,
  outcome: Exclude<Outcome, { kind: "refused" }>,
  asker: ShapeAsker,
  /** A rename started on the workspace's team cards since the item was
   * asked. */
  renamed = false,
  selectMovedPane = true,
  intent?: Intent,
): string[] {
  const before = steps.getSnapshot();
  const onTeam = (pane: string) => findPane(before.workspaces, workspaceId, pane)?.team.teamId === team;
  // The team first, as a show opens it: a team keeps its own maximize, and
  // the one it is opened with is ended below; the selection the opening
  // repairs lands on the team then in view. Only from the cards level: a
  // team the person opened while the answer was on its way is the one
  // they are looking at.
  if (asker === "card" && steps.getSnapshot().viewByWs[workspaceId]?.teamOpen === undefined) openFromCardOn(steps, workspaceId, team, renamed);
  // Before anyone comes back beside a loan the grid shows no maximize for:
  // that maximize would spring up, and its end below send the member to
  // the shelf the person never saw it leave.
  settleLoneLoanOn(steps, workspaceId, team);
  // Older hosts omit the lead when Focus keeps the shape. An explicitly
  // requested pane on loan stays visible when its maximize ends.
  if (outcome.kind === "unchanged" && outcome.lead === undefined &&
      intent?.kind === "leadOthers" && intent.selected !== undefined && onTeam(intent.selected)) {
    keepOn(steps, workspaceId, intent.selected);
  }
  const visibility = visibilityOf(outcome);
  const panes = visibility?.panes.filter(onTeam) ?? [];
  for (const pane of panes) {
    if (visibility?.change === "hide") minimizeOn(steps, workspaceId, pane);
    else unhideOn(steps, workspaceId, pane, "leave");
  }
  // Every outcome, unchanged too: each item ends the maximize, so what it
  // made — or kept — is seen.
  endMaximizeOn(steps, workspaceId, team);
  if (selectMovedPane) afterMoveOn(steps, workspaceId, outcome);
  if (outcome.kind !== "visibility") return [];
  const after = steps.getSnapshot().viewByWs[workspaceId];
  return panes.filter((pane) => {
    const reasons = hiddenBy(after, pane);
    if (outcome.change === "show") return reasons.length === 0;
    // Ending a loan may return a member to the shelf for reasons it already had.
    return hiddenBy(before.viewByWs[workspaceId], pane).length === 0 && reasons.includes("minimized");
  });
}

/** `team` opened as its card asked — by a click, or an item of its shape
 * once answered — unless the person started a rename on the workspace's
 * cards since it was asked (`renamed`): the team opened would take its
 * field, and the keyboard, from them. */
export function openFromCardOn(steps: Pick<ShapeSteps, "open">, workspaceId: string, team: string, renamed: boolean): void {
  if (!renamed) steps.open(workspaceId, team);
}

/** Visibility requested by the initial answer, including hosts that report
 * minimized/undone directly. Confirmation replies never plan another write. */
function visibilityOf(outcome: Exclude<Outcome, { kind: "refused" }>): { change: "hide" | "show"; panes: string[] } | null {
  switch (outcome.kind) {
    case "visibility":
      return outcome;
    case "undone":
      return { change: "show", panes: outcome.unhide };
    case "unchanged":
      return outcome.lead === undefined ? null : { change: "show", panes: [outcome.lead] };
    case "applied":
      if (outcome.step.kind === "minimized") return { change: "hide", panes: outcome.step.panes };
      if (outcome.step.kind === "leadOthers") return { change: "show", panes: [outcome.step.lead] };
      return null;
  }
}
