import { findPane, type DeckState } from "../../domain/deck";
import type { MemberAsker, MemberLanding } from "../../domain/lifecycle";
import { inFrontOn, showOn, type PaneSelectionPort, type RevealSteps } from "../paneViewActions";
import { endMaximizeOn, maximizedOn, settleLoneLoanOn } from "./unhide";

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
function shownNewcomer(newcomers: readonly Newcomer[]): string | null {
  return newcomers.find((newcomer) => personAsked(newcomer.landing?.asker))?.pane ?? null;
}

/** A maximize the stage did not show on the newcomers' grid before they were
 * seated — a key left there while the grid showed one member, masked —
 * taken off, whoever asked for them: on the grid they make it would show,
 * hiding a newcomer behind a maximize the person never saw, or taking the
 * person's into one. A member on loan to it, alone on the grid then, is
 * kept on the stage (`settleLoneLoanOn`), not sent back to the shelf: the
 * person saw it as a plain tile, and the newcomers stand beside it.
 * `before`: the deck as it stood before they were. */
function dropMasked(steps: RevealSteps & PaneSelectionPort, workspaceId: string, before: DeckState, newcomers: readonly Newcomer[]): void {
  const first = newcomers[0];
  const team = first && findPane(steps.getSnapshot().workspaces, workspaceId, first.pane)?.team.teamId;
  if (!team || maximizedOn(before, workspaceId, team) !== null) return;
  // Read off the deck before them: beside them, the member on loan no
  // longer stands alone.
  settleLoneLoanOn(steps, workspaceId, team, before);
  endMaximizeOn(steps, workspaceId, team);
}

/**
 * What the person sees of newcomers seated on a workspace's team, by who
 * asked for them, step by step over `steps` — `before`, the deck as it stood
 * before they were seated: a maximize is the one the stage showed then
 * (`dropMasked`). The one the person asked for is put in front of the
 * person as the person's "show" puts a pane (`inFrontOn` with `showOn`): its
 * workspace on screen, its team open, in the maximize when one is up on its
 * grid, else in its place — and selected last, so it holds the keyboard once
 * its terminal has an input. A newcomer an agent asked for, or one whose
 * draft was written before landings were, changes nothing of the view: no
 * selection, no workspace, the maximize kept.
 */
export function landOn(steps: RevealSteps & PaneSelectionPort, workspaceId: string, before: DeckState, newcomers: readonly Newcomer[]): void {
  dropMasked(steps, workspaceId, before, newcomers);
  const shown = shownNewcomer(newcomers);
  if (shown === null) return;
  inFrontOn(steps, workspaceId, shown, showOn);
}
