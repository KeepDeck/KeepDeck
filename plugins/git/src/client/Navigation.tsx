import { useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { GitReference, GitRemote, GitResult, GitWorktree, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { CheckIcon, DisclosureChevron, GitBranchIcon, noAutoCorrect, PlusIcon } from "@keepdeck/ui-kit";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { branchCheckout, type BranchTarget } from "./objectMenu";
import {
  canOpenWorktree, directories, navigationRows, remoteEntry, type Entry, type Group, type NavigationItem, type NavigationRow, type ReferenceGroups,
} from "./navigationModel";
import "./navigation.css";

interface AddControl {
  expanded: boolean;
  disabled: boolean;
  toggle(): void;
}

interface Props {
  workspace: WorkspaceSnapshot;
  teamId?: string;
  referenceGroups: ReferenceGroups;
  initialFolded?: ReadonlySet<Group>;
  onFold(folded: ReadonlySet<Group>): void;
  onTarget(teamId?: string): void;
  onReference(ref: GitReference): void;
  onCheckout?(target: BranchTarget): void;
  onMenu(point: { x: number; y: number }, item: NavigationItem): void;
  addBranch?: AddControl;
  addRemote?: AddControl;
  addWorktree?: AddControl;
  addTag?: AddControl;
  remotes?: {
    list?: GitResult<GitRemote[]>;
    visible(show: boolean): void;
    edit(remote: GitRemote): void;
  };
  worktrees?: {
    list?: GitResult<GitWorktree[]>;
    visible(show: boolean): void;
    cwd?: string;
    open(tree: GitWorktree): void;
  };
  covered?: boolean;
  dismissForm?(): void;
}

const height = 26;
const keyOf = (row: NavigationRow) => row.key;
const byKey = { focusVisible: true, preventScroll: true };

function Add({ control, type }: { control: AddControl; type: "branch" | "remote" | "worktree" | "tag" }) {
  const label = { tag: "Create tag", branch: "Create branch", remote: "Add remote", worktree: "Create worktree" }[type];
  return <button type="button" className="kdg-nav-add" data-create={type} aria-label={label} title={label}
    aria-expanded={control.expanded} disabled={control.disabled} onClick={control.toggle}><PlusIcon /></button>;
}

export function Navigation({ workspace, teamId, referenceGroups, initialFolded, onFold, onTarget, onReference, onCheckout, onMenu,
  addBranch, addRemote, addWorktree, addTag, remotes, worktrees, covered, dismissForm }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const [filter, setFilter] = useState("");
  // The workspace preference can arrive after mount. A filter has its
  // own temporary folds and leaves the workspace choice untouched.
  const [localFolds, setFolded] = useState(() => new Set<Group>());
  const folded = filter ? localFolds : initialFolded ?? localFolds;
  const [top, setTop] = useState<string | null>(null);
  const [selected, setSelected] = useState<string>();
  const [focus, setFocus] = useState<{ key: string; how: typeof byKey } | null>(null);
  const canAdd = !!addBranch;
  const canTag = !!addTag;
  const showRemotes = !!remotes;
  // A folded group still needs its address matches to render the filtered heading.
  const needRemotes = showRemotes && (!folded.has("remotes") || !!filter.trim());
  const remoteVisible = remotes?.visible;
  useLayoutEffect(() => {
    remoteVisible?.(needRemotes);
    return () => remoteVisible?.(false);
  }, [remoteVisible, needRemotes]);
  const list = needRemotes ? remotes?.list : undefined;
  const incomplete = needRemotes && !list?.ok;
  const showTrees = !!worktrees && !folded.has("directories");
  const visible = worktrees?.visible;
  useLayoutEffect(() => {
    visible?.(showTrees);
    return () => visible?.(false);
  }, [visible, showTrees]);
  const trees = showTrees ? worktrees?.list : undefined;
  const rows = useMemo(() => navigationRows({
    directories: directories(workspace, teamId, trees?.ok ? trees.value : undefined), ...referenceGroups,
    remotes: list?.ok ? list.value.map(remoteEntry) : [],
  }, filter, folded, canAdd, showRemotes, canTag), [workspace, teamId, referenceGroups, filter, folded, canAdd, showRemotes, canTag, list, trees]);

  function search(text: string) {
    setFilter(text);
    setFolded(new Set());
    setSelected(undefined);
  }

  function toggle(group: Group) {
    const next = new Set(folded);
    if (next.has(group)) next.delete(group);
    else next.add(group);
    setFolded(next);
    if (!filter) onFold(next);
  }

  function activate({ item, key, current }: Entry, doubleClick = false) {
    setSelected(key);
    if ("oid" in item) {
      const checkout = doubleClick && onCheckout && branchCheckout(item, referenceGroups.tracking, current);
      if (checkout && !checkout.active) onCheckout?.(checkout.target);
      else if (item.commit) onReference(item);
    } else if ("remote" in item) {
      if (item.remote.url !== null) remotes?.edit(item.remote);
    } else if (item.standalone) {
      if (canOpenWorktree(item.worktree, worktrees?.cwd)) worktrees?.open(item.worktree);
    } else onTarget(item.teamId);
  }

  function select(button: HTMLButtonElement, row: Entry) {
    dismissForm?.();
    // WebKit can leave the keyboard in the filter after a button click.
    button.focus({ preventScroll: true });
    setSelected(row.key);
  }

  function move(row: NavigationRow) {
    dismissForm?.();
    if ("item" in row) setSelected(row.key);
    setFocus({ key: row.key, how: byKey });
  }

  function keyDown(event: KeyboardEvent<HTMLButtonElement>, row: NavigationRow, index: number) {
    if (event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      if (!("item" in row)) return;
      const rect = event.currentTarget.getBoundingClientRect();
      event.preventDefault();
      event.stopPropagation();
      setSelected(row.key);
      onMenu({ x: rect.left + 12, y: rect.bottom }, row.item);
      return;
    }
    if (event.shiftKey) return;
    let next: number | undefined;
    switch (event.key) {
      case "Enter":
        if (!event.repeat) {
          if ("item" in row) activate(row);
          else toggle(row.group);
        }
        break;
      case "ArrowUp": next = index - 1; break;
      case "ArrowDown": next = index + 1; break;
      case "Home": next = 0; break;
      case "End": next = rows.length - 1; break;
      case "PageUp":
      case "PageDown": {
        const viewport = event.currentTarget.closest(".kdg-nav-list")?.clientHeight ?? height;
        const step = Math.max(1, Math.floor(viewport / height));
        next = index + (event.key === "PageUp" ? -step : step);
        break;
      }
      case "ArrowLeft":
        if ("item" in row) move(rows.find(candidate => candidate.key === row.group) ?? row);
        else if (row.expanded) toggle(row.group);
        break;
      case "ArrowRight":
        if ("expanded" in row) {
          if (row.expanded) next = index + 1;
          else toggle(row.group);
        }
        break;
      default: return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (next !== undefined) move(rows[Math.max(0, Math.min(next, rows.length - 1))]);
  }

  return (
    <nav className="kdg-navigation" inert={covered} aria-label="Git navigation" onKeyDown={event => {
      if (event.key !== "Escape" || !filter || dismissForm || event.nativeEvent.isComposing) return;
      event.stopPropagation();
      event.preventDefault();
      search("");
      input.current?.focus();
    }}>
      <div className="kdg-nav-filter">
        <input ref={input} {...noAutoCorrect} type="search" aria-label="Filter branches and directories"
          placeholder="Filter branches and directories" value={filter}
          onChange={event => search(event.currentTarget.value)}
          onKeyDown={event => {
            if (event.nativeEvent.isComposing || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
            if (event.key !== "ArrowDown" && event.key !== "Enter") return;
            const first = rows.find(row => "item" in row);
            if (!first || !("item" in first)) return;
            event.preventDefault();
            event.stopPropagation();
            if (event.key === "ArrowDown") move(first);
            else if (!event.repeat) activate(first);
          }} />
      </div>
      {showTrees && trees && !trees.ok && <p className="kdg-nav-empty" role="status">
        Couldn’t read worktrees. Refresh to retry.
      </p>}
      {incomplete && <p className="kdg-nav-empty" role="status">
        {list ? "Couldn’t read remotes. Choose Refresh Git to retry." : "Reading remotes…"}
      </p>}
      {rows.length ? (
        // A filter mounts a fresh list. Within it only a manual toggle
        // replaces the folded set, so incoming refs never start a fold.
        <VirtualList key={filter} easeKey={folded} items={rows} itemKey={keyOf} estimate={height}
          className="kdg-nav-list" ariaLabel="Directories and references"
          spacer={{ as: "ul", className: "kdg-nav-rows" }} item={{ as: "li" }}
          onPlace={({ key }) => setTop(key)} focusItem={focus} onItemFocused={() => setFocus(null)}
          render={(row, index) => "expanded" in row ? (
            <div className="kdg-nav-heading">
              <button type="button" className="kdg-nav-group" aria-expanded={row.expanded} tabIndex={row.key === top ? 0 : -1}
                onClick={() => toggle(row.group)} onKeyDown={event => keyDown(event, row, index)}>
                <DisclosureChevron open={row.expanded} />
                <span>{row.label}</span>
                <span className="kdg-nav-count">{row.count}</span>
              </button>
              {row.group === "directories" && addWorktree && <Add control={addWorktree} type="worktree" />}
              {row.group === "tags" && addTag && <Add control={addTag} type="tag" />}
              {row.group === "branches" && addBranch && <Add control={addBranch} type="branch" />}
              {row.group === "remotes" && addRemote && <Add control={addRemote} type="remote" />}
            </div>
          ) : (
            <button type="button" className="kdg-nav-item" title={row.title} aria-label={row.label}
              aria-description={"oid" in row.item && !row.item.commit ? row.detail : undefined}
              aria-pressed={selected === row.key} aria-current={row.current || undefined}
              tabIndex={row.key === top ? 0 : -1}
              onClick={event => select(event.currentTarget, row)} onDoubleClick={() => activate(row, true)}
              onKeyDown={event => keyDown(event, row, index)}
              onContextMenu={event => {
                event.preventDefault();
                event.stopPropagation();
                select(event.currentTarget, row);
                onMenu({ x: event.clientX, y: event.clientY }, row.item);
              }}>
              {row.current && <CheckIcon />}
              {row.group === "branches" && !row.current && <GitBranchIcon />}
              {"remote" in row.item && <small>Remote</small>}
              <span className="kdg-nav-label">{row.label}</span>
              {row.detail && <span className="kdg-nav-detail">{row.detail}</span>}
            </button>
          )} />
      ) : !incomplete && <p className="kdg-nav-empty" role="status">No matches</p>}
    </nav>
  );
}
