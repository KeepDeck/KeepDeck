import { useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { ViewInstance, VisibleView } from "@keepdeck/plugin-api";
import type { FilesPorts } from "../runtime";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { RefreshIcon } from "@keepdeck/ui-kit/icons";
import { useWarmHighlighter } from "@keepdeck/code-kit";
import { createFileTree, type FileTree } from "../fileTree";
import { requestOpen } from "../openRequests";
import { loadedFiles, visibleRows, type TreeNode } from "../domain/tree";
import { navigate, type ArrowKey } from "../domain/navigate";
import { rowsPerPage } from "../presentation/treeLayout";
import { TreeView } from "./TreeView";

export function createFilesView(initial: VisibleView, ctx: FilesPorts, onOpenPreview?: () => void): ViewInstance {
  const tree = createFileTree(initial, ctx);
  const { id, instance } = initial.workspace;
  const open = (path: string, root: string, onClose: () => void) => {
    const scope = ctx.services.fs.previewScope?.(path, { id, instance });
    if (scope === null || (scope && !scope.current())) return;
    onOpenPreview?.();
    requestOpen({ path, root, scope, onClose });
  };
  return {
    Component: function FilesView() {
      const snapshot = useSyncExternalStore(tree.subscribe, tree.getSnapshot, tree.getSnapshot);
      return snapshot && (
        <FilesTab key={snapshot.state.rootPath} model={tree} snapshot={snapshot} open={open} />
      );
    },
    update: tree.update,
    dispose: tree.dispose,
  };
}

function FilesTab({ model, snapshot, open }: {
  model: FileTree;
  snapshot: NonNullable<ReturnType<FileTree["getSnapshot"]>>;
  open(path: string, root: string, onClose: () => void): void;
}) {
  const { state, targets, cursor, goTo, interactive } = snapshot;
  const target = state.rootPath;
  const { toggle, refresh, select: setCursor, pick: setTarget } = model;
  const treeRef = useRef<HTMLDivElement>(null);
  // A transfer can mount a new renderer while the model stays visible.
  const [origin] = useState(() => ({ goTo, place: model.currentPlace() }));
  useWarmHighlighter(loadedFiles(state));
  const rows = visibleRows(state);
  const focusTree = () => {
    const current = model.getSnapshot();
    if (current?.interactive && current.state.rootPath === target) treeRef.current?.focus();
  };
  // The host can still be processing the overlay close. Only the same
  // mounted renderer may take focus when it becomes interactive again.
  const refocus = useRef(false);
  useLayoutEffect(() => {
    if (!interactive || !refocus.current) return;
    refocus.current = false;
    const doc = treeRef.current?.ownerDocument;
    if (doc && (!doc.activeElement || doc.activeElement === doc.body)) treeRef.current?.focus();
  }, [interactive]);
  const afterPreview = () => {
    if (model.getSnapshot()?.interactive) focusTree();
    else refocus.current = true;
  };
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
    open(node.path, target, afterPreview);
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
    <div className="files" inert={!interactive}>
      <div className="files__bar">
        <Dropdown
          className="files__root"
          options={targets}
          value={snapshot.target ?? ""}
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
            {!target ? (
              <span className="files__empty-sub">{targets.length ? "Choose a folder to see its files." : "Start a team to see the files it works on."}</span>
            ) : state.nodes[target]?.error ? (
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
            onPlace={model.onPlace}
            goTo={origin.goTo === goTo ? origin.place : goTo}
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
