import { memo, useEffect, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import type { GitFailure, GitHead, GitOperations, ViewContribution, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { Button, Dropdown, GitBranchIcon, noAutoCorrect, RefreshIcon } from "@keepdeck/ui-kit";
import { Comparison } from "./Comparison";
import { createFilePreview, type FilePreview, type FileSource } from "./filePreview";
import type { Steps } from "./FileSteps";
import { CommitFiles } from "./CommitFiles";
import { commitDate, Graph } from "./Graph";
import { createGraphModel, type GraphModel } from "./graphModel";
import type { FirstPages } from "./history";
import { gitName } from "./names";
import { createSession, type Session } from "./session";
import { WorkingTree } from "./WorkingTree";
import "./view.css";

const Changes = memo(WorkingTree);

const problems: Record<GitFailure, string> = {
  unavailable: "Couldn’t read this repository.",
  revoked: "This working directory is no longer available.",
  changed: "The repository changed while Git was reading it.",
  notCheckout: "No Git working tree found in this directory.",
  busy: "Git is still reading the working tree.",
  stale: "The working tree changed. Refresh to see the latest files.",
};

function branchLabel(head: GitHead) {
  if (head.kind === "detached") return "Detached at " + head.oid.slice(0, 10);
  return gitName(head.branch) + (head.kind === "unborn" ? " · No commits" : "");
}

function targets(workspace: WorkspaceSnapshot, selected?: string) {
  const options = workspace.teams.map(team => ({
    value: team.id,
    label: team.name + (team.branch ? " · " + team.branch : ""),
    disabled: !team.cwd,
  }));
  options.unshift({ value: "", label: workspace.name, disabled: false });
  if (selected && !options.some(o => o.value === selected)) {
    options.push({ value: selected, label: "Removed team", disabled: true });
  }
  return options;
}

function fileLabel(source: FileSource) {
  if (source.kind === "commit") return source.oid.slice(0, 10);
  if (source.view.kind === "staged") return "Staged";
  if (source.view.kind === "working") return "Unstaged";
  return "Ours → Theirs";
}

function Panel({ session, graph, git, preview }: {
  session: Session; graph: GraphModel; git: GitOperations; preview: FilePreview;
}) {
  const file = useSyncExternalStore(preview.subscribe, preview.getSnapshot);
  const closeDiff = useRef<HTMLButtonElement>(null);
  const previous = useRef<FileSource | null>(null);
  const { selected } = useSyncExternalStore(graph.history.subscribe, graph.history.getSnapshot);
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { facts, snapshot, scope, failure, loading, watchLost, teamId } = state;
  // A rename above the watched root can escape the native watcher. Listen
  // in the document that owns this renderer, including a detached window.
  const panel = useRef<HTMLElement>(null);
  const source = file?.source;
  const steps = useRef<Steps | null>(null);
  const navigation = source && { source, close: preview.close, steps };
  useLayoutEffect(() => {
    const old = previous.current;
    previous.current = source ?? null;
    if (source) {
      const doc = closeDiff.current?.ownerDocument;
      // A refresh can re-index the same working file while the user is
      // navigating other rows. Its key includes the staging group.
      const sameFile = old === source || (old?.kind === "local" && source.kind === "local" &&
        old.scope === source.scope && old.key === source.key);
      const active = doc?.activeElement;
      if (!old || active === doc?.body || active?.matches(".kdg-file-steps :disabled") ||
          (!sameFile && active?.matches(".kdg-change"))) {
        closeDiff.current?.focus({ preventScroll: true });
      }
    }
  }, [file, source]);
  useEffect(() => {
    const owner = panel.current?.ownerDocument.defaultView;
    if (!owner) return;
    owner.addEventListener("focus", session.refresh);
    return () => owner.removeEventListener("focus", session.refresh);
  }, [facts.place, session]);
  if (facts.place === "hidden") return null;
  const { workspace, interactive } = facts;
  const repo = snapshot?.repository;
  const head = snapshot?.head ?? scope?.head;
  const name = head && branchLabel(head);
  const options = targets(workspace, teamId);
  return (
    <section ref={panel} className="kdg-panel" aria-label="Git" inert={!interactive}
      onKeyDown={event => {
        if (event.key === "Escape" && (file || selected) && !event.defaultPrevented && !event.nativeEvent.isComposing) {
          event.stopPropagation();
          if (file) preview.close();
          else graph.history.select(null);
        }
      }}>
      <header className="kdg-toolbar">
        {options.length > 1
          ? <Dropdown options={options} value={teamId ?? ""} onChange={id => session.select(id || undefined)}
              ariaLabel="Working directory" className="kdg-target" size="sm" disabled={!interactive} />
          : <strong className="kdg-target" title={workspace.cwd}>{workspace.name}</strong>}
        <Button size="sm" variant="ghost" title="Refresh Git" disabled={!interactive || loading} onClick={session.refresh}>
          <RefreshIcon />
        </Button>
      </header>
      {name && (
        <div className="kdg-branch">
          <GitBranchIcon />
          <strong title={name}>{name}</strong>
          {repo?.upstream && <span className="kdg-upstream" title={gitName(repo.upstream)}>→ {gitName(repo.upstream)}</span>}
          {!!repo?.ahead && <span className="kdg-ahead" aria-label={repo.ahead + " ahead"}>↑{repo.ahead}</span>}
          {!!repo?.behind && <span className="kdg-behind" aria-label={repo.behind + " behind"}>↓{repo.behind}</span>}
          {scope?.extent === "folder" && <span>Folder only</span>}
        </div>
      )}
      {failure ? <p className="kdg-note" role="status">{problems[failure]}</p>
        : watchLost && <p className="kdg-note" role="status">Automatic updates stopped. Refresh to reconnect.</p>}
      {snapshot ? (
        <div className="kdg-body" onKeyDownCapture={event => {
          if (!source || event.defaultPrevented || event.nativeEvent.isComposing ||
              event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
          const element = event.currentTarget.ownerDocument.defaultView?.Element;
          const target = event.target;
          if (!element || !(target instanceof element) ||
              !target.closest(".kdg-preview, .kdg-file-steps, .kdg-change") ||
              target.closest("input, textarea, select, [contenteditable]")) return;
          if (event.key === "ArrowLeft") {
            if (target.closest('[role="radiogroup"]') || (source.kind === "local" && source.view.kind === "conflict")) return;
            preview.close();
          } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
            const action = event.key === "ArrowUp" ? steps.current?.previous : steps.current?.next;
            action?.();
          } else return;
          event.stopPropagation();
          event.preventDefault();
        }}>
          {(repo || file) && (
            <div className="kdg-main">
              {repo && (
                <div className="kdg-history" inert={!!file}>
                  <Graph key={snapshot.scope} graph={graph} snapshot={snapshot} />
                </div>
              )}
              {file && (
                <section className="kdg-preview" aria-label="Changes in file">
                  <Comparison comparison={file.comparison} path={file.source.path} versionLabel={fileLabel(file.source)}
                    closeRef={closeDiff} onClose={preview.close} />
                  {file.failure ? (
                    <div className="kdg-note" role="status">
                      {file.failure === "stale" ? "The comparison is out of date." : problems[file.failure]}{" "}
                      <Button size="sm" onClick={() => preview.open(file.source)}>Retry</Button>
                    </div>
                  ) : !file.comparison && <p className="kdg-clean" role="status">Reading file…</p>}
                </section>
              )}
            </div>
          )}
          <div className="kdg-inspector">
            {repo && selected ? (
              <section className="kdg-detail" aria-label="Commit details">
                <header className="kdg-meta kd-selectable">
                  <strong>{selected.subject || "(no subject)"}{selected.subjectTruncated && "…"}</strong>
                  <span>{selected.author}{selected.authorTruncated && "…"} · {commitDate(selected.timestamp)}</span>
                  <code>{selected.oid}</code>
                </header>
                <CommitFiles key={[snapshot.scope, repo.graphVersion, selected.oid].join(":")}
                  git={git} scope={snapshot.scope} version={repo.graphVersion} row={selected} invalidate={session.invalidate} open={preview.open} navigation={navigation} />
              </section>
            ) : (
              <>
                <Changes key={snapshot.scope} snapshot={snapshot} open={preview.open}
                  navigation={navigation} />
                {repo && (
                  <label className="kdg-draft">
                    Commit message
                    <textarea rows={2} {...noAutoCorrect} disabled={!interactive} value={state.draft}
                      placeholder="Describe the staged changes" onChange={event => session.setDraft(event.currentTarget.value)} />
                  </label>
                )}
              </>
            )}
          </div>
        </div>
      ) : loading && <p className="kdg-clean" role="status">Reading working tree…</p>}
    </section>
  );
}

export function gitView(git: GitOperations): ViewContribution {
  const pages: FirstPages = new Map();
  return {
    id: "git",
    label: "Git",
    detachable: true,
    create(initial) {
      const session = createSession(git, initial);
      const graph = createGraphModel(git, session, pages);
      const preview = createFilePreview(git, session, graph.history);
      const isVisible = () => session.getSnapshot().facts.place !== "hidden";
      return {
        update: session.update,
        dispose() { preview.dispose(); graph.dispose(); session.dispose(); },
        Component: function GitView() {
          // Unmount the hooks holding previous history pages while the dock
          // is hidden. Moving between panel and window keeps the view visible.
          const visible = useSyncExternalStore(session.subscribe, isVisible);
          return visible ? <Panel session={session} graph={graph} git={git} preview={preview} /> : null;
        },
      };
    },
  };
}
