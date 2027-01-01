import { Fragment, useContext, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { GitReference, GitRemote, GitResult, GitWorktree, ProjectPlace, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { Button, CheckIcon, ChevronDownIcon, ChevronUpIcon, DisclosureChevron, GitBranchIcon, noAutoCorrect, PlusIcon } from "@keepdeck/ui-kit";
import { VirtualList } from "@keepdeck/ui-kit/VirtualList";
import { branchCheckout, type BranchTarget } from "./objectMenu";
import { rowHeight as height, type GroupHeights } from "./groupHeights";
import { useGroupResize } from "./useGroupResize";
import { ProjectWorktrees, ProjectWorktreesContext } from "./ProjectWorktrees";
import { readTagOrder, sortedTags, type TagOrder } from "./tagOrder";
import {
  canOpenWorktree, directories, navigationRows, pageGroup, projectDirectories, remoteEntry, type Entry, type Group, type NavigationItem, type NavigationRow, type ReferenceGroups,
} from "./navigationModel";
import "./navigation.css";

interface AddControl {
  expanded: boolean;
  disabled: boolean;
  toggle(): void;
}

interface Props {
  workspace: WorkspaceSnapshot;
  /** The project's folders, each to be opened as the person's own choice. */
  folders?: readonly ProjectPlace[];
  scope?: string;
  teamId?: string;
  selectedPath?: string;
  openProjectWorktree?(id: string, click: MouseEvent): void;
  referenceGroups: ReferenceGroups;
  initialFolded?: ReadonlySet<Group>;
  groupHeights?: GroupHeights;
  tagOrder?: TagOrder;
  onTagOrder?(order: TagOrder): void;
  onGroupHeights?(heights: GroupHeights): void;
  onFold(folded: ReadonlySet<Group>): void;
  onTarget(teamId?: string): void;
  onFolder?(folder: ProjectPlace): void;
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

const defaults: GroupHeights = {};
const keyOf = (row: Entry) => row.key;
const byKey = { focusVisible: true, preventScroll: true };

function Add({ control, type }: { control: AddControl; type: "branch" | "remote" | "worktree" | "tag" }) {
  const label = { tag: "Create tag", branch: "Create branch", remote: "Add remote", worktree: "Create worktree" }[type];
  return <button type="button" className="kdg-nav-add" data-create={type} aria-label={label} title={label}
    aria-expanded={control.expanded} disabled={control.disabled} onClick={control.toggle}><PlusIcon /></button>;
}

// Retain the last visible rows for layout only. Closing a group or changing
// checkout discards the old display, even if a previous read is still pending.
function useDisplayRows<T>(scope: string | undefined, list?: GitResult<T[]>) {
  const [shown, setShown] = useState<{ scope: string; rows: T[] }>();
  const rows = list?.ok ? list.value : undefined;
  useLayoutEffect(() => {
    if (scope && rows) setShown({ scope, rows });
    else setShown(previous => previous?.scope === scope ? previous : undefined);
  }, [scope, rows]);
  return rows ?? (shown && shown.scope === scope ? shown.rows : undefined);
}

export function Navigation({ workspace, folders, scope, teamId, selectedPath, openProjectWorktree, referenceGroups, initialFolded, groupHeights = defaults, onGroupHeights,
  tagOrder = readTagOrder(), onTagOrder, onFold, onTarget, onFolder, onReference, onCheckout, onMenu,
  addBranch, addRemote, addWorktree, addTag, remotes, worktrees, covered, dismissForm }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const [filter, setFilter] = useState("");
  // The workspace preference can arrive after mount. A filter has its
  // own temporary folds and leaves the workspace choice untouched.
  const [localFolds, setFolded] = useState(() => new Set<Group>());
  const folded = filter ? localFolds : initialFolded ?? localFolds;
  const [selected, setSelected] = useState<string>();
  const [focus, setFocus] = useState<{ group: Group; key: string; how: typeof byKey } | null>(null);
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
  const remoteRows = useDisplayRows(needRemotes ? scope : undefined, list);
  const treeRows = useDisplayRows(showTrees ? scope : undefined, trees);
  const project = useContext(ProjectWorktreesContext);
  const projectRows = useMemo(() => projectDirectories(project?.ok ? project.value : undefined, workspace, filter, folders), [project, workspace, filter, folders]);
  const projectCount = projectRows.repositories.reduce((total, repo) => total + repo.worktrees.length, 0);
  const tags = useMemo(() => sortedTags(referenceGroups.tags, tagOrder), [referenceGroups.tags, tagOrder]);
  const newestFirst = tagOrder === "newest";
  const { rows, headings } = useMemo(() => navigationRows({
    directories: directories(workspace, teamId, treeRows, projectRows.attached, selectedPath, folders), ...referenceGroups, tags,
    remotes: remoteRows?.map(remoteEntry) ?? [],
  }, filter, folded, canAdd, showRemotes, canTag, projectCount),
  [workspace, folders, teamId, selectedPath, referenceGroups, tags, filter, folded, canAdd, showRemotes, canTag, remoteRows, treeRows, projectRows, projectCount]);
  const resize = useGroupResize(headings, groupHeights, onGroupHeights,
    JSON.stringify([workspace.id, workspace.instance, scope, filter]), !!filter);

  function available(item: NavigationItem): NavigationItem | undefined {
    if ("remote" in item) return list?.ok ? item : undefined;
    if ("worktree" in item && !trees?.ok) return item.standalone ? undefined : { teamId: item.teamId, folder: item.folder };
    return item;
  }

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

  function activate({ item: displayed, key, current }: Entry, doubleClick = false) {
    const item = available(displayed);
    if (!item) return;
    setSelected(key);
    if ("oid" in item) {
      const checkout = doubleClick && !current && onCheckout && branchCheckout(item, referenceGroups.tracking, current);
      if (checkout && !checkout.active) onCheckout?.(checkout.target);
      else if (item.commit) onReference(item);
    } else if ("remote" in item) {
      if (item.remote.url !== null) remotes?.edit(item.remote);
    } else if (item.standalone) {
      if (canOpenWorktree(item.worktree, worktrees?.cwd)) worktrees?.open(item.worktree);
    } else if (item.folder) onFolder?.(item.folder);
    else onTarget(item.teamId);
  }

  function select(button: HTMLButtonElement, row: Entry) {
    if (!available(row.item)) return;
    dismissForm?.();
    // WebKit can leave the keyboard in the filter after a button click.
    button.focus({ preventScroll: true });
    setSelected(row.key);
  }

  function move(row: NavigationRow) {
    dismissForm?.();
    if ("expanded" in row) {
      setFocus(null);
      resize.box.current?.querySelector<HTMLButtonElement>('[data-nav-heading="' + row.group + '"]')?.focus();
    } else {
      setSelected(row.key);
      const box = resize.box.current;
      if (box && box.scrollHeight > box.clientHeight) {
        box.querySelector('[data-nav-area="' + row.group + '"]')?.scrollIntoView({ block: "nearest" });
      }
      setFocus({ key: row.key, group: row.group, how: byKey });
    }
  }

  function keyDown(event: KeyboardEvent<HTMLButtonElement>, row: NavigationRow, index: number) {
    if (event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      if (!("item" in row)) return;
      const rect = event.currentTarget.getBoundingClientRect();
      event.preventDefault();
      event.stopPropagation();
      const item = available(row.item);
      if (!item) return;
      setSelected(row.key);
      onMenu({ x: rect.left + 12, y: rect.bottom }, item);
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
        const direction = event.key === "PageUp" ? -1 : 1;
        const group = pageGroup(headings, row, direction);
        const list = group && resize.box.current?.querySelector('[data-nav-area="' + group + '"] .kdg-nav-list');
        const step = Math.max(1, Math.floor((list?.clientHeight ?? height) / height));
        next = index + direction * step;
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
      <div className="kdg-nav-filter" inert={resize.dragging}>
        <input ref={input} {...noAutoCorrect} type="search" aria-label="Filter branches and directories"
          placeholder="Filter branches and directories" value={filter}
          onChange={event => search(event.currentTarget.value)}
          onKeyDown={event => {
            if (event.nativeEvent.isComposing || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
            if (event.key !== "ArrowDown" && event.key !== "Enter") return;
            const first = rows.find(row => "item" in row && (event.key === "ArrowDown" || available(row.item)));
            if (!first || !("item" in first)) return;
            event.preventDefault();
            event.stopPropagation();
            if (event.key === "ArrowDown") move(first);
            else if (!event.repeat) activate(first);
          }} />
      </div>
      <div className="kdg-nav-groups" ref={resize.box} data-resizing={resize.dragging || undefined}>
        {resize.layout.map(({ heading: row, grow, boundary }) => (
          <Fragment key={row.group}>
            <div className="kdg-nav-heading" inert={resize.dragging}>
              <button type="button" className="kdg-nav-group" data-nav-heading={row.group} aria-expanded={row.expanded}
                onClick={() => toggle(row.group)} onKeyDown={event => keyDown(event, row, row.offset)}>
                <DisclosureChevron open={row.expanded} />
                <span>{row.label}</span>
                <span className="kdg-nav-count">{row.count}</span>
              </button>
              {row.group === "directories" && addWorktree && <Add control={addWorktree} type="worktree" />}
              {row.group === "tags" && onTagOrder && <Button className="kdg-tag-order" variant="ghost" size="sm"
                title={newestFirst ? "Tags sorted newest first. Show oldest first" : "Tags sorted oldest first. Show newest first"}
                onClick={() => onTagOrder(newestFirst ? "oldest" : "newest")}>
                {newestFirst ? <ChevronDownIcon /> : <ChevronUpIcon />}
              </Button>}
              {row.group === "tags" && addTag && <Add control={addTag} type="tag" />}
              {row.group === "branches" && addBranch && <Add control={addBranch} type="branch" />}
              {row.group === "remotes" && addRemote && <Add control={addRemote} type="remote" />}
            </div>
            <div className="kdg-nav-area" data-nav-area={row.group} inert={!grow || resize.dragging}
              style={{ flexGrow: grow, flexBasis: grow ? height : 0 }}>
              <VirtualList key={filter} easeKey={row.expanded} items={row.entries} itemKey={keyOf} estimate={height}
                className="kdg-nav-list" ariaLabel={row.label}
                spacer={{ as: "ul", className: "kdg-nav-rows" }} item={{ as: "li" }}
                focusItem={focus?.group === row.group ? focus : null} onItemFocused={() => setFocus(null)}
                render={(entry, index) => renderItem(entry, row.offset + index + 1)} />
            </div>
            {row.group === "directories" && row.expanded && <ProjectWorktrees
              repositories={projectRows.repositories} unavailable={projectRows.unavailable}
              open={openProjectWorktree}
              failed={!!project && !project.ok && project.error !== "stale" && project.error !== "revoked"} />}
            {boundary && resize.separator && <div className="kdg-nav-divider" {...resize.separator(boundary)} />}
          </Fragment>
        ))}
        {!rows.length && !incomplete && <p className="kdg-nav-empty" role="status">No matches</p>}
      </div>
      {trees && !trees.ok && <p className="kdg-nav-empty" role="status">
        Couldn’t read worktrees. Refresh to retry.
      </p>}
      {incomplete && (list || !remoteRows) && <p className="kdg-nav-empty" role="status">
        {list ? "Couldn’t read remotes. Choose Refresh Git to retry." : "Reading remotes…"}
      </p>}
    </nav>
  );

  function renderItem(row: Entry, index: number) {
    return (
      <button type="button" className="kdg-nav-item" title={row.title} aria-label={row.label}
        aria-disabled={!available(row.item) || undefined}
        aria-description={"oid" in row.item && !row.item.commit ? row.detail : undefined}
        aria-pressed={selected === row.key} aria-current={row.current || undefined}
        tabIndex={-1}
        onClick={event => select(event.currentTarget, row)} onDoubleClick={() => activate(row, true)}
        onKeyDown={event => keyDown(event, row, index)}
        onContextMenu={event => {
          event.preventDefault();
          event.stopPropagation();
          const item = available(row.item);
          if (!item) return;
          select(event.currentTarget, row);
          onMenu({ x: event.clientX, y: event.clientY }, item);
        }}>
        {row.current && <CheckIcon />}
        {row.group === "branches" && !row.current && <GitBranchIcon />}
        {"remote" in row.item && <small>Remote</small>}
        <span className="kdg-nav-label">{row.label}</span>
        {row.detail && <span className="kdg-nav-detail">{row.detail}</span>}
      </button>
    );
  }
}
