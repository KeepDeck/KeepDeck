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
    expect(pointer.down(event({ button: 0, buttons: 1, detail: 2 }), false)).toEqual({
      kind: "send",
      pointer: { at: { x: 10, y: 20 }, button: "left", action: "down", clicks: 2, mods: NONE },
      hint: false,
    });
    expect(pointer.down(event({ button: 1, detail: 1 }), false)).toMatchObject({ pointer: { button: "middle", action: "down", clicks: 1 } });
    expect(pointer.down(event({ button: 2, detail: 1 }), false)).toMatchObject({ pointer: { button: "right", action: "down", clicks: 1 } });
    expect(pointer.up(event({ button: 2, detail: 1 }))).toMatchObject({ button: "right", action: "up", clicks: 0 });
  });

  it("sends nothing of a button the terminal takes no press of: back, forward", () => {
    const pointer = createHolePointer();
    expect(pointer.down(event({ button: 3 }), false)).toEqual({ kind: "pass" });
    expect(pointer.up(event({ button: 4 }))).toBeNull();
  });

  it("opens the link under a Cmd-click, and the view hears nothing of it until every button is up", () => {
    const pointer = createHolePointer();
    expect(pointer.down(event({ buttons: 1, metaKey: true, detail: 1 }), true)).toEqual({ kind: "link", at: { x: 10, y: 20 } });
    expect(pointer.move(event({ buttons: 1, metaKey: true }))).toBeNull();
    expect(pointer.up(event({ buttons: 0, metaKey: true }))).toBeNull();
    // Over: the next hover and press are the view's again.
    expect(pointer.move(event())).toMatchObject({ action: "move", button: "none" });
    expect(pointer.down(event({ buttons: 1, detail: 1 }), false).kind).toBe("send");
    // Cmd with another button is no link's.
    expect(pointer.down(event({ button: 2, metaKey: true, detail: 1 }), true)).toMatchObject({ kind: "send", hint: false });
  });

  it("sends a Cmd-press with no link under it to the view, as any press, and its drag", () => {
    const pointer = createHolePointer();
    expect(pointer.down(event({ buttons: 1, metaKey: true, detail: 1 }), false)).toMatchObject({
      kind: "send",
      pointer: { action: "down", button: "left", mods: { meta: true } },
      hint: false,
    });
    expect(pointer.move(event({ buttons: 1, metaKey: true }))).toMatchObject({ action: "move", button: "left" });
    expect(pointer.up(event({ buttons: 0, metaKey: true }))).toMatchObject({ action: "up", button: "left" });
  });

  it("says how to open a link a plain left press falls on, and sends the press all the same", () => {
    const pointer = createHolePointer();
    expect(pointer.down(event({ buttons: 1, detail: 1 }), true)).toMatchObject({ kind: "send", pointer: { action: "down" }, hint: true });
    expect(pointer.down(event({ buttons: 1, detail: 1, shiftKey: true }), true)).toMatchObject({ kind: "send", hint: true });
    expect(pointer.down(event({ buttons: 1, detail: 1 }), false)).toMatchObject({ hint: false });
  });

  it("sends a move with the button it holds, the left first, and none for a hover", () => {
    const pointer = createHolePointer();
    const holding = (buttons: number) => pointer.move(event({ buttons }))?.button;
    expect([holding(0), holding(1), holding(2), holding(4), holding(1 | 2), holding(2 | 4)]).toEqual(["none", "left", "right", "middle", "left", "middle"]);
    expect(pointer.move(event({ at: { x: -4, y: 300 } }))).toEqual({ at: { x: -4, y: 300 }, button: "none", action: "move", clicks: 0, mods: NONE });
  });

  it("moves a pointer that left the hole out of it — past the nearest edge of its box when the point is still inside, over what covers the hole", () => {
    const pointer = createHolePointer();
    const box = { width: 400, height: 200 };
    const left = (x: number, y: number) => pointer.leave(event({ at: { x, y } }), box)?.at;
    expect(left(420, 60)).toEqual({ x: 420, y: 60 });
    expect(left(-3, 60)).toEqual({ x: -3, y: 60 });
    // Onto a bar over the hole's top right: out by the nearest edge.
    expect(left(380, 30)).toEqual({ x: 401, y: 30 });
    expect(left(200, 12)).toEqual({ x: 200, y: -1 });
    expect(left(5, 100)).toEqual({ x: -1, y: 100 });
    expect(left(200, 190)).toEqual({ x: 200, y: 201 });
    expect(pointer.leave(event({ at: { x: 380, y: 30 }, buttons: 1 }), box)).toMatchObject({ action: "move", button: "left" });
  });

  it("names the modifiers held, Cmd as meta and Option as alt", () => {
    const pointer = createHolePointer();
    expect(pointer.down(event({ shiftKey: true, altKey: true }), false)).toMatchObject({ pointer: { mods: { shift: true, alt: true, ctrl: false, meta: false } } });
    expect(pointer.move(event({ ctrlKey: true, metaKey: true }))?.mods).toEqual({ shift: false, alt: false, ctrl: true, meta: true });
  });

  it("releases a press whose release is lost where the pointer was last, once, and none after a release", () => {
    const pointer = createHolePointer();
    pointer.down(event({ button: 2, buttons: 2, detail: 1 }), false);
    expect(pointer.lost(event({ button: -1, at: { x: 30, y: 40 } }))).toEqual({ at: { x: 30, y: 40 }, button: "right", action: "up", clicks: 0, mods: NONE });
    expect(pointer.lost(event({ button: -1 }))).toBeNull();
    // A press released as usual leaves nothing lost — the capture goes after it.
    pointer.down(event({ buttons: 1, detail: 1 }), false);
    pointer.up(event({ buttons: 0 }));
    expect(pointer.lost(event({ button: -1 }))).toBeNull();
    // Nor does a Cmd-click that opened a link, which the view never heard.
    pointer.down(event({ buttons: 1, metaKey: true, detail: 1 }), true);
    expect(pointer.lost(event({ button: -1 }))).toBeNull();
    expect(pointer.move(event({ buttons: 1 }))).toMatchObject({ action: "move", button: "left" });
  });
});
