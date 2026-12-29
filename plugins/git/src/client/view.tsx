import { memo, useEffect, useRef, useSyncExternalStore } from "react";
import type { GitFailure, GitHead, GitOperations, ViewContribution, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { Button, Dropdown, GitBranchIcon, noAutoCorrect, RefreshIcon } from "@keepdeck/ui-kit";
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

function Panel({ session }: { session: Session }) {
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { facts, snapshot, scope, failure, loading, watchLost, teamId } = state;
  // A rename above the watched root can escape the native watcher. Listen
  // in the document that owns this renderer, including a detached window.
  const panel = useRef<HTMLElement>(null);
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
    <section ref={panel} className="kdg-panel" aria-label="Git" inert={!interactive}>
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
        <>
          <Changes snapshot={snapshot} />
          {repo && (
            <label className="kdg-draft">
              Commit message
              <textarea rows={2} {...noAutoCorrect} disabled={!interactive} value={state.draft}
                placeholder="Describe the staged changes" onChange={event => session.setDraft(event.currentTarget.value)} />
            </label>
          )}
        </>
      ) : loading && <p className="kdg-clean" role="status">Reading working tree…</p>}
    </section>
  );
}

export function gitView(git: GitOperations): ViewContribution {
  return {
    id: "git",
    label: "Git",
    detachable: true,
    create(initial) {
      const session = createSession(git, initial);
      return {
        update: session.update,
        dispose: session.dispose,
        Component: () => <Panel session={session} />,
      };
    },
  };
}
