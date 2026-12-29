import type { GitFailure, GitOperations, GitRangeChoice, GitSnapshot } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { FixedList } from "@keepdeck/ui-kit/VirtualList";
import { useMemo, useState } from "react";
import { gitName } from "./names";

import { rangeProblems } from "./activity";

export function rangeProblem(error: GitFailure) {
  const messages: Partial<Record<GitFailure, string>> = rangeProblems;
  return messages[error];
}

export function direction(choice: GitRangeChoice) {
  const left = choice.left.slice(0, 10);
  if (choice.kind === "working") return left + " → Working tree";
  return (choice.kind === "mergeBase" ? "Base with " : "") + left + " → " + choice.right.slice(0, 10);
}

export function RangeHeader({ choice, snapshot, change }: {
  choice: GitRangeChoice; snapshot: GitSnapshot; change(choice?: GitRangeChoice): void;
}) {
  const [expanded, setExpanded] = useState(choice.kind === "working" && choice.untracked);
  const others = useMemo(() => choice.kind === "working"
    ? snapshot.changes.filter(c => c.detail.kind === "untracked") : [], [choice.kind, snapshot.changes]);
  return <>
    <div className="kdg-toolbar">
      <strong className="kdg-target" title={choice.left + " → " + (choice.kind === "working" ? "Working tree" : choice.right)}>
        {direction(choice)}
      </strong>
      <Button size="sm" onClick={() => change()}>End comparison</Button>
    </div>
    {choice.kind === "working" && <div className="kdg-range">
      <span>Tracked files · staged and unstaged combined</span>
      {!!others.length && <details open={expanded} onToggle={event => setExpanded(event.currentTarget.open)}>
        <summary>Untracked files ({others.length})</summary>
        <label><input type="checkbox" checked={choice.untracked}
          onChange={event => change({ ...choice, untracked: event.currentTarget.checked })} /> Include these untracked files</label>
        {expanded && <FixedList className="kdg-untracked" ariaLabel="Untracked files"
          items={{ length: others.length, at: index => others[index] }}
          rowHeight={24} itemKey={entry => JSON.stringify(entry.path)}
          render={({ path }, _index, tabIndex) => {
            const name = gitName(path);
            return <bdi title={name} tabIndex={tabIndex}>{name}</bdi>;
          }} />}
      </details>}
    </div>}
  </>;
}

export function ExportPatch({ git, scope, version, selection }: {
  git: GitOperations; scope: string; version: string; selection: string;
}) {
  const [message, setMessage] = useState("");
  const [pending, setPending] = useState(false);
  async function save(click: MouseEvent) {
    setPending(true);
    setMessage("");
    try {
      const result = await git.exportPatch(scope, version, selection, click);
      if (result.ok) setMessage(result.value === "saved" ? "Patch saved." : "Export cancelled.");
      else setMessage(rangeProblem(result.error) ?? (result.error === "stale"
        ? "Comparison expired. Refresh before exporting." : "Couldn’t export a complete patch."));
    } catch {
      setMessage("Couldn’t export the patch.");
    } finally {
      setPending(false);
    }
  }
  return <div className="kdg-toolbar">
    <button className="kd-btn kd-btn--sm" type="button" disabled={pending} data-git-export={selection}
      title="Save all files in this comparison to a new patch (up to 8 MiB)"
      onClick={event => void save(event.nativeEvent)}>{pending ? "Exporting…" : "Export patch…"}</button>
    {message && <span role="status">{message}</span>}
  </div>;
}
