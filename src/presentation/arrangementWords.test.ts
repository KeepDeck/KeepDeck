import { describe, expect, it } from "vitest";
import type { Refusal } from "../ipc/generated/arrangement/Refusal";
import {
  changeText,
  CORNER_WORDS,
  DIVIDER_WORDS,
  frameFaultText,
  gridText,
  leastText,
  minimizeRefusalText,
  MOVE_WORDS,
  NO_ANSWER,
  pastText,
  SHAPE_WORDS,
  shapeRefusalText,
  stopText,
  type FrameFaultCode,
} from "./arrangementWords";

const refused: FrameFaultCode = { kind: "refused", why: { kind: "noChrome" } };
const unreachable: FrameFaultCode = { kind: "unreachable" };

describe("the stage's layout words", () => {
  it("say each way the frames do not come in a sentence of its own", () => {
    const said = [refused, unreachable].map(frameFaultText);
    expect(said.every((text) => text.trim().length > 0)).toBe(true);
    expect(new Set(said).size).toBe(said.length);
  });

  it("say no code: the code goes to the log, and no answer points there", () => {
    for (const fault of [refused, unreachable]) {
      expect(frameFaultText(fault)).not.toMatch(/noChrome|unreachable|refused|undefined/);
    }
    expect(frameFaultText(unreachable)).toMatch(/log/);
  });

  it("say no answer from the frames in the one sentence every door of the layout says it in", () => {
    expect(frameFaultText(unreachable)).toBe(NO_ANSWER);
  });
});

describe("the words of a minimize refused", () => {
  it("say the last agent on the stage stays, in a sentence of their own", () => {
    expect(minimizeRefusalText({ kind: "lastVisible" })).toBe("Can't minimize the last agent on the stage.");
  });
});

/** Every code the machine refuses a shape's item with — keyed by its kind,
 * so a new code does not compile here until it is listed. */
const EVERY_REFUSAL: { [K in Refusal["kind"]]: Extract<Refusal, { kind: K }> } = {
  notRead: { kind: "notRead" },
  alreadyEven: { kind: "alreadyEven" },
  nothingToUndo: { kind: "nothingToUndo" },
  noLead: { kind: "noLead" },
  tooFew: { kind: "tooFew", least: 2 },
  tooMany: { kind: "tooMany", most: 7 },
  noRoom: { kind: "noRoom" },
  pairGone: { kind: "pairGone" },
};

describe("a team's shape words", () => {
  it("say why each item is refused, by its code", () => {
    const said = Object.values(EVERY_REFUSAL).map(shapeRefusalText);
    expect(said).toEqual([
      "The layout is not ready yet.",
      "Already an even grid",
      "Nothing to undo",
      "This team has no lead.",
      "Needs 2 agents or more.",
      "Works for up to 7 agents.",
      "No room",
      "That agent is no longer on this team's grid.",
    ]);
    expect(new Set(said).size).toBe(said.length);
  });

  it("name the bound lead + others holds as the machine's code carries it, never one of their own", () => {
    expect(shapeRefusalText({ kind: "tooFew", least: 3 })).toBe("Needs 3 agents or more.");
    expect(shapeRefusalText({ kind: "tooMany", most: 9 })).toBe("Works for up to 9 agents.");
  });

  it("name the items of a team's ⋯", () => {
    expect(SHAPE_WORDS.evenGrid).toBe("Even grid");
    expect(SHAPE_WORDS.leadOthers).toBe("Lead + others");
    expect(SHAPE_WORDS.undo).toBe("Undo");
    expect(SHAPE_WORDS.undoOf("Even grid")).toBe("Undo Even grid");
  });

  it("say a shape the stage could not show changed — not that nothing did", () => {
    expect(SHAPE_WORDS.unshown).toBe("The layout changed, but the stage could not show it yet. KeepDeck's log says why.");
    expect(SHAPE_WORDS.unshown).not.toBe(NO_ANSWER);
  });

  describe("changeText", () => {
    const names: Record<string, string> = { "pane-1": "lead", "pane-2": "impl-1" };
    const nameOf = (paneId: string): string | null => names[paneId] ?? null;

    it("says the even grid as its item says it", () => {
      expect(changeText({ kind: "evenGrid" }, nameOf)).toBe("Even grid");
    });

    it("says lead + others as its item says it, never by its lead's pane's name — a terminal's title, maybe", () => {
      expect(changeText({ kind: "leadOthers", lead: "pane-1" }, nameOf)).toBe("Lead + others");
      expect(changeText({ kind: "leadOthers", lead: "pane-9" }, nameOf)).toBe("Lead + others");
    });

    it("says a minimize by the one agent's name, else by how many", () => {
      expect(changeText({ kind: "minimized", panes: ["pane-2"] }, nameOf)).toBe("Minimized impl-1");
      expect(changeText({ kind: "minimized", panes: ["pane-1", "pane-2"] }, nameOf)).toBe("Minimized 2 agents");
      expect(changeText({ kind: "minimized", panes: ["pane-9"] }, nameOf)).toBe("Minimized 1 agent");
    });

    it("says a divider dragged or double-clicked as Resized, in the team's ⋯ — a resize puts up no plaque", () => {
      expect(changeText({ kind: "resized" }, nameOf)).toBe("Resized");
      expect(SHAPE_WORDS.undoOf(changeText({ kind: "resized" }, nameOf))).toBe("Undo Resized");
    });

    it("says a tile moved by its header as Moved beside another, Swapped trading places, in the team's ⋯ — a move puts up no plaque", () => {
      expect(changeText({ kind: "moved", pane: "pane-2" }, nameOf)).toBe("Moved");
      expect(SHAPE_WORDS.undoOf(changeText({ kind: "moved", pane: "pane-2" }, nameOf))).toBe("Undo Moved");
      expect(changeText({ kind: "swapped", pane: "pane-2" }, nameOf)).toBe("Swapped");
      expect(SHAPE_WORDS.undoOf(changeText({ kind: "swapped", pane: "pane-9" }, nameOf))).toBe("Undo Swapped");
    });
  });
});

describe("a divider's words", () => {
  const names: Record<string, string> = { "pane-1": "lead", "pane-5": "analyst" };
  const nameOf = (paneId: string): string | null => names[paneId] ?? null;

  it("give its handle the hint the plan words", () => {
    expect(DIVIDER_WORDS.hint).toBe(
      "Drag to resize · past the smallest size: minimize · double-click: equal sizes · ⌥-drag: this segment only",
    );
  });

  it("say a tile's grid as columns×rows", () => {
    expect(gridText({ cols: 130, rows: 52 })).toBe("130×52");
    expect(gridText({ cols: 67, rows: 4 })).toBe("67×4");
  });

  it("say the stop by the tile's own count, in columns across and rows down", () => {
    expect(stopText("across", 40)).toBe("40 columns · push to go narrower");
    expect(stopText("down", 8)).toBe("8 rows · push to go shorter");
    expect(stopText("across", 41)).toBe("41 columns · push to go narrower");
  });

  it("say the least size by the tile's own count, in columns across and rows down", () => {
    expect(leastText("across", 20)).toBe("20 columns · drag on to minimize");
    expect(leastText("down", 4)).toBe("4 rows · drag on to minimize");
    // A side at its least size or below at the press says its real count.
    expect(leastText("across", 12)).toBe("12 columns · drag on to minimize");
    expect(leastText("down", 1)).toBe("1 row · drag on to minimize");
  });

  it("say what a release past the least size minimizes: the one by its name, else by how many", () => {
    expect(pastText(["pane-5"], nameOf)).toBe("Release to minimize analyst");
    expect(pastText(["pane-1", "pane-2", "pane-3", "pane-5"], nameOf)).toBe("Release to minimize 4 agents");
    expect(pastText(["pane-9"], nameOf)).toBe("Release to minimize 1 agent");
  });

  it("name what a release minimizes as the plaque after it does", () => {
    for (const panes of [["pane-5"], ["pane-1", "pane-5"], ["pane-9"]]) {
      expect(pastText(panes, nameOf).replace("Release to minimize", "Minimized")).toBe(
        changeText({ kind: "minimized", panes }, nameOf),
      );
    }
  });
});

describe("a corner's words", () => {
  it("give its handle the hint the plan words", () => {
    expect(CORNER_WORDS.hint).toBe(
      "Drag to resize both ways · past the smallest size: minimize · double-click: equal sizes both ways · ⌥-drag: these segments only",
    );
  });
});

describe("a moved tile's words", () => {
  it("say a tile a release lays anew by its name and the grid it holds where it lands, as a divider's label says a grid", () => {
    expect(MOVE_WORDS.landed("impl-2", { cols: 33, rows: 15 })).toBe("impl-2 33×15");
    expect(MOVE_WORDS.landed("lead", { cols: 102, rows: 52 })).toBe(`lead ${gridText({ cols: 102, rows: 52 })}`);
  });

  it("say a target with no room as the plan words it", () => {
    expect(MOVE_WORDS.noRoom).toBe("No room");
  });

  it("say no room on the target in the words the machine's refusal of that release says", () => {
    expect(shapeRefusalText({ kind: "noRoom" })).toBe(MOVE_WORDS.noRoom);
  });
});
