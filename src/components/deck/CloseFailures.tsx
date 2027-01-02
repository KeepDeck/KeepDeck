import { useSyncExternalStore } from "react";
import type { CloseResolution } from "../../app/lifecycle/closeResolution";
import { CLOSE_FAILURE_ACTS, closeFailureView } from "../../presentation/closeFailureView";
import { Button } from "../../ui/Button";

/**
 * The closes that left something behind. It stands outside every project: the
 * one it speaks of is already gone, and it may have been the last.
 */
export function CloseFailures({ closes }: { closes: CloseResolution }) {
  const unfinished = useSyncExternalStore(closes.subscribe, closes.current);
  if (unfinished.length === 0) return null;
  return (
    <div className="deck__close-failures" role="status">
      {unfinished.map(({ key, failure, sending, refused }) => {
        const view = closeFailureView(failure, sending, refused);
        return (
          <section key={key} className="deck__close-failure">
            <div className="deck__close-failure-text">
              <b>{view.title}</b>
              {view.lines.map((line) => (
                <span key={line}>{line}</span>
              ))}
              <span>{view.note}</span>
              {view.refusal && <span role="alert">{view.refusal}</span>}
            </div>
            {view.acts && (
              <div className="deck__close-failure-acts">
                <Button size="sm" variant="primary" disabled={view.acts.disabled} onClick={() => void closes.resolve(failure, "retry")}>
                  {CLOSE_FAILURE_ACTS.retry}
                </Button>
                <Button size="sm" disabled={view.acts.disabled} onClick={() => void closes.resolve(failure, "keep")}>
                  {CLOSE_FAILURE_ACTS.keep}
                </Button>
              </div>
            )}
          </section>
        );
      })}
    </div>
  );
}
