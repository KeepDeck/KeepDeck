import { describe, expect, it } from "vitest";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import type { PaneExitView } from "../paneExitView";
import { holeForm } from "./holeForm";

/** A tile's hole as a form of the stage's area. */
const FORM: HoleForm = { widthOf: 0.5, widthPx: -11, heightOf: 1, heightPx: -36 };

/** The exit strip of a program that ended. */
const STRIP: PaneExitView = { title: "Agent exited", detail: "exit code 0", actions: [], alerts: [] };

describe("holeForm", () => {
  it("counts a tile's hole by its tile's form, as the frame gives it, while no exit strip stands", () => {
    expect(holeForm(FORM, null)).toBe(FORM);
  });

  it("counts the hole by its box while the exit strip stands under the terminal: the strip covers none of the last output", () => {
    expect(holeForm(FORM, STRIP)).toBeNull();
  });

  it("gives no form to a pane with no tile", () => {
    expect(holeForm(null, null)).toBeNull();
    expect(holeForm(null, STRIP)).toBeNull();
  });
});
