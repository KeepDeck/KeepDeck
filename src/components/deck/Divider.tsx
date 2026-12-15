import type { MouseEventHandler, PointerEventHandler } from "react";
import type { Axis } from "../../ipc/generated/arrangement/Axis";
import type { DividerStyle } from "../../presentation/stage/stageCss";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { Tooltip } from "../../ui/Tooltip";

/** A separator's orientation is its line's: a split across lays its parts
 * side by side, the line between them running down. */
const ORIENTATION: Record<Axis, "vertical" | "horizontal"> = { across: "vertical", down: "horizontal" };

/**
 * A divider's handle: three dots in the gap between two parts of the open
 * team's split, in the zone a press is caught in, with the handle's hint as
 * the app's own tip, as the layout's mark on the crumb has it. Where it
 * stands is `dividerStyle`'s, the zone's depth and its cursor the
 * stylesheet's, what a press and a double-click do its caller's: it draws
 * the handle and hands both on. A press leaves the focus where it is, as a
 * press on the stage's chrome does: the keyboard stays in the terminal it
 * was in through the drag and after it.
 */
export function Divider({
  style,
  axis,
  hint,
  onPointerDown,
  onDoubleClick,
}: {
  /** Where the handle stands in the grid's box. */
  style: DividerStyle;
  axis: Axis;
  /** The handle's tip. */
  hint: string;
  onPointerDown: PointerEventHandler<HTMLDivElement>;
  onDoubleClick: MouseEventHandler<HTMLDivElement>;
}) {
  return (
    <div
      className={`deck__divider deck__divider--${axis}`}
      style={style}
      role="separator"
      aria-orientation={ORIENTATION[axis]}
      onPointerDown={onPointerDown}
      onMouseDown={(event) => event.preventDefault()}
      onDoubleClick={onDoubleClick}
    >
      <Tooltip tip={hint} delayMs={BAR_TIP_DELAY_MS} className="deck__divider-zone">
        <span className="deck__divider-dot" />
        <span className="deck__divider-dot" />
        <span className="deck__divider-dot" />
      </Tooltip>
    </div>
  );
}
