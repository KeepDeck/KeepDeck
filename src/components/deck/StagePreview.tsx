import type { Frame } from "../../ipc/generated/arrangement/Frame";
import { previewTiles } from "../../presentation/stage/showPreview";
import { boundaryStyle } from "../../presentation/stage/stageCss";

/**
 * What a chip's show would make of the stage, drawn over it while the
 * pointer rests on the chip: the frame the show would lay, on the grid's own
 * lines and in its own box, each tile named — the agent the chip shows
 * marked, the tiles that change outlined (`previewTiles`). A picture, not a
 * control: the pointer and the screen reader pass through it.
 */
export function StagePreview({
  frame,
  pane,
  nameOf,
}: {
  /** The frame the show would lay. */
  frame: Frame;
  /** The agent the chip shows. */
  pane: string;
  /** A member by the name its header gives it. */
  nameOf(paneId: string): string;
}) {
  return (
    <div className="deck__preview" style={boundaryStyle(frame)} aria-hidden>
      {previewTiles(frame, pane, nameOf).map((tile) => (
        <div key={tile.pane} className={`deck__preview-tile deck__preview-tile--${tile.mark}`} style={tile.style}>
          <span className="deck__preview-name">{tile.name}</span>
        </div>
      ))}
    </div>
  );
}
