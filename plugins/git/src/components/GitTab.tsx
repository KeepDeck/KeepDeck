import { useSyncExternalStore } from "react";
import type { ViewContribution } from "@keepdeck/plugin-api";
import { createGitModel, type GitModel } from "../gitView";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { useWarmHighlighter } from "@keepdeck/code-kit";
import { changedPaths, type ChangeRow } from "../domain/status";
import { withHead } from "../domain/roots";
import { rootOptions } from "../presentation/rootOptionView";
import { changesHead } from "../presentation/changesHeadView";
import { historyCount } from "../presentation/historyListView";
import { GitList } from "./GitList";
import {
  changesItemEstimate,
  changesItemKey,
  changesList,
  restoredChangeKey,
} from "../presentation/changesListView";
import { FileRow } from "./FileRows";
import { HistoryView } from "./HistoryView";
import { Section } from "./Section";
import { Trouble } from "./Trouble";
import { requestPeek } from "../peekRequests";

export const createGitView: ViewContribution["create"] = (initial, host) => {
  const model = createGitModel(initial);
  return {
    Component: function GitView() {
      const snapshot = useSyncExternalStore(model.subscribe, model.getSnapshot, model.getSnapshot);
      return snapshot && (
        <GitTab key={snapshot.target} model={model} snapshot={snapshot} onOpenPreview={host?.onOpenPreview} />
      );
    },
    update: model.update,
    dispose: model.dispose,
  };
};

function GitTab({ model, snapshot, onOpenPreview }: {
  model: GitModel;
  snapshot: NonNullable<ReturnType<GitModel["getSnapshot"]>>;
  onOpenPreview?: () => void;
}) {
  const { facts, target, status, error, groups, sections, workspace, history, places } = snapshot;
  const { pick, toggle } = model;
  // A diff opens on a changed file: their languages compile ahead.
  useWarmHighlighter(changedPaths(status));
  // The shown root's HEAD by its own status: a detached tree, which the
  // host has no branch name for, reads as its commit.
  const options = rootOptions(withHead(facts, target, status));
  const targets = options.map((option) => ({
    value: option.value,
    label:
      option.detail === undefined && option.folder === undefined ? (
        option.title
      ) : (
        <span className="git__rootopt" title={option.hint}>
          <span className="git__rootline">
            <span className="git__rootteam">{option.title}</span>
            {option.detail && <span className="git__rootbranch">{option.detail}</span>}
          </span>
          {option.folder && <span className="git__rootfolder">{option.folder}</span>}
        </span>
      ),
  }));

  const head = changesHead(status, groups);
  const openRow = (row: ChangeRow) => {
    model.selectRow(row);
    onOpenPreview?.();
    requestPeek({ repo: target, workspace, kind: "worktree", row });
  };

  return (
    <div className="git" inert={!snapshot.interactive}>
      <div className="git__bar">
        <Dropdown
          className="git__root"
          options={targets}
          value={target}
          onChange={pick}
          ariaLabel="Repository"
        />
      </div>

      <div className="git__sections">
        <Section
          id="changes"
          label="Changes"
          count={head.count}
          open={sections.changes}
          onToggle={toggle}
          aside={
            head.upstream && (
              <span
                className="git__ab"
                title={`${head.upstream.ahead} ahead, ${head.upstream.behind} behind ${head.upstream.name}`}
              >
                ↑{head.upstream.ahead} ↓{head.upstream.behind}
              </span>
            )
          }
        >
          {!status && !error && <div className="git__empty">Loading…</div>}
          {error && <Trouble error={error} />}
          {groups && groups.total === 0 && (
            <div className="git__empty">No changes — the tree is clean.</div>
          )}
          {groups && groups.total > 0 && (
            // Windowed: a tree with thousands of untracked files mounts
            // only the rows in view. What the rows are is the view
            // model's (`changesList`).
            <GitList
              bookmark={places.changes}
              restoreKey={restoredChangeKey}
              items={changesList(groups)}
              itemKey={changesItemKey}
              estimate={changesItemEstimate}
              className="git__list"
              role="list"
              ariaLabel="Changes"
              render={(item) =>
                item.kind === "head" ? (
                  <div className={`git__sechead${item.first ? "" : " git__sechead--after"}`}>
                    {item.label}
                    <span className="git__seccount">{item.count}</span>
                  </div>
                ) : (
                  <FileRow row={item.row} current={snapshot.current} onOpen={openRow} />
                )
              }
            />
          )}
        </Section>

        <Section
          id="history"
          label="History"
          count={historyCount(history)}
          open={sections.history}
          onToggle={toggle}
        >
          <HistoryView
            history={history}
            bookmark={places.history}
            selected={snapshot.scope}
            error={snapshot.historyError}
            hasMore={snapshot.hasMore}
            loadMore={model.loadMore}
            onOpen={(scope) => {
              model.selectScope(scope);
              onOpenPreview?.();
              requestPeek({ repo: target, workspace, kind: "history", scope });
            }}
          />
        </Section>
      </div>
    </div>
  );
}
