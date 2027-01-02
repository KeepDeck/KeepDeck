/**
 * Whether there is a deck to show — the one place the screens that depend on
 * it ask: the welcome screen, where New Project leads, and whether the
 * create form is on screen (which the layering then treats as a modal layer).
 *
 * The welcome screen is the way in when there is no project. Its project
 * form stays on screen while the first creation is being confirmed.
 */
import type { Project } from "../domain/deck";

export interface DeckPresence {
  /** Welcome covers the deck, including an open confirmation. */
  welcome: boolean;
  /** Where New Project (⌘N, the strip's «+») leads: the form over the
   * deck or the form on Welcome while Welcome is on screen. */
  newProject: "form" | "welcome";
  /** The create form is on screen: asked for, and over a deck. */
  formOpen: boolean;
  /** Every project is archived and the stage can show that message. */
  allArchived: boolean;
}

/** The way to a new project, as the strip's «+» and the all-archived stage
 * both name it. */
export const NEW_PROJECT_LABEL = "New project";

/** What the stage says when every project is archived. */
export const ALL_ARCHIVED_WORDS = {
  title: "Every project is archived",
  body: "They are all kept — teams, worktrees, boards and artifacts — and nothing in them runs. Restore one to work in it again.",
  open: "Show archived projects",
  create: NEW_PROJECT_LABEL,
} as const;

export function deckPresence(
  projects: readonly Project[],
  /** The person asked for the create form. */
  creating: boolean,
  confirmingWelcome = false,
): DeckPresence {
  const empty = projects.length === 0;
  const welcome = empty || confirmingWelcome;
  return {
    welcome,
    newProject: welcome ? "welcome" : "form",
    formOpen: creating && !welcome,
    allArchived: !welcome && projects.every((project) => project.archived !== undefined),
  };
}
