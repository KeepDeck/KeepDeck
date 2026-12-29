import type { GitOperations, GitReflog, GitReflogReason, GitResult } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { useLayoutEffect, useRef, useState } from "react";
import { reasons } from "./GitActivity";
import { gitName } from "./names";

const labels: Record<GitReflogReason, string> = {
  amend: "Amend", commit: "Commit", branch: "Branch", merge: "Merge", checkout: "Checkout",
  reset: "Reset", rebase: "Rebase", cherryPick: "Cherry-pick", revert: "Revert",
  fetch: "Fetch", pull: "Pull", other: "Update",
};

export function ReflogForm({ git, scope, reference, leaving, busy, restore, close }: {
  git: Pick<GitOperations, "reflog">;
  scope: string;
  reference: string | null;
  busy: boolean;
  leaving: boolean;
  restore(oid: string): void;
  close(): void;
}) {
  const [result, setResult] = useState<GitResult<GitReflog>>();
  const [attempt, retry] = useState(0);
  const cancel = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => { cancel.current?.focus({ preventScroll: true }); }, []);
  useLayoutEffect(() => {
    if (leaving) return;
    let active = true;
    setResult(undefined);
    void git.reflog(scope, reference).then(reply => {
      if (active) setResult(reply);
    }, () => {
      if (active) setResult({ ok: false, error: "unavailable" });
    });
    return () => { active = false; };
  }, [scope, reference, git, leaving, attempt]);

  function target(oid: string, available: boolean, side: string) {
    return <Button size="sm" disabled={busy || leaving || !available} title={oid}
      label={side + " " + oid + (available ? "" : " unavailable")}
      onClick={() => restore(oid)}>
      {oid.slice(0, 10)}{!available && " · Missing"}
    </Button>;
  }

  return (
    <section className="kdg-plan-form kdg-reflog" aria-label="Reflog">
      <header><strong>Reflog</strong><Button size="sm" ref={cancel} onClick={close}>Close</Button></header>
      <strong><bdi>{reference ? gitName(reference) : "HEAD"}</bdi></strong>
      {!result ? <p role="status">Reading recent positions…</p> : !result.ok ? <>
        <p role="alert">{reasons[result.error]}</p>
        <Button size="sm" onClick={() => retry(value => value + 1)}>Retry</Button>
      </> : <>
        {result.value.entries.length > 0
          ? <p>Choose a commit to save it on a new branch. Your working tree stays unchanged.</p>
          : <p role="status">No reflog entries available.</p>}
        {result.value.entries.map((entry, index) => (
          <div className="kdg-plan-source" key={index}>
            <strong>{labels[entry.reason]} · {new Date(entry.timestamp * 1000).toLocaleString()}</strong>
            {entry.author && <bdi>{gitName(entry.author)}</bdi>}
            <div className="kdg-reflog-tips">
              {entry.previous && <>{target(entry.previous, entry.previousAvailable, "Before")} → </>}
              {/^0+$/.test(entry.oid) ? "Removed" : target(entry.oid, entry.available, "After")}
            </div>
          </div>
        ))}
        {result.value.truncated && <p role="status">Only recent entries are shown.</p>}
      </>}
    </section>
  );
}
