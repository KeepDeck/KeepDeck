import type { MemberAsker, MemberLanding } from "../../domain/lifecycle";
import { showOn, type PaneSelectionPort, type RevealSteps } from "../paneViewActions";

/** A member just seated, and its landing — null: its draft carries none. */
export interface Newcomer {
  pane: string;
  landing: MemberLanding | null;
}

/** Whether the person asked: a landing written by the person's door, or a
 * command the person called — a dialog, a plugin, the voice. */
export function personAsked(asker: MemberAsker | null | undefined): boolean {
  return asker === "user";
}

/** The newcomer the person sees: the first, in seating order, the person
 * asked for — or none. */
export function shownNewcomer(newcomers: readonly Newcomer[]): string | null {
  return newcomers.find((newcomer) => personAsked(newcomer.landing?.asker))?.pane ?? null;
}

/**
 * What the person sees of newcomers seated on a workspace's team, by who
 * asked for them, step by step over `steps`. The one the person asked for is
 * shown: its workspace on screen, then shown as the person's "show" shows a
 * pane (`showOn`: its team open, in the maximize when one is up on its grid,
 * else in its place) — and selected last, over the selection opening its
 * team settles, so it holds the keyboard once its terminal has an input. A
 * newcomer an agent asked for, or one whose draft was written before
 * landings were, changes nothing of the view: no selection, no workspace,
 * the maximize kept.
 */
export function landOn(steps: RevealSteps & PaneSelectionPort, workspaceId: string, newcomers: readonly Newcomer[]): void {
  const shown = shownNewcomer(newcomers);
  if (shown === null) return;
  steps.selectWorkspace(workspaceId);
  showOn(steps, workspaceId, shown);
  steps.selectPane(workspaceId, shown);
}
