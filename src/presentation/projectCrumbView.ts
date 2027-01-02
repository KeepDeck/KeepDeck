/**
 * The bar's first crumb: the project on screen, and the one menu that
 * acts on it — decided apart from the crumb that draws it. The controller
 * composes a `ProjectCrumbView` from the strip's `ActiveProject` and
 * the callbacks that own each act; the crumb maps it.
 */

import type { ProjectPlace } from "../domain/deck";
import type { TeamShape } from "../ipc/generated/arrangement/TeamShape";
import { SHAPE_WORDS } from "./arrangementWords";

/** The project on screen, as the bar's crumb names it and its menu acts
 * on it. */
export interface ActiveProject {
  id: string;
  name: string;
  /** Where the menu can move it — the keyboard's way to do what a held
   * mark's drag does — or null at that end of the column. */
  moveUp: ProjectPlace | null;
  moveDown: ProjectPlace | null;
}

/** The crumb as the controller composes it and the bar passes it through. */
export interface ProjectCrumbView {
  view: ActiveProject;
  /** Empty = back to the auto name, which the domain rename implements. */
  onRename(name: string, from: string): void;
  /** Move the project to `place` in the strip's column. */
  onMove(place: ProjectPlace): void;
  /** Ask to put the project away — the confirm comes first. */
  onArchive(): void;
  /** Open the Projects window on this project's page. */
  onSettings(): void;
  onClose(): void;
  /** A rename was asked for from elsewhere — a mark's menu — and the crumb,
   * where the name is, starts its field and says it has. */
  renameAsked: boolean;
  onRenameAsked(): void;
  /** Back up to the team cards — the name is then a link — or null at the
   * cards already. */
  onUp: (() => void) | null;
}

/** The bar's crumb for the active project, and its menu. */
export const PROJECT_WORDS = {
  menu: (name: string) => `Project ${name} actions`,
  rename: "Rename",
  renameFailed: "Could not rename the project",
  moveUp: "Move up",
  moveDown: "Move down",
  archive: "Archive",
  settings: "Project settings",
  close: "Close project",
  /** A mark's right-click menu, named for its project. */
  markMenu: (name: string) => `Project ${name}`,
  renameField: "Project name",
  /** The name as a way back from a team to the project's team cards. */
  up: (name: string) => `Back to the teams of ${name}`,
} as const;

/** One line of a project's menu, described — the surface performs it. A
 * move carries where it goes, or null when that end of the column is
 * already reached and the line is refused. `separatorBefore` starts a new
 * group of acts. */
export type ProjectMenuItem = { id: string; label: string; disabled: boolean; separatorBefore: boolean } & (
  | { kind: "rename" }
  | { kind: "move"; place: ProjectPlace | null }
  | { kind: "settings" }
  | { kind: "archive" }
  | { kind: "close" }
);

/** Where a project's menu is opened: its mark's right-click, or the
 * crumb's ⋯ — the same acts either way, arranged for where they are. */
export type ProjectMenuSurface = "mark" | "crumb";

/** The group each surface leads with: a mark is a thing to put away or
 * keep, the crumb the project in front of the person, to name and place. */
const ORDER: Record<ProjectMenuSurface, readonly (readonly ProjectMenuItem["kind"][])[]> = {
  mark: [["settings", "archive"], ["rename", "move"], ["close"]],
  crumb: [["rename", "move"], ["settings", "archive"], ["close"]],
};

/** A project's menu — ONE set of lines, the same refusals, in the order
 * its surface offers them. */
export function projectMenuView(
  target: Pick<ActiveProject, "moveUp" | "moveDown">,
  surface: ProjectMenuSurface,
): ProjectMenuItem[] {
  const lines: Record<ProjectMenuItem["kind"], ProjectMenuItem[]> = {
    rename: [{ id: "rename", kind: "rename", label: PROJECT_WORDS.rename, disabled: false, separatorBefore: false }],
    move: [
      {
        id: "up",
        kind: "move",
        label: PROJECT_WORDS.moveUp,
        place: target.moveUp,
        disabled: target.moveUp === null,
        separatorBefore: false,
      },
      {
        id: "down",
        kind: "move",
        label: PROJECT_WORDS.moveDown,
        place: target.moveDown,
        disabled: target.moveDown === null,
        separatorBefore: false,
      },
    ],
    settings: [{ id: "settings", kind: "settings", label: PROJECT_WORDS.settings, disabled: false, separatorBefore: false }],
    archive: [{ id: "archive", kind: "archive", label: PROJECT_WORDS.archive, disabled: false, separatorBefore: false }],
    close: [{ id: "close", kind: "close", label: PROJECT_WORDS.close, disabled: false, separatorBefore: false }],
  };
  return ORDER[surface].flatMap((group, g) =>
    group.flatMap((kind) => lines[kind]).map((line, i) => ({ ...line, separatorBefore: g > 0 && i === 0 })),
  );
}

/** The mark a team's crumb wears beside its name while the person's own
 * layout stands: the glyph, and the tip that says it. */
export interface LayoutMark {
  glyph: string;
  tip: string;
}

/** The custom-layout mark of a team whose shape is `shape` — its own layout
 * — or null for the even grid, or a shape not heard yet. */
export function layoutMark(shape: TeamShape | null): LayoutMark | null {
  return shape?.custom ? { glyph: SHAPE_WORDS.mark.glyph, tip: SHAPE_WORDS.mark.tip } : null;
}
