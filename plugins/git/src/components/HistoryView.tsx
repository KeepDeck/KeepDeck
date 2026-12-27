import type { GitHistory } from "@keepdeck/plugin-api";
import { GitList } from "./GitList";
import type { Bookmark } from "../gitView";
import type { HistoryScope } from "../domain/history";
import {
  historyList,
  historyRowEstimate,
  historyRowKey,
} from "../presentation/historyListView";
import { Trouble } from "./Trouble";

/**
 * The History section's list. What the rows are — the pinned "Since fork"
 * summary, the fork boundary, the commits, the tail that asks for more —
 * is the view model's (`historyList`); this draws them, windowed: only
 * the rows in view are mounted, however deep the log goes. The walk
 * follows the working tree's HEAD.
 *
 * A single pane: clicking a commit (or the since-fork sweep) opens the
 * shared fullscreen peek straight away — its rail IS the commit's file
 * list, the standard file-viewing mode. Dumb: the history and its paging
 * come from the owner (`createGitModel`), which keeps the window
 * across a collapse of the section.
 */
export function HistoryView({
  history,
  bookmark,
  selected,
  error,
  hasMore,
  loadMore,
  onOpen,
}: {
  history: GitHistory | null;
  bookmark: Bookmark;
  selected: HistoryScope | null;
  error: string | null;
  hasMore: boolean;
  loadMore: () => void;
  /** Open the fullscreen peek for a scope — a single commit or the whole
   * since-fork sweep. The peek's rail lists its files. */
  onOpen: (scope: HistoryScope) => void;
}) {
  if (error) return <Trouble error={error} />;
  if (!history) return <div className="git__empty">Loading…</div>;

  const list = historyList(history, Date.now(), hasMore);

  return (
    <>
      {list.empty && <div className="git__empty">No commits yet.</div>}
      <GitList
        bookmark={bookmark}
        items={list.rows}
        itemKey={historyRowKey}
        estimate={historyRowEstimate}
        className="git__list"
        role="list"
        ariaLabel="History"
        // The tail in view means the reader is at the end of what was
        // read: ask for the next chunk. The button stays for the keyboard.
        onReachEnd={hasMore ? loadMore : undefined}
        render={(row) =>
          row.kind === "pin" ? (
            <button
              type="button"
              className={`git__row git__row--pin${selected?.kind === "fork" ? " git__row--on" : ""}`}
              aria-current={selected?.kind === "fork" || undefined}
              onClick={() => onOpen(row.scope)}
              title={row.hint}
            >
              <span className="git__code git__code--history" aria-hidden>
                Σ
              </span>
              <span className="git__subject">Since fork</span>
              <span className="git__when">{row.count}</span>
            </button>
          ) : row.kind === "fork" ? (
            <div className="git__forkline" role="separator">
              <span>fork point</span>
            </div>
          ) : row.kind === "more" ? (
            <button type="button" className="git__more" onClick={loadMore}>
              Show earlier history
            </button>
          ) : (
            <button
              type="button"
              className={`git__row${selected?.kind === "commit" && selected.sha === row.sha ? " git__row--on" : ""}`}
              aria-current={(selected?.kind === "commit" && selected.sha === row.sha) || undefined}
              onClick={() => onOpen(row.scope)}
              title={row.hint}
            >
              <span className="git__subject">{row.subject}</span>
              <span className="git__sha" aria-hidden>
                {row.short}
              </span>
              <span className="git__when">{row.when}</span>
            </button>
          )
        }
      />
    </>
  );
}
