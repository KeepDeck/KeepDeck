import { useEffect, useRef, useState } from "react";
import type { DockTabProps } from "@keepdeck/plugin-api";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { RefreshIcon } from "@keepdeck/ui-kit/icons";
import { shortPath } from "@keepdeck/ui-kit/paths";
import { useRootSelection } from "@keepdeck/ui-kit/useRootSelection";
import { useWarmHighlighter } from "@keepdeck/code-kit";
import { useFileTree } from "./useFileTree";
import { requestOpen } from "../openRequests";
import { loadedFiles, visibleRows, type TreeNode } from "../domain/tree";
import { navigate, type ArrowKey } from "../domain/navigate";
import { rowsPerPage } from "../presentation/treeLayout";
import { TreeView } from "./TreeView";

/**
 * The Files tab: a lazy tree of the chosen root — the NAVIGATOR half; the
 * peek itself lives in the resident `FilesOverlay` (a 340px rail can't read
 * code, and the viewer must outlive the dock), reached through the shared
 * open-request bus. The root is a pane's worktree or the workspace folder,
 * defaulting to the highlighted pane's worktree — "browse what I'm looking
 * at" — and following the highlight like the Run tab's target; a manual pick
 * holds until the next pane click. Everything reads through the fs
 * capability's scope, so only the workspace and its worktrees are reachable.
 *
 * `cursor` is the keyboard-focused row; arrows move it (and expand/collapse).
 * Enter or a DOUBLE click asks the overlay to open the focused file — a
 * single click only selects the row (aim, drag, keyboard handoff); the tree
 * keeps its cursor and scroll through the whole round trip.
 */
export function FilesTab({ workspace, selectedPaneId, onOpenPreview }: DockTabProps) {
  // Distinct roots: each pane worktree once, the workspace folder last (a
  // pane attached to the main repo can't duplicate it).
  const targets = [
    ...[
      ...new Map(
        workspace.panes
          .flatMap((pane) =>
            pane.cwd && pane.cwd !== workspace.cwd ? [[pane.cwd, pane.branch ?? shortPath(pane.cwd)] as const] : [],
          ),
      ).entries(),
    ].map(([value, label]) => ({ value, label })),
    { value: workspace.cwd, label: "Workspace folder" },
  ];
  // Follows the highlighted pane, holds a hand pick, leaves a vanished root
  // — the one rule the dock tabs share.
  const [target, setTarget] = useRootSelection({
    selectedPaneId,
    panes: workspace.panes,
    fallback: workspace.cwd,
    roots: targets.map((option) => option.value),
  });

  const { state, toggle, refresh } = useFileTree(target);
  // The viewer opens what the tree shows: its languages compile ahead.
  useWarmHighlighter(loadedFiles(state));
  const [cursor, setCursor] = useState<string | null>(null);
  const treeRef = useRef<HTMLDivElement>(null);

  // A new root starts fresh — drop the keyboard cursor. Guarded by the
  // PREVIOUS target, not "every invocation": StrictMode runs mount effects
  // twice, and a reset must never fire for a mere re-invocation.
  const prevTargetRef = useRef(target);
  useEffect(() => {
    if (prevTargetRef.current === target) return;
    prevTargetRef.current = target;
    setCursor(null);
  }, [target]);

  const rows = visibleRows(state);

  const focusTree = () => treeRef.current?.focus();
  const openDir = (path: string) => {
    setCursor(path);
    focusTree();
    toggle(path);
  };
  // Single click: take the cursor (and keyboard focus) without opening — the
  // peek covers the window, too disruptive for a mere aim-or-drag click.
  const focusFile = (node: TreeNode) => {
    setCursor(node.path);
    focusTree();
  };
  // Opening goes over the request bus to the resident FilesOverlay — the
  // same viewer terminal links use. A tree-originated open wants its focus
  // back here when the peek closes.
  const openFile = (node: TreeNode) => {
    setCursor(node.path);
    focusTree();
    onOpenPreview?.();
    requestOpen({ path: node.path, root: target, onClose: focusTree });
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    // Enter / Space activate the focused row: open a file, toggle a directory.
    if (event.key === "Enter" || event.key === " ") {
      const node = cursor ? state.nodes[cursor] : null;
      if (!node) return;
      event.preventDefault();
      if (node.kind === "dir") toggle(node.path);
      else openFile(node);
      return;
    }
    const key = ARROW_KEYS[event.key];
    if (!key) return;
    event.preventDefault();
    // A page is the rows the scrolling box shows.
    const box = treeRef.current?.querySelector<HTMLElement>(".files__scroll");
    const action = navigate(state, cursor, key, rowsPerPage(box?.clientHeight ?? 0));
    if (action.expand) toggle(action.expand);
    if (action.collapse) toggle(action.collapse);
    if (action.cursor !== cursor) setCursor(action.cursor);
  };

  return (
    <div className="files">
      <div className="files__bar">
        <Dropdown
          className="files__root"
          options={targets}
          value={target}
          onChange={setTarget}
          ariaLabel="File tree root"
        />
        <button
          type="button"
          className="files__refresh"
          onClick={refresh}
          title="Reload from disk"
          aria-label="Reload the file tree from disk"
        >
          <RefreshIcon />
        </button>
      </div>

      <div
        className="files__tree"
        ref={treeRef}
        role="tree"
        aria-label="Project files"
        tabIndex={0}
        onKeyDown={handleKeyDown}
      >
        {rows.length === 0 ? (
          <div className="files__empty">
            {state.nodes[target]?.error ? (
              <span className="files__empty-sub">
                {state.nodes[target].error}
              </span>
            ) : state.nodes[target]?.loaded ? (
              <span className="files__empty-sub">This folder is empty.</span>
            ) : (
              <span className="files__empty-sub">Loading…</span>
            )}
          </div>
        ) : (
          <TreeView
            rows={rows}
            cursorPath={cursor}
            onToggle={openDir}
            onSelect={focusFile}
            onOpen={openFile}
          />
        )}
      </div>

    </div>
  );
}

/** Keys the tree consumes, mapped to the pure navigator's vocabulary. The
 * tree holds the focus, not the box that scrolls, so the page keys are the
 * tree's to answer: they move the cursor, and the list follows it. */
const ARROW_KEYS: Record<string, ArrowKey | undefined> = {
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
  Home: "home",
  End: "end",
  PageUp: "pageUp",
  PageDown: "pageDown",
};
