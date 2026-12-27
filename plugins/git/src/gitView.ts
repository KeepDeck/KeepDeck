import { errorMessage, type GitHistory, type ViewFacts, type VisibleView } from "@keepdeck/plugin-api";
import { followRootSelection, initialRootSelection } from "@keepdeck/ui-kit/rootSelection";
import type { ListPlace } from "@keepdeck/ui-kit/useListPlace";
import { activeRuntime, getRuntime } from "./runtime";
import { gitStatusSnapshot, subscribeGitStatus, type GitStatusSnapshot } from "./gitStatusFeed";
import { rootFacts } from "./domain/roots";
import { groupEntries, reconcileRow, type ChangeGroups, type ChangeRow } from "./domain/status";
import type { HistoryScope } from "./domain/history";
import { firstWindow, widenWindow, windowFilled } from "./domain/historyWindow";
import {
  DEFAULT_SECTIONS, isSectionsState, readSections, toggleSection, type SectionId,
} from "./presentation/sections";

function roots({ workspace, selectedPaneId }: VisibleView) {
  const facts = rootFacts(workspace);
  return {
    facts,
    input: { selectedPaneId, panes: workspace.panes, fallback: workspace.cwd, roots: facts.map((fact) => fact.cwd) },
  };
}

/** Scroll notifications update a bookmark without rendering. A list reads
 * this once on mount, including a move to a different document. */
function bookmark() {
  let place: ListPlace | null = null;
  return { read: () => place, onPlace: (next: ListPlace) => { place = next; } };
}

export type Bookmark = ReturnType<typeof bookmark>;

function navigation() {
  return { changes: bookmark(), history: bookmark() };
}

const KEY = "sections";

/** The view owns the list's subscription. A resident diff subscribes to
 * the same feed independently and can outlive every renderer of this view. */
export function createGitModel(initial: VisibleView) {
  const runtime = getRuntime();
  const workspace = { id: initial.workspace.id, instance: initial.workspace.instance };
  const slot = runtime.storage.workspace(workspace);
  const listeners = new Set<() => void>();
  let disposed = false;
  let visible = false;
  let interactive = initial.interactive;
  const first = roots(initial);
  let facts = first.facts;
  let selection = initialRootSelection(first.input);
  let sections = DEFAULT_SECTIONS;
  let remembered = false;
  let visit = 0;
  let unsubscribe: (() => void) | undefined;
  let feed: GitStatusSnapshot | null = null;
  let groups: ChangeGroups | null = null;
  let history: GitHistory | null = null;
  let historyError: string | null = null;
  let historyRequest = 0;
  let count = firstWindow();
  let current: ChangeRow | null = null;
  let scope: HistoryScope | null = null;
  let places = navigation();

  function read() {
    return {
      target: selection.target, workspace, facts, sections, interactive,
      status: feed?.status ?? null, error: feed?.error ?? null, groups,
      history, historyError, hasMore: windowFilled(history, count),
      current, scope, places,
    };
  }
  let snapshot: ReturnType<typeof read> | null = null;
  function publish() {
    snapshot = visible ? read() : null;
    for (const listener of listeners) listener();
  }

  async function loadHistory() {
    const request = ++historyRequest;
    if (!sections.history || !feed || activeRuntime() !== runtime) return;
    const repo = selection.target;
    try {
      const result = await runtime.services.git.history(repo, { limit: count });
      if (request !== historyRequest || activeRuntime() !== runtime) return;
      history = result;
      historyError = null;
      const selected = scope;
      // A new commit can push the selection just past the page boundary.
      // Only a complete history can establish that the SHA has disappeared.
      if (selected?.kind === "commit" && !windowFilled(result, count) &&
          !result.commits.some((c) => c.sha === selected.sha)) scope = null;
      if (selected?.kind === "fork" && result.forkSha !== selected.forkSha) scope = null;
    } catch (cause) {
      if (request !== historyRequest || activeRuntime() !== runtime) return;
      history = null;
      historyError = errorMessage(cause);
      runtime.log.warn(`git history failed for ${repo}: ${historyError}`);
    }
    publish();
  }

  function stop() {
    visible = false;
    visit++;
    historyRequest++;
    unsubscribe?.();
    unsubscribe = undefined;
    feed = null;
    groups = null;
    history = null;
    historyError = null;
    snapshot = null;
  }

  function start() {
    visible = true;
    const ticket = ++visit;
    const repo = selection.target;
    unsubscribe = subscribeGitStatus(repo, () => {
      if (ticket !== visit || activeRuntime() !== runtime) return;
      feed = gitStatusSnapshot(repo);
      groups = feed.status && groupEntries(feed.status.entries);
      const selected = current;
      if (selected && groups && feed.status) {
        current = feed.status.entries.some((entry) => entry.path === selected.path)
          ? reconcileRow(selected, groups) : null;
      }
      void loadHistory();
      publish();
    }, true);
    if (!remembered) {
      void slot.get(KEY, isSectionsState).then((value) => {
        if (ticket !== visit || remembered || activeRuntime() !== runtime) return;
        remembered = true;
        sections = readSections(value);
        void loadHistory();
        publish();
      }).catch(() => {
        // An unreadable slot leaves the defaults in place.
      });
    }
    publish();
  }

  function show(next: typeof selection) {
    const moved = next.target !== selection.target;
    selection = next;
    if (moved) {
      stop();
      count = firstWindow();
      current = null;
      scope = null;
      places = navigation();
    }
    if (!visible) start();
    else publish();
  }

  start();
  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => snapshot,
    update(next: ViewFacts) {
      if (disposed) return;
      if (next.place === "hidden") {
        if (!visible) return;
        stop();
        publish();
        return;
      }
      interactive = next.interactive;
      const updated = roots(next);
      facts = updated.facts;
      show(followRootSelection(selection, updated.input));
    },
    dispose() {
      disposed = true;
      stop();
      listeners.clear();
    },
    pick(target: string) {
      if (visible && facts.some((fact) => fact.cwd === target)) show({ ...selection, target });
    },
    toggle(id: SectionId) {
      if (!visible || activeRuntime() !== runtime) return;
      remembered = true;
      sections = toggleSection(sections, id);
      if (id === "history") void loadHistory();
      const ticket = visit;
      const saved = sections;
      void slot.set(KEY, saved).catch((cause: unknown) => {
        if (ticket === visit && sections === saved && activeRuntime() === runtime) {
          runtime.log.warn(`git sections: could not remember the open sections: ${errorMessage(cause)}`);
        }
      });
      publish();
    },
    loadMore() {
      if (!visible || !sections.history || !windowFilled(history, count)) return;
      count = widenWindow(count);
      void loadHistory();
      publish();
    },
    selectRow(row: ChangeRow) {
      if (!visible) return;
      current = row;
      publish();
    },
    selectScope(next: HistoryScope) {
      if (!visible) return;
      scope = next;
      publish();
    },
  };
}

export type GitModel = ReturnType<typeof createGitModel>;
