import { useMemo, useSyncExternalStore } from "react";
import type { GitLineEdit } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { diffHunks, type ChangeGutter } from "@keepdeck/ui-kit/DiffView";
import type { ReviewModel } from "./reviewModel";
import type { FilePreview } from "./filePreview";

export type LineControls = NonNullable<ReturnType<FilePreview["lineControls"]>>;

export function LineTools({ controls, onReview }: { controls: LineControls; onReview(): void }) {
  const { action, draft, status, disabled, clear, apply } = controls;
  const count = draft ? draft.before.size + draft.after.size : 0;
  const amount = count + (count === 1 ? " line" : " lines");
  const hint = status === "missing" ? "Previous selection · File no longer in this group"
    : status === "previous" ? "Previous selection · Check the latest version"
    : status === "changed" ? (action ? "Diff changed · Select lines again" : "Partial changes unavailable")
    : count ? amount + " selected" : "Select lines or ≡ for a hunk · Shift-click for a range";
  return (
    <div className="kdg-line-tools" data-review={status}>
      <span role="status" title={hint}>{hint}</span>
      {status && status !== "missing" && (
        <Button size="sm" disabled={disabled} onClick={onReview}>
          {status === "previous" ? "Review" : "Previous selection"}
        </Button>
      )}
      {(draft || status) && <Button size="sm" variant="ghost" disabled={disabled} onClick={clear}>Clear</Button>}
      {!status && action && (
        <button type="button" className="kdg-line-apply" data-git-index={action}
          disabled={!count || disabled} onClick={event => void apply(event.nativeEvent)}>
          {action === "stage" ? "Stage selected" : "Unstage selected"}
        </button>
      )}
    </div>
  );
}

export function useChangeGutter(edits: GitLineEdit[] | null, controls?: LineControls, review?: ReviewModel): ChangeGutter | undefined {
  // One hunk control at its first changed line, even in a paired split row.
  const starts = useMemo(() => {
    const map = new Map<string, { start: number; end: number }>();
    if (edits) for (const hunk of diffHunks(edits)) {
      const first = edits[hunk.start];
      map.set(first.removed ? "before" + first.before : "after" + first.after, hunk);
    }
    return map;
  }, [edits]);
  const pick = pickGutter(starts, controls);
  const span = useSyncExternalStore(review?.subscribe ?? ignore, () => {
    const state = review?.getSnapshot();
    return state?.open ? state.span : undefined;
  });
  if (!review) return pick;
  return {
    width: (pick?.width ?? 0) + 22,
    render(side, line) {
      const active = span?.side === side && line >= span.first && line < span.end;
      const label = "Comment on " + side + " line " + (line + 1);
      return <>
        <button type="button" className="kdg-add-note" title={label + " · Shift-click for a range"}
          aria-label={label} aria-pressed={active} onClick={event => review.pick(side, line, event.shiftKey)}
          onKeyDown={event => {
            if (event.key === "Enter" && event.shiftKey) {
              event.preventDefault();
              review.pick(side, line, true);
            }
          }}>+</button>
        {pick?.render(side, line)}
      </>;
    },
  };
}

function ignore() { return () => {}; }

function pickGutter(starts: Map<string, { start: number; end: number }>, controls?: LineControls): ChangeGutter | undefined {
  if (!controls || (!controls.action && !controls.draft)) return;
  const { draft, disabled, action, pick } = controls;
  return {
    width: 42,
    render(side, line) {
      const hunk = starts.get(side + line);
      const selected = !!draft?.[side].has(line);
      const label = (side === "before" ? "Removed line " : "Added line ") + (line + 1);
      const toggle = (extend: boolean) => pick({ kind: "line", side, line, extend });
      return (
        <span className="kdg-line-pick">
          {hunk && <button type="button" title="Toggle hunk" aria-label={"Toggle hunk at " + label.toLowerCase()}
            disabled={disabled || !action} onClick={() => pick({ kind: "hunk", ...hunk })}>≡</button>}
          <button type="button" title={label + " · Shift-click for a range"} aria-label={label} aria-pressed={selected}
            disabled={disabled || !action} onClick={event => toggle(event.shiftKey)}
            onKeyDown={event => {
              if (event.shiftKey && event.key === "Enter") {
                event.preventDefault();
                toggle(true);
              }
            }}>
            {selected ? "✓" : ""}
          </button>
        </span>
      );
    },
  };
}
