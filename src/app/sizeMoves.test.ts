import { describe, expect, it } from "vitest";
import { createSizeMoves } from "./sizeMoves";

function rig() {
  let windowMoved = () => {};
  let heard = () => {};
  const moves = createSizeMoves({
    window: {
      subscribe(listener) {
        windowMoved = listener;
        return () => (windowMoved = () => {});
      },
    },
    arrangement: {
      subscribe(listener) {
        heard = listener;
        return () => (heard = () => {});
      },
    },
  });
  return { moves, hear: () => heard(), windowMoved: () => windowMoved() };
}

describe("what a tile's first size is measured by beyond its ask", () => {
  it("moves with the window and with every state of the arrangement — one that also moved a team's shape included", () => {
    const { moves, hear, windowMoved } = rig();
    let last = moves.current();
    const moved = () => {
      expect(moves.current()).not.toBe(last);
      last = moves.current();
    };
    windowMoved();
    moved();
    // A state that moved one team's shape can carry the cell measured
    // with it: the snapshot does not tell the two apart.
    hear();
    moved();
    hear();
    moved();
  });

  it("hears nothing once disposed", () => {
    const { moves, hear, windowMoved } = rig();
    hear();
    const last = moves.current();
    moves.dispose();
    windowMoved();
    hear();
    expect(moves.current()).toBe(last);
  });
});
