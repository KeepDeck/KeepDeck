import { describe, expect, it } from "vitest";
import type { CursorKind } from "../../ipc/generated/terminal/CursorKind";
import { pointerCursor } from "./pointerCursor";

describe("pointerCursor — the CSS cursor of what a view says the pointer shows", () => {
  it("maps each kind to its CSS cursor", () => {
    const kinds: CursorKind[] = ["text", "pointer", "default", "crosshair"];
    expect(kinds.map(pointerCursor)).toEqual(["text", "pointer", "default", "crosshair"]);
  });
});
