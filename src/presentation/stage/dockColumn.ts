/**
 * Whether the dock stands, and how.
 *
 * The dock is drawn for a workspace while it is open there and holds tabs to
 * show; it stands as the settings pick it: docked, a column beside the
 * stage that takes its width, or floating over the stage, taking none. The
 * app draws the dock by `dockShown`, and whoever asks whether the column
 * stands in a workspace — the active one or any other — asks `dockColumn`:
 * one condition, so what is asked of a workspace is what the app draws
 * there. Its facts are read once too (`dockFactsOf`), from the same
 * sources, so whoever asks reads them as the app does.
 */
import { DEFAULT_SETTINGS, type DockMode, type Settings } from "../../domain/settings";
import type { WorkspaceView } from "../../domain/deck";

/** A workspace's dock as the app knows it: whether it is open there, how
 * many tabs it holds, and the geometry the settings pick. */
export interface DockFacts {
  open: boolean;
  tabs: number;
  mode: DockMode;
}

/** A workspace's dock facts, read as the app reads them: open as the
 * workspace's `view` says — closed without one — holding the `tabs` the
 * plugins contribute, in the mode the `settings` pick, or the default one
 * before they are read. */
export function dockFactsOf(view: WorkspaceView | undefined, tabs: number, settings: Settings | null): DockFacts {
  return { open: view?.dock ?? false, tabs, mode: settings?.dockMode ?? DEFAULT_SETTINGS.dockMode };
}

/** How the dock stands in a workspace: as its mode says, or not at all. */
export function dockShown({ open, tabs, mode }: DockFacts): DockMode | null {
  return open && tabs > 0 ? mode : null;
}

/** Whether the docked dock's column stands beside the stage. */
export function dockColumn(facts: DockFacts): boolean {
  return dockShown(facts) === "docked";
}
