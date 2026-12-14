import type { CSSProperties, Ref } from "react";
import type { BoxRect } from "../../ipc/generated/arrangement/BoxRect";
import type { DropPreviewView } from "../../presentation/stage/dropZones";

/** Where `rect` stands in the grid's box, as CSS draws it: its left and
 * top edges, and its extent each way, in px. */
function boxStyle(rect: BoxRect): CSSProperties {
  return { left: rect.left, top: rect.top, width: rect.right - rect.left, height: rect.bottom - rect.top };
}

/**
 * What a tile moved by its header shows over the stage while the move
 * lasts — `view` drawn, nothing decided: the tile moved dimmed where it
 * stands; each tile a release lays anew outlined where it lands, named on a
 * pill, the moved one's pill rimmed; or the target a release has no room
 * on, marked with what the view says of it. Every rect is in px of the
 * grid's box, which this layer shares. A picture, not a control: the
 * pointer and the screen reader pass through it.
 */
export function DropPreview({ view }: { view: DropPreviewView }) {
  return (
    <div className="deck__drop" aria-hidden>
      <div className="deck__drop-dim" style={boxStyle(view.dim)} />
      {view.outlines.map((outline) => (
        <div key={outline.key} className="deck__drop-tile deck__drop-tile--lands" style={boxStyle(outline.rect)}>
          <span className={`deck__drop-label${outline.source ? " deck__drop-label--source" : ""}`}>{outline.text}</span>
        </div>
      ))}
      {view.noRoom !== null && (
        <div className="deck__drop-tile deck__drop-tile--noroom" style={boxStyle(view.noRoom.rect)}>
          <span className="deck__drop-label deck__drop-label--noroom">{view.noRoom.text}</span>
        </div>
      )}
    </div>
  );
}

/**
 * The chip that follows the pointer while a tile is moved by its header:
 * the moved tile's `name` on a pill, nothing decided. Where it stands is
 * not its own: the wiring that follows the pointer writes it through
 * `chipRef`, off render, so a render leaves it where it was put. A
 * picture, like the preview: the pointer and the screen reader pass
 * through it.
 */
export function MoveChip({ name, chipRef }: { name: string; chipRef: Ref<HTMLDivElement> }) {
  return (
    <div ref={chipRef} className="deck__move-chip" aria-hidden>
      {name}
    </div>
  );
}
