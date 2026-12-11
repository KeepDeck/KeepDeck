import { attachPane, isPaneLaunched, type PaneSink } from "./ptyManager";

/** The session registry as a pane's view reads it: whether the pane's
 * program has spoken yet, and the news of its run — its launch, its exit, a
 * spawn that failed — told to a view attached until the returned detach. */
export interface PaneRun {
  isLaunched(paneId: string): boolean;
  attach(paneId: string, sink: PaneSink): () => void;
}

const run: PaneRun = { isLaunched: isPaneLaunched, attach: attachPane };

/** A pane's run, as the registry tells it. Stable across renders. */
export function usePaneRun(): PaneRun {
  return run;
}

export type { PaneSink };
