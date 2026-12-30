import { useLayoutEffect, useMemo, useRef, useSyncExternalStore } from "react";
import type { GitOperations, PaneSnapshot } from "@keepdeck/plugin-api";
import { Button, CloseIcon } from "@keepdeck/ui-kit";
import { authorName, Implementer, PublicOptions, reviewErrors } from "./ReviewPanel";
import { createReviewAccess, type AssignmentChanges } from "./reviewModel";

export function ReviewAccess({ git, scope, panes, close, changes }: {
  changes?: AssignmentChanges;
  git: Pick<GitOperations, "reviewAccess">; scope: string; panes: PaneSnapshot[]; close(): void;
}) {
  const model = useMemo(() => createReviewAccess(git, scope, changes), [git, scope, changes]);
  const state = useSyncExternalStore(model.subscribe, model.getSnapshot);
  const panel = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    panel.current?.focus({ preventScroll: true });
    return model.start();
  }, [model]);

  const { catalog, selected, before, loading, failure, assignment, seats } = state;
  const current = catalog.find(item => item.current.reviewUid === selected)?.current;
  const failureText = failure === "denied" ? "Review access expired. Refresh Git to check this checkout."
    : failure === "invalid" ? "Refresh and choose a public review again."
    : failure && reviewErrors[failure];

  return (
    <section ref={panel} tabIndex={-1} className="kdg-review kdg-review-access" aria-label="Review assignments" aria-busy={!!loading}
      onKeyDown={event => {
        if (event.key === "Escape" && !event.defaultPrevented && !event.nativeEvent.isComposing) {
          event.stopPropagation();
          close();
        }
      }}>
      <div className="kdg-review-bar">
        <select aria-label="Public review" disabled={loading} value={selected ?? ""}
          onChange={event => void model.select(event.target.value)}>
          <option value="" disabled>Choose a public review…</option>
          <PublicOptions catalog={catalog} />
        </select>
        {before != null && <Button size="sm" disabled={loading}
          onClick={() => void model.earlier()}>Earlier reviews</Button>}
        <Button size="sm" variant="ghost" disabled={loading}
          onClick={() => void model.refresh()}>Refresh</Button>
        <Button size="sm" variant="ghost" label="Close review access" onClick={close}><CloseIcon /></Button>
      </div>
      <div className="kdg-review-body">
        {failureText && <div role="alert">{failureText}</div>}
        {loading && <span role="status">Updating review…</span>}
        {!loading && !failure && !catalog.length && <span>No public reviews in this checkout.</span>}
        {current && assignment?.assignmentUuid && <Implementer active={assignment.assignmentUuid}
          name={author => authorName(author, seats, panes)} locked={!!loading}
          revoke={() => void model.revoke()} />}
        {current && assignment !== undefined && !assignment?.assignmentUuid &&
          <span role="status">{state.revoked ? "Assignment revoked." : "No implementer assigned."}</span>}
      </div>
    </section>
  );
}
