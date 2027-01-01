/**
 * Whether there is a deck to show — the one place the screens that depend on
 * it ask: the welcome screen, where New Workspace leads, and whether the
 * create form is on screen (which the layering then treats as a modal layer).
 *
 * The welcome screen is the way in when there is no workspace. Its confirm
 * step stays on screen while the first project is being saved.
 */
import type { Workspace } from "../domain/deck";

export interface DeckPresence {
  /** Welcome covers the deck, including an open confirmation. */
  welcome: boolean;
  /** Where New Workspace (⌘N, the strip's «+») leads: with a workspace, the
   * form over the deck; with none, the welcome screen's folder picker — the
   * screen IS the way in, and a form over it would be a second one. */
  newWorkspace: "form" | "welcome";
  /** The create form is on screen: asked for, and over a deck. */
  formOpen: boolean;
  /** Every workspace is archived and the stage can show that message. */
  allArchived: boolean;
}

/** What the stage says when every workspace is archived. */
export const ALL_ARCHIVED_WORDS = {
  title: "Every workspace is archived",
  body: "They are all kept — teams, worktrees, boards and artifacts — and nothing in them runs. Restore one to work in it again.",
  open: "Show archived workspaces",
  create: "New workspace",
} as const;

export function deckPresence(
  workspaces: readonly Workspace[],
  /** The person asked for the create form. */
  creating: boolean,
  confirmingWelcome = false,
): DeckPresence {
  const empty = workspaces.length === 0;
  const welcome = empty || confirmingWelcome;
  return {
    welcome,
    newWorkspace: empty ? "welcome" : "form",
    formOpen: creating && !welcome,
    allArchived: !welcome && workspaces.every((ws) => ws.archived !== undefined),
  };
}
