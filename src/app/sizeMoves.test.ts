import { describe, expect, it } from "vitest";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import type { TeamShape } from "../ipc/generated/arrangement/TeamShape";
import { createSizeMoves } from "./sizeMoves";

const OPEN = { kind: "open" } as const;

/** `team`'s shape, its members in `places`. */
const shape = (team: string, places: string[]): TeamShape => ({
  team,
  custom: false,
  places,
  lead: places[0] ?? null,
  offers: { even: OPEN, leadOthers: OPEN, undo: OPEN },
  undo: null,
});

function rig() {
  let snapshot: Snapshot | null = null;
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
      snapshot: () => snapshot,
      subscribe(listener) {
        heard = listener;
        return () => (heard = () => {});
      },
    },
  });
  /** The arrangement publishes `next`. */
  const hear = (next: Snapshot) => {
    snapshot = next;
    heard();
  };
  return { moves, hear, windowMoved: () => windowMoved() };
}

const TEAMS = [shape("team-a", ["pane-1", "pane-2"]), shape("team-b", ["pane-3"])];

describe("what a tile's first size is measured by beyond its ask", () => {
  it("moves a team's tiles with its own shape alone", () => {
    const { moves, hear } = rig();
    hear({ seen: 1, read: true, teams: TEAMS });
    const a = moves.of("team-a");
    const b = moves.of("team-b");
    hear({ seen: 2, read: true, teams: [shape("team-a", ["pane-2", "pane-1"]), TEAMS[1]] });
    expect(moves.of("team-a")).not.toEqual(a);
    expect(moves.of("team-b")).toEqual(b);
  });

  it("moves every tile with whatever no team's shape shows: the window, the shapes' file read, the arrangement's chrome or cell", () => {
    const { moves, hear, windowMoved } = rig();
    hear({ seen: 1, read: false, teams: TEAMS });
    let a = moves.of("team-a");
    let b = moves.of("team-b");
    const movedBoth = () => {
      expect(moves.of("team-a")).not.toEqual(a);
      expect(moves.of("team-b")).not.toEqual(b);
      a = moves.of("team-a");
      b = moves.of("team-b");
    };
    windowMoved();
    movedBoth();
    // The shapes' file read, though no shape moved with it.
    hear({ seen: 1, read: true, teams: TEAMS });
    movedBoth();
    // A state no shape shows: the chrome taken, the cell measured.
    hear({ seen: 2, read: true, teams: TEAMS });
    movedBoth();
  });

  it("hears nothing once disposed", () => {
    const { moves, hear, windowMoved } = rig();
    hear({ seen: 1, read: true, teams: TEAMS });
    const a = moves.of("team-a");
    moves.dispose();
    windowMoved();
    hear({ seen: 2, read: true, teams: [] });
    expect(moves.of("team-a")).toEqual(a);
  });
});
