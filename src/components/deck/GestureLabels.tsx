import type { Frame } from "../../ipc/generated/arrangement/Frame";
import { tileStyle } from "../../presentation/stage/stageCss";

/**
 * What a divider's gesture says on the tiles, drawn over the stage while
 * one lasts: a box on each tile of the press's picture `frame`, standing on
 * the grid's own lines — the layer sets none, so the gesture's line written
 * on the grid moves its boxes with the tiles that ride it — and in it the
 * tile's label. Drawn once a gesture; what a label says and whether its
 * tile is dimmed change every frame, written by the gesture's hook on the
 * element `labelRef` hands it — its text, and `data-dim` on a tile a
 * release would minimize — so no render is asked for them. A picture, not
 * a control: the pointer and the screen reader pass through it.
 */
export function GestureLabels({
  frame,
  labelRef,
}: {
  /** The press's picture, as the gesture rides it. */
  frame: Frame;
  /** Each tile's label, by its pane, as it mounts; null as it goes. */
  labelRef(pane: string, element: HTMLElement | null): void;
}) {
  return (
    <div className="deck__gesture" aria-hidden>
      {frame.tiles.map((tile) => (
        <div key={tile.pane} className="deck__gesture-tile" style={tileStyle(tile)}>
          <span
            className="deck__gesture-label"
            ref={(element) => {
              labelRef(tile.pane, element);
            }}
          />
        </div>
      ))}
    </div>
  );
}
