import { describe, expect, it } from "vitest";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { Tile } from "../../ipc/generated/arrangement/Tile";
import { deckWith, stepsOn } from "../deckSteps.test-support";
import { previewTiles, showAskOn } from "./showPreview";
import { tileStyle } from "./stageCss";

const MEMBERS = ["pane-1", "pane-2", "pane-3"];

describe("showAskOn", () => {
  it("asks for the team with the hidden member back in its place, and the view it stands in now as was", () => {
    const deck = deckWith({ select: "pane-1", minimized: ["pane-3"] });
    expect(showAskOn(stepsOn(deck), "ws-1", "pane-3")).toEqual({
      team: "team-1",
      members: MEMBERS,
      view: { hidden: [], maximized: null },
      was: { hidden: ["pane-3"], maximized: null },
    });
  });

  it("asks, under a maximize, for the shown member in the maximize", () => {
    // Minimized under pane-1's maximize: it comes into the maximize, on loan
    // to it — the draft keeps its reason, and the frame shows it alone.
    const minimized = deckWith({ select: "pane-1", focus: ["pane-1"], minimized: ["pane-3"] });
    expect(showAskOn(stepsOn(minimized), "ws-1", "pane-3")).toEqual({
      team: "team-1",
      members: MEMBERS,
      view: { hidden: [], maximized: "pane-3" },
      was: { hidden: ["pane-3"], maximized: "pane-1" },
    });
    expect(minimized.getSnapshot().viewByWs["ws-1"]).toMatchObject({ focus: ["pane-3"], minimized: ["pane-3"] });
    // Behind it, with no reason of its own: the same.
    const behind = deckWith({ select: "pane-1", focus: ["pane-1"] });
    expect(showAskOn(stepsOn(behind), "ws-1", "pane-2")).toEqual({
      team: "team-1",
      members: MEMBERS,
      view: { hidden: [], maximized: "pane-2" },
      was: { hidden: [], maximized: "pane-1" },
    });
  });

  it("asks nothing, and takes no step, for a pane or a workspace the deck does not have", () => {
    const deck = deckWith({ minimized: ["pane-3"] });
    const before = deck.getSnapshot();
    expect(showAskOn(stepsOn(deck), "ws-1", "pane-9")).toBeNull();
    expect(showAskOn(stepsOn(deck), "ws-9", "pane-3")).toBeNull();
    expect(deck.getSnapshot()).toBe(before);
  });
});

describe("previewTiles", () => {
  /** A tile of a row of three, from line `from` to line `to` across. */
  const tile = (pane: string, from: number, to: number): Tile => ({
    pane,
    left: { line: from, px: 6 },
    right: { line: to, px: -6 },
    top: { line: 0, px: 0 },
    bottom: { line: 1, px: 0 },
    hole: { widthOf: 1 / 3, widthPx: -14, heightOf: 1, heightPx: -30 },
  });
  const tiles = [tile("pane-1", 0, 2), tile("pane-2", 2, 3), tile("pane-3", 3, 1)];
  /** Three in a row — the box's start and end, then the two boundaries —
   * saying `changed` when given. */
  const frame = (changed?: string[]): Frame => ({
    across: [
      { of: 0, px: 0 },
      { of: 1, px: 0 },
      { of: 1 / 3, px: 0 },
      { of: 2 / 3, px: 0 },
    ],
    down: [
      { of: 0, px: 0 },
      { of: 1, px: 0 },
    ],
    tiles,
    dividers: [],
    corners: [],
    tray: false,
    ...(changed === undefined ? {} : { changed }),
  });
  const names: Record<string, string> = { "pane-1": "lead", "pane-2": "impl-1", "pane-3": "impl-2" };
  const nameOf = (paneId: string) => names[paneId] ?? paneId;

  it("marks the shown member, those whose tiles change, and the rest, each named in its place", () => {
    expect(previewTiles(frame(["pane-2", "pane-3"]), "pane-3", nameOf)).toEqual([
      { pane: "pane-1", name: "lead", style: tileStyle(tiles[0]), mark: "same" },
      { pane: "pane-2", name: "impl-1", style: tileStyle(tiles[1]), mark: "changed" },
      { pane: "pane-3", name: "impl-2", style: tileStyle(tiles[2]), mark: "shown" },
    ]);
  });

  it("changes none but the shown member of a frame that says nothing changes", () => {
    expect(previewTiles(frame(), "pane-2", nameOf).map((t) => t.mark)).toEqual(["same", "shown", "same"]);
    expect(previewTiles(frame([]), "pane-2", nameOf).map((t) => t.mark)).toEqual(["same", "shown", "same"]);
  });
});
