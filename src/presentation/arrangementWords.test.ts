import { describe, expect, it } from "vitest";
import type { Refusal } from "../ipc/generated/arrangement/Refusal";
import {
  changeText,
  frameFaultText,
  minimizeRefusalText,
  NO_ANSWER,
  SHAPE_WORDS,
  shapeRefusalText,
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
    ]);
    expect(new Set(said).size).toBe(said.length);
  });

  it("name the bound lead + others holds as the machine's code carries it, never one of their own", () => {
    expect(shapeRefusalText({ kind: "tooFew", least: 3 })).toBe("Needs 3 agents or more.");
    expect(shapeRefusalText({ kind: "tooMany", most: 9 })).toBe("Works for up to 9 agents.");
  });

  it("name the items of a team's ⋯", () => {
    expect(SHAPE_WORDS.evenGrid).toBe("Even grid");
    expect(SHAPE_WORDS.leadOthers("lead")).toBe("lead + others");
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

    it("says lead + others by its lead's name, or as Lead + others once the lead has none to give", () => {
      expect(changeText({ kind: "leadOthers", lead: "pane-1" }, nameOf)).toBe("lead + others");
      expect(changeText({ kind: "leadOthers", lead: "pane-9" }, nameOf)).toBe("Lead + others");
    });

    it("says a minimize by the one agent's name, else by how many", () => {
      expect(changeText({ kind: "minimized", panes: ["pane-2"] }, nameOf)).toBe("Minimized impl-1");
      expect(changeText({ kind: "minimized", panes: ["pane-1", "pane-2"] }, nameOf)).toBe("Minimized 2 agents");
      expect(changeText({ kind: "minimized", panes: ["pane-9"] }, nameOf)).toBe("Minimized 1 agent");
    });

    it("says a divider dragged or double-clicked as Resized, on the plaque and in its ⋯", () => {
      expect(changeText({ kind: "resized" }, nameOf)).toBe("Resized");
      expect(SHAPE_WORDS.undoOf(changeText({ kind: "resized" }, nameOf))).toBe("Undo Resized");
    });
  });
});
