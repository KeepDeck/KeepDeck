import { useId, useRef } from "react";
import { noAutoCorrect } from "@keepdeck/ui-kit";
import { messageHeight, resizeMessage } from "./messageHeight";
import type { Session, SessionState } from "./session";
import { useResizeDrag } from "./useResizeDrag";

interface Props {
  state: SessionState;
  session: Pick<Session, "setDraft" | "setMessageHeight">;
  disabled: boolean;
}

export function CommitMessage({ state, session, disabled }: Props) {
  const field = useRef<HTMLTextAreaElement>(null);
  const id = useId();
  const preferred = state.messageHeight ?? messageHeight.initial;
  const context = JSON.stringify([state.snapshot?.scope, state.facts.place, state.messageHeight, disabled]);
  const { drag, bind } = useResizeDrag("y", context, undefined, save, reset);
  const height = drag ? resizeMessage(preferred, drag.pair, drag.delta) : preferred;

  // A short dock can shrink the box. Start from the size under the pointer,
  // keeping the preferred size across view changes and cancelled gestures.
  function measure() {
    return field.current?.offsetHeight || preferred;
  }

  function save(start: number, delta: number) {
    const next = resizeMessage(preferred, start, delta);
    if (next !== start && next !== preferred) session.setMessageHeight(next);
  }

  function reset() {
    if (state.messageHeight !== undefined) session.setMessageHeight(undefined);
  }

  return <>
    <div className="kdg-message-heading">
      <label htmlFor={id}>Commit message</label>
      <div role="separator" aria-orientation="horizontal" aria-controls={id} tabIndex={0}
        className="kdg-message-resize" data-dragging={!!drag} aria-label="Resize commit message"
        aria-valuemin={messageHeight.min} aria-valuemax={messageHeight.max} aria-valuenow={height}
        aria-valuetext={height + " pixels preferred"}
        title="Drag or press ↑ or ↓ to resize. Double-click or press Enter to reset."
        {...bind(measure, event => {
          if (!["ArrowUp", "ArrowDown", "Enter"].includes(event.key)) return;
          event.preventDefault();
          event.stopPropagation();
          if (event.key === "Enter") reset();
          else save(measure(), event.key === "ArrowUp" ? -18 : 18);
        })} />
    </div>
    <textarea id={id} ref={field} rows={6} {...noAutoCorrect} disabled={disabled}
      style={{ height, minHeight: messageHeight.min }} value={state.draft}
      placeholder={(state.options?.amend ? "Replacement commit title" : "Commit title") + "\n\nDescription (optional)"}
      onChange={event => session.setDraft(event.currentTarget.value)} />
  </>;
}
