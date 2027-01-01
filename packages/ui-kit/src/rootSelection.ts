import { shortPath } from "./paths";

/**
 * Which root a dock tab shows — the rule the Files, Git and Run tabs share.
 *
 * The tab shows the highlighted pane's directory: "what I am looking at". A
 * pick by hand holds until the highlight CHANGES — clicking the pane that is
 * already highlighted changes nothing. And a root that is no longer offered
 * (its worktree was removed with its team) snaps back to the highlight's
 * directory, or the workspace folder, instead of staying on a path nobody
 * can read any more. A project without a single folder of its own has
 * nothing to fall back on: the tab shows no root until one is picked.
 *
 * Pure: the state is a value, the same object comes back when nothing
 * changed, so a render may reconcile it without a loop.
 */

export interface RootSelection {
  /** The root shown, if there is one. */
  readonly target: string | undefined;
  /** The highlight this selection last followed — a change of it is what
   * moves the target off a hand pick. */
  readonly seenSelected: string | null;
  /** Nobody chose the target: it was all the project had. It ends once the
   * project has more to choose from. */
  readonly fallen?: true;
}

export interface RootSelectionInput {
  selectedPaneId: string | null;
  /** The root of each pane's directory, where the tab offers it. */
  panes: ReadonlyArray<{ id: string; root?: string }>;
  /** The workspace folder — where the tab lands with no highlight to follow. */
  fallback?: string;
  /** Every root the tab offers right now. */
  roots: ReadonlyArray<string>;
}

/** Where the tab starts: the highlight's directory or the workspace folder. */
export function initialRootSelection(input: RootSelectionInput): RootSelection {
  return landed(input);
}

/** The highlight's directory, or else what stands for the whole project. */
function landed(input: RootSelectionInput): RootSelection {
  const followed = highlighted(input);
  return {
    target: followed ?? input.fallback,
    seenSelected: input.selectedPaneId,
    ...(followed === undefined && input.fallback !== undefined && { fallen: true }),
  };
}

/** A pick by hand. */
export function pickRoot({ seenSelected }: RootSelection, target: string): RootSelection {
  return { target, seenSelected };
}

/** The selection after this render's inputs: follow a changed highlight,
 * keep a hand pick otherwise, and leave a vanished root. */
export function followRootSelection(
  state: RootSelection,
  input: RootSelectionInput,
): RootSelection {
  const { selectedPaneId, roots, fallback } = input;
  const followed = selectedPaneId === state.seenSelected ? undefined : highlighted(input);
  if (followed !== undefined) return { target: followed, seenSelected: selectedPaneId };
  const held = state.target !== undefined && roots.includes(state.target)
    && (!state.fallen || state.target === fallback);
  if (!held) {
    const next = landed(input);
    return next.target === state.target && next.seenSelected === state.seenSelected ? state : next;
  }
  return selectedPaneId === state.seenSelected ? state : { ...state, seenSelected: selectedPaneId };
}

function highlighted(input: RootSelectionInput): string | undefined {
  return input.panes.find((pane) => pane.id === input.selectedPaneId)?.root;
}

/** The project's places in the host's order, chosen by id: a folder attached
 * again is another choice. Only a project's single folder is fallen back on. */
export function projectRoots({ places = [], workspace, selectedPaneId }: {
  places?: ReadonlyArray<{ id: string; cwd: string; branch?: string }>;
  workspace: { cwd?: string; panes: ReadonlyArray<{ id: string; cwd?: string }> };
  selectedPaneId: string | null;
}) {
  const at = (cwd: string | undefined) => places.find((place) => place.cwd === cwd)?.id;
  return {
    targets: places.map(({ id, cwd, branch }) => ({
      value: id, cwd, branch, label: cwd === workspace.cwd ? "Workspace folder" : branch ?? shortPath(cwd),
    })),
    input: {
      selectedPaneId,
      panes: workspace.panes.map(({ id, cwd }) => ({ id, root: at(cwd) })),
      fallback: at(workspace.cwd),
      roots: places.map(({ id }) => id),
    },
  };
}
