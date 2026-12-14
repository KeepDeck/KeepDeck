import type { MouseEventHandler, PointerEventHandler } from "react";
import type { CornerStyle } from "../../presentation/stage/stageCss";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { Tooltip } from "../../ui/Tooltip";

/**
 * A corner's handle: the zone a press is caught in where the gaps of the
 * open team's two boundaries cross, with the handle's hint as the app's own
 * tip. It draws no mark: the cursor and the tip say what it is. Where it
 * stands is `cornerPlaces`'s, the zone's size and its cursor the
 * stylesheet's, what a press and a double-click do its caller's: it draws
 * the handle and hands both on. A press leaves the focus where it is, as a
 * divider's does: the keyboard stays in the terminal it was in through the
 * drag and after it.
 */
export function Corner({
  style,
  hint,
  onPointerDown,
  onDoubleClick,
}: {
  /** Where the handle stands in the grid's box. */
  style: CornerStyle;
  /** The handle's tip. */
  hint: string;
  onPointerDown: PointerEventHandler<HTMLDivElement>;
  onDoubleClick: MouseEventHandler<HTMLDivElement>;
}) {
  return (
    <div
      className="deck__corner"
      style={style}
      aria-hidden
      onPointerDown={onPointerDown}
      onMouseDown={(event) => event.preventDefault()}
      onDoubleClick={onDoubleClick}
    >
      <Tooltip tip={hint} delayMs={BAR_TIP_DELAY_MS} className="deck__corner-zone">
        {null}
      </Tooltip>
    </div>
  );
}
