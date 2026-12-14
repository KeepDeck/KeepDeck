import { describe, expect, it } from "vitest";
import type { Refusal } from "../ipc/generated/arrangement/Refusal";
import { frameFaultText, minimizeRefusalText, NO_ANSWER, SHAPE_WORDS, shapeRefusalText, type FrameFaultCode } from "./arrangementWords";
import { hintOfShape, hintView, takenDownBy, type Hint, type PersonInput } from "./hints";

/** The names a workspace's panes go by, as the deck names them: none for a
 * pane it does not have. */
const NAMES: Record<string, Record<string, string>> = { "ws-1": { "pane-1": "lead", "pane-2": "impl-1" } };
const nameOf = (workspaceId: string, paneId: string) => NAMES[workspaceId]?.[paneId] ?? null;

const PLAQUE: Hint = { kind: "shaped", workspaceId: "ws-1", team: "team-1", step: { kind: "evenGrid" } };
const STAGE_FAILED: Hint = { kind: "stageFailed", fault: { kind: "unreachable" } };
const REFUSED: Hint = { kind: "shapeRefused", refusal: { kind: "nothingToUndo" } };
const UNANSWERED: Hint = { kind: "shapeUnanswered" };
const MINIMIZE_REFUSED: Hint = { kind: "minimizeRefused", refusal: { kind: "lastVisible" } };

describe("a hint's words", () => {
  it("say a view's action the frames kept back as the layout's words for its fault, with no Undo", () => {
    const faults: FrameFaultCode[] = [{ kind: "refused", why: { kind: "noChrome" } }, { kind: "unreachable" }];
    for (const fault of faults) {
      expect(hintView({ kind: "stageFailed", fault }, nameOf)).toEqual({ text: frameFaultText(fault), undo: null });
    }
  });

  it("say the plaque as the change its Undo takes back — the lead by the name its workspace gives it — with an Undo", () => {
    const shaped = (workspaceId: string, lead: string): Hint => ({ kind: "shaped", workspaceId, team: "team-1", step: { kind: "leadOthers", lead } });
    const led = shaped("ws-1", "pane-1");
    expect(hintView(led, nameOf)).toEqual({ text: "lead + others ·", undo: { label: "Undo", plaque: led } });
    // The name is the plaque's workspace's: the same pane id elsewhere is
    // none, and a lead with no name is the lead.
    const elsewhere = shaped("ws-2", "pane-1");
    expect(hintView(elsewhere, nameOf)).toEqual({ text: "Lead + others ·", undo: { label: "Undo", plaque: elsewhere } });
    expect(hintView(PLAQUE, nameOf)).toEqual({ text: "Even grid ·", undo: { label: "Undo", plaque: PLAQUE } });
  });

  it("say an item the machine refused in its code's words, and one with no answer as no answer, neither with an Undo", () => {
    const refusals: Refusal[] = [
      { kind: "notRead" },
      { kind: "alreadyEven" },
      { kind: "nothingToUndo" },
      { kind: "noLead" },
      { kind: "tooFew", least: 2 },
      { kind: "tooMany", most: 7 },
    ];
    for (const refusal of refusals) {
      expect(hintView({ kind: "shapeRefused", refusal }, nameOf)).toEqual({ text: shapeRefusalText(refusal), undo: null });
    }
    expect(hintView(UNANSWERED, nameOf)).toEqual({ text: NO_ANSWER, undo: null });
  });

  it("say a minimize refused in the words of its refusal — the ones its header menu's greyed item says — with no Undo", () => {
    expect(hintView(MINIMIZE_REFUSED, nameOf)).toEqual({ text: minimizeRefusalText({ kind: "lastVisible" }), undo: null });
  });
});

describe("the hint an item of a team's shape ends in", () => {
  it("is the plaque of the team for a shape applied, with what its Undo takes back", () => {
    expect(hintOfShape("ws-1", "team-1", { kind: "done", outcome: { kind: "applied", step: { kind: "leadOthers", lead: "pane-1" } } })).toEqual({
      kind: "shaped",
      workspaceId: "ws-1",
      team: "team-1",
      step: { kind: "leadOthers", lead: "pane-1" },
    });
  });

  it("is none for a divider's resize applied: what it changed stands under the hand, its Undo in the team's ⋯", () => {
    expect(hintOfShape("ws-1", "team-1", { kind: "done", outcome: { kind: "applied", step: { kind: "resized" } } })).toBeNull();
    // A release past the minimum is the plaque still: a member left the grid.
    expect(hintOfShape("ws-1", "team-1", { kind: "done", outcome: { kind: "applied", step: { kind: "minimized", panes: ["pane-2"] } } })).toEqual({
      kind: "shaped",
      workspaceId: "ws-1",
      team: "team-1",
      step: { kind: "minimized", panes: ["pane-2"] },
    });
  });

  it("is the machine's refusal for one it refused", () => {
    expect(hintOfShape("ws-1", "team-1", { kind: "refused", refusal: { kind: "nothingToUndo" } })).toEqual(REFUSED);
  });

  it("is no answer for one whose ask got none", () => {
    expect(hintOfShape("ws-1", "team-1", { kind: "unanswered" })).toEqual(UNANSWERED);
  });

  it("is, on the frames' fault, the shape changed but not shown after a shape applied or taken back — and nothing changed after one unchanged", () => {
    const fault = { kind: "refused", why: { kind: "noChrome" } } as const;
    const applied = { kind: "applied", step: { kind: "evenGrid" } } as const;
    expect(hintOfShape("ws-1", "team-1", { kind: "failed", fault, outcome: applied })).toEqual({ kind: "shapeUnshown" });
    expect(hintOfShape("ws-1", "team-1", { kind: "failed", fault, outcome: { kind: "undone", unhide: [] } })).toEqual({ kind: "shapeUnshown" });
    expect(hintOfShape("ws-1", "team-1", { kind: "failed", fault: { kind: "unreachable" }, outcome: { kind: "unchanged" } })).toEqual({
      kind: "stageFailed",
      fault: { kind: "unreachable" },
    });
    expect(hintView({ kind: "shapeUnshown" }, () => null)).toEqual({ text: SHAPE_WORDS.unshown, undo: null });
    expect(takenDownBy({ kind: "shapeUnshown" }, { kind: "key", meta: false })).toBe(false);
  });

  it("is nothing for a shape unchanged or undone, or once the runtime is gone", () => {
    expect(hintOfShape("ws-1", "team-1", { kind: "done", outcome: { kind: "unchanged" } })).toBeNull();
    expect(hintOfShape("ws-1", "team-1", { kind: "done", outcome: { kind: "undone", unhide: ["pane-2"] } })).toBeNull();
    expect(hintOfShape("ws-1", "team-1", { kind: "gone" })).toBeNull();
  });
});

describe("what of the person's input takes a hint down", () => {
  const KEY: PersonInput = { kind: "key", meta: false };
  const CMD_KEY: PersonInput = { kind: "key", meta: true };
  const TEXT: PersonInput = { kind: "text" };

  it("takes the plaque down with any key the agent gets but a Cmd chord, and with text", () => {
    expect([KEY, TEXT, CMD_KEY].map((input) => takenDownBy(PLAQUE, input))).toEqual([true, true, false]);
  });

  it("takes no other hint down", () => {
    for (const hint of [STAGE_FAILED, REFUSED, UNANSWERED, MINIMIZE_REFUSED]) {
      expect([KEY, TEXT, CMD_KEY].map((input) => takenDownBy(hint, input)), hint.kind).toEqual([false, false, false]);
    }
  });
});
