import type { ReviewAnchor } from "@keepdeck/plugin-api";

export function ReviewLineButton({ side, line, active, disabled, pick }: {
  side: ReviewAnchor["side"];
  line: number;
  active: boolean;
  disabled?: boolean;
  pick(side: ReviewAnchor["side"], line: number, extend: boolean): void;
}) {
  const label = "Comment on " + side + " line " + (line + 1);
  return (
    <button type="button" className="kdg-add-note" title={label + " · Shift-click for a range"}
      aria-label={label} aria-pressed={active} disabled={disabled} onClick={event => pick(side, line, event.shiftKey)}
      onKeyDown={event => {
        if (event.key === "Enter" && event.shiftKey) {
          event.preventDefault();
          pick(side, line, true);
        }
      }}>+</button>
  );
}
