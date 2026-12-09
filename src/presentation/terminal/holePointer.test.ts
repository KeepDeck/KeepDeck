import { describe, expect, it } from "vitest";
import { createHolePointer, type PointerEventFields } from "./holePointer";

const NONE = { shift: false, alt: false, ctrl: false, meta: false };

/** A mouse event over a hole at (10, 20), nothing held. */
const event = (over: Partial<PointerEventFields> = {}): PointerEventFields => ({
  at: { x: 10, y: 20 },
  button: 0,
  buttons: 0,
  detail: 0,
  shiftKey: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  ...over,
});

describe("createHolePointer — what a hole's pointer sends its view", () => {
  it("sends a press of each button with its clicks in a row, and its release", () => {
    const pointer = createHolePointer();
    expect(pointer.down(event({ button: 0, buttons: 1, detail: 2 }))).toEqual({ at: { x: 10, y: 20 }, button: "left", action: "down", clicks: 2, mods: NONE });
    expect(pointer.down(event({ button: 1, detail: 1 }))).toMatchObject({ button: "middle", action: "down", clicks: 1 });
    expect(pointer.down(event({ button: 2, detail: 1 }))).toMatchObject({ button: "right", action: "down", clicks: 1 });
    expect(pointer.up(event({ button: 2, detail: 1 }))).toMatchObject({ button: "right", action: "up", clicks: 0 });
  });

  it("sends nothing of a button the terminal takes no press of: back, forward", () => {
    const pointer = createHolePointer();
    expect(pointer.down(event({ button: 3 }))).toBeNull();
    expect(pointer.up(event({ button: 4 }))).toBeNull();
  });

  it("sends a move with the button it holds, the left first, and none for a hover", () => {
    const pointer = createHolePointer();
    const holding = (buttons: number) => pointer.move(event({ buttons }))?.button;
    expect([holding(0), holding(1), holding(2), holding(4), holding(1 | 2), holding(2 | 4)]).toEqual(["none", "left", "right", "middle", "left", "middle"]);
    expect(pointer.move(event({ at: { x: -4, y: 300 } }))).toEqual({ at: { x: -4, y: 300 }, button: "none", action: "move", clicks: 0, mods: NONE });
  });

  it("names the modifiers held, Cmd as meta and Option as alt", () => {
    const pointer = createHolePointer();
    expect(pointer.down(event({ shiftKey: true, altKey: true }))?.mods).toEqual({ shift: true, alt: true, ctrl: false, meta: false });
    expect(pointer.move(event({ ctrlKey: true, metaKey: true }))?.mods).toEqual({ shift: false, alt: false, ctrl: true, meta: true });
  });
});
