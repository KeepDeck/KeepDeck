import { describe, expect, it } from "vitest";
import type { ProjectView } from "../../domain/deck";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import type { Pressed } from "../../ipc/generated/arrangement/Pressed";
import type { Track } from "../../ipc/generated/arrangement/Track";
import type { Way } from "../../ipc/generated/arrangement/Way";
import { deckWith } from "../deckSteps.test-support";
import { afterSides, minimizedAsk, minimizeOn, minimizeRefusal, type MinimizeSteps } from "./minimize";

const ask = (members: string[], hidden: string[] = [], maximized: string | null = null): FrameAsk => ({
  team: "team-1",
  members,
  view: { hidden, maximized },
});

const LAST_VISIBLE = { kind: "lastVisible" } as const;

describe("minimizeRefusal", () => {
  it("refuses the last member on the grid, whoever else is off it", () => {
    expect(minimizeRefusal(ask(["pane-1"]))).toEqual(LAST_VISIBLE);
    expect(minimizeRefusal(ask(["pane-1", "pane-2", "pane-3"], ["pane-1", "pane-3"]))).toEqual(LAST_VISIBLE);
    expect(minimizeRefusal(ask(["pane-1", "pane-2"], ["pane-1", "pane-2"]))).toEqual(LAST_VISIBLE);
  });

  it("refuses nothing while two or more are on the grid", () => {
    expect(minimizeRefusal(ask(["pane-1", "pane-2"]))).toBeNull();
    expect(minimizeRefusal(ask(["pane-1", "pane-2", "pane-3"], ["pane-3"]))).toBeNull();
  });

  it("refuses a maximized member nothing while the others stand on the grid behind it", () => {
    expect(minimizeRefusal(ask(["pane-1", "pane-2"], [], "pane-1"))).toBeNull();
    expect(minimizeRefusal(ask(["pane-1", "pane-2", "pane-3"], ["pane-3"], "pane-2"))).toBeNull();
  });
});

describe("minimizedAsk", () => {
  it("asks the same team, its members and its maximize as they stand, with the panes off the grid", () => {
    const asked = ask(["pane-1", "pane-2", "pane-3", "pane-4"], ["pane-4"]);

    expect(minimizedAsk(asked, ["pane-2", "pane-3"])).toEqual({
      team: "team-1",
      members: ["pane-1", "pane-2", "pane-3", "pane-4"],
      view: { hidden: ["pane-4", "pane-2", "pane-3"], maximized: null },
    });
  });

  it("hides a pane hidden already once, and leaves the ask it was made from as it was", () => {
    const asked = ask(["pane-1", "pane-2", "pane-3"], ["pane-3"]);

    expect(minimizedAsk(asked, ["pane-3", "pane-2"]).view.hidden).toEqual(["pane-3", "pane-2"]);
    expect(asked.view.hidden).toEqual(["pane-3"]);
  });
});

describe("afterSides", () => {
  /** A way toward `side`: what a release past it minimizes is all it is
   * read for. */
  const way = (side: string[]): Way => ({ pieces: [{ from: 0, at: 0, rate: 1 }], stop: null, least: 100, past: 124, side, holders: side, equal: [] });
  /** A track whose ways go toward `before` and `after`. */
  const track = (axis: Track["axis"], before: string[], after: string[]): Track => ({
    rev: 3,
    axis,
    line: { of: 0.5, px: -3 },
    riders: [],
    inner: [],
    innerDividers: [],
    moving: [{ before: before[0], after: after[0] }],
    before: way(before),
    after: way(after),
    grids: [],
  });

  it("gives a divider's sides in the order its picture keeps their frames: before it, then after it", () => {
    expect(afterSides({ kind: "divider", ...track("across", ["pane-1"], ["pane-2", "pane-3"]) })).toEqual([["pane-1"], ["pane-2", "pane-3"]]);
  });

  it("gives a corner's sides as its entries past the least sizes give them, in their order, not its tracks' ways", () => {
    const corner: Pressed = {
      kind: "corner",
      rev: 3,
      across: track("across", ["pane-1"], ["pane-2", "pane-3"]),
      down: track("down", ["pane-2"], ["pane-3"]),
      past: [
        { across: "after", down: null, side: ["pane-2", "pane-3"] },
        { across: null, down: "before", side: ["pane-2"] },
        { across: "before", down: "after", side: ["pane-1", "pane-3"] },
      ],
    };
    expect(afterSides(corner)).toEqual([["pane-2", "pane-3"], ["pane-2"], ["pane-1", "pane-3"]]);
  });
});

/** Steps over ws-1's deck as `view` leaves it (deckWith: pane-1..3 on
 * team-1, open), and the panes a minimize step was asked for, in order — a
 * spotlight or a selection is asked of none of these. */
function minimizing(view: ProjectView = {}, apart = false): { steps: MinimizeSteps; asked: string[] } {
  const deck = deckWith(view, apart);
  const asked: string[] = [];
  const unasked = (step: string) => () => {
    throw new Error(`no ${step} is asked`);
  };
  return {
    steps: { getSnapshot: deck.getSnapshot, minimize: (projectId, paneId) => asked.push(`${projectId}/${paneId}`), spotlight: unasked("spotlight"), selectPane: unasked("selection") },
    asked,
  };
}

describe("minimizeOn", () => {
  it("minimizes a member while others stand on its grid — once", () => {
    const { steps, asked } = minimizing();

    expect(minimizeOn(steps, "ws-1", "pane-2")).toBeNull();
    expect(asked).toEqual(["ws-1/pane-2"]);
  });

  it("minimizes the maximized member: the others stand on the grid behind it", () => {
    const { steps, asked } = minimizing({ focus: ["pane-1"], minimized: ["pane-3"] });

    expect(minimizeOn(steps, "ws-1", "pane-1")).toBeNull();
    expect(asked).toEqual(["ws-1/pane-1"]);
  });

  it("refuses the last member on its grid and asks for nothing", () => {
    const { steps, asked } = minimizing({ minimized: ["pane-1"], suspendedTray: ["pane-3"] });

    expect(minimizeOn(steps, "ws-1", "pane-2")).toEqual(LAST_VISIBLE);
    expect(asked).toEqual([]);
  });

  it("counts the member's own team's grid: a team of one is its last, whatever stands on the other", () => {
    // pane-2 alone on team-2; team-1 (pane-1, pane-3) is the open one.
    const { steps, asked } = minimizing({}, true);

    expect(minimizeOn(steps, "ws-1", "pane-2")).toEqual(LAST_VISIBLE);
    expect(asked).toEqual([]);
  });

  it.each<[string, ProjectView]>([
    ["minimized", { minimized: ["pane-2"] }],
    ["asleep in the tray", { suspendedTray: ["pane-2"] }],
  ])("asks for nothing of a member off the grid already (%s), and refuses nothing", (_, view) => {
    const { steps, asked } = minimizing(view);

    expect(minimizeOn(steps, "ws-1", "pane-2")).toBeNull();
    expect(asked).toEqual([]);
  });

  it("asks for nothing of a pane or a project the deck does not have", () => {
    const { steps, asked } = minimizing();

    expect(minimizeOn(steps, "ws-1", "pane-9")).toBeNull();
    expect(minimizeOn(steps, "ws-9", "pane-2")).toBeNull();
    expect(asked).toEqual([]);
  });
});
