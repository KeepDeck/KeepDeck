import { describe, expect, it } from "vitest";
import { snippetParts } from "./snippetParts";

describe("a piece of a session's text", () => {
  it("is split at what the index marked, and at nothing of the text's own", () => {
    expect(snippetParts("…the fix [\u0002task-12\u0003] is in…")).toEqual([
      { text: "…the fix [", hit: false },
      { text: "task-12", hit: true },
      { text: "] is in…", hit: false },
    ]);
  });

  it("marks every match, one at its start and one at its end too", () => {
    expect(snippetParts("\u0002auth\u0003 before \u0002auth\u0003")).toEqual([
      { text: "auth", hit: true },
      { text: " before ", hit: false },
      { text: "auth", hit: true },
    ]);
  });

  it("is itself when nothing is marked, and nothing when there is no text", () => {
    expect(snippetParts("no match [here]")).toEqual([{ text: "no match [here]", hit: false }]);
    expect(snippetParts("")).toEqual([]);
  });
});
