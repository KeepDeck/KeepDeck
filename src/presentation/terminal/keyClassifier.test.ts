import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import type { Press } from "../../ipc/generated/terminal/Press";
import { isFindChord } from "../chords";
import { createKeyClassifier, isCopyChord, type KeyEventFields, type KeyVerdict } from "./keyClassifier";

/** A row of keepdeck-vt's key table: a physical key with the modifiers
 * held, the keydown WebKit gives the page and the `charCode` of the
 * keypress after it (none: no keypress), the press the terminal's encoder
 * reads, and today's bytes (none: nothing sent). */
interface Row {
  layout: string;
  code: string;
  shift: boolean;
  alt: boolean;
  ctrl: boolean;
  meta: boolean;
  event: { key: string; keyCode: number; charCode: number | null };
  press: Press;
  today: string | null;
}

const table = join(__dirname, "../../../crates/keepdeck-vt/tests/conformance/keys.json");
/** The table's rows, as keepdeck-vt's generator writes them. */
function tableRows(): Row[] {
  const parsed: unknown = JSON.parse(readFileSync(table, "utf8"));
  const read: unknown = typeof parsed === "object" && parsed !== null ? Reflect.get(parsed, "rows") : null;
  if (!Array.isArray(read)) throw new Error("keys.json holds no rows");
  return read.map((row: Row) => row);
}
const rows = tableRows();

function event(row: Row, fields: Partial<KeyEventFields> = {}): KeyEventFields {
  return {
    code: row.code,
    key: row.event.key,
    keyCode: row.event.keyCode,
    charCode: 0,
    shiftKey: row.shift,
    altKey: row.alt,
    ctrlKey: row.ctrl,
    metaKey: row.meta,
    isComposing: false,
    ...fields,
  };
}

/** What a row's key does on a hole whose view selects nothing: its keydown,
 * and its keypress when the keydown waits for one and WebKit sends one. */
function pressed(row: Row): { keydown: KeyVerdict; keypress: KeyVerdict | null } {
  const classifier = createKeyClassifier();
  const keydown = classifier.keydown(event(row), false);
  const charCode = row.event.charCode;
  const keypress = keydown.kind === "await" && charCode !== null ? classifier.keypress(event(row, { charCode })) : null;
  return { keydown, keypress };
}

/** Cmd+A with nothing else held, the select all. */
const selectsAll = (row: Row) => row.code === "KeyA" && row.meta && !row.shift && !row.alt && !row.ctrl;
/** Cmd+F with nothing else held, the find. */
const finds = (row: Row) => row.code === "KeyF" && row.meta && !row.shift && !row.alt && !row.ctrl;

const place = (row: Row) => `${row.layout} ${row.code}${row.shift ? " shift" : ""}${row.alt ? " alt" : ""}${row.ctrl ? " ctrl" : ""}${row.meta ? " meta" : ""}`;

describe("the hole's key classifier", () => {
  /** ABC's A, nothing held. */
  const a: Row = rows.find((row) => row.layout === "abc" && row.code === "KeyA" && !row.shift && !row.alt && !row.ctrl && !row.meta) ?? rows[0];

  it("hands the terminal every key of ABC and Russian, with Option and every modifier, as the press that gives today's bytes", () => {
    expect(rows.length).toBeGreaterThan(2_500);
    for (const row of rows) {
      const { keydown, keypress } = pressed(row);
      const sent = keypress ?? keydown;
      if (sent.kind !== "send") {
        // A key that sends nothing today may be let through.
        expect(row.today, `${place(row)} is sent today`).toBeNull();
        continue;
      }
      expect(sent.press, place(row)).toEqual(row.press);
    }
  });

  it("sends a named key from its keydown and cancels it", () => {
    for (const row of rows.filter((candidate) => candidate.press.key !== "Char")) {
      expect(pressed(row), place(row)).toEqual({ keydown: { kind: "send", press: row.press, cancel: true }, keypress: null });
    }
  });

  it("sends a character key with Ctrl and no Cmd from its keydown, cancelled, and one with Cmd uncancelled, Ctrl or not", () => {
    const ctrl = rows.filter((row) => row.press.key === "Char" && row.ctrl && !row.meta);
    const cmd = rows.filter((row) => row.press.key === "Char" && row.meta && !selectsAll(row) && !finds(row));
    expect(ctrl.length).toBeGreaterThan(0);
    expect(cmd.filter((row) => row.ctrl).length).toBeGreaterThan(0);
    for (const row of ctrl) expect(pressed(row).keydown, place(row)).toEqual({ kind: "send", press: row.press, cancel: true });
    for (const row of cmd) expect(pressed(row).keydown, place(row)).toEqual({ kind: "send", press: row.press, cancel: false });
  });

  it("leaves ⌃⌘F and ⌃⌘Space to the menu: Enter Full Screen, Emoji & Symbols", () => {
    const chord = (code: string) => rows.find((row) => row.layout === "abc" && row.code === code && row.ctrl && row.meta && !row.shift && !row.alt);
    for (const code of ["KeyF", "Space"]) {
      const row = chord(code);
      expect(row, code).toBeDefined();
      if (row) expect(pressed(row).keydown, place(row)).toMatchObject({ kind: "send", cancel: false });
    }
  });

  it("leaves any other character key's keydown alone and sends what its keypress types, cancelling the keypress", () => {
    const typed = rows.filter((row) => row.press.key === "Char" && !row.ctrl && !row.meta && row.event.charCode !== null);
    expect(typed.length).toBeGreaterThan(0);
    for (const row of typed) {
      expect(pressed(row), place(row)).toEqual({ keydown: { kind: "await" }, keypress: { kind: "send", press: row.press, cancel: true } });
    }
    // What it types is the keypress's character, whatever its key says.
    const classifier = createKeyClassifier();
    classifier.keydown(event(a), false);
    expect(classifier.keypress(event(a, { charCode: 0xe5 }))).toMatchObject({ press: { char: "a", text: "å" } });
  });

  it("passes a keydown that composes — an input method's, a dead key's — and a modifier alone", () => {
    const classifier = createKeyClassifier();
    expect(classifier.keydown(event(a, { isComposing: true }), false)).toEqual({ kind: "pass" });
    expect(classifier.keydown(event(a, { keyCode: 229 }), false)).toEqual({ kind: "pass" });
    expect(classifier.keydown(event(a, { key: "Dead" }), false)).toEqual({ kind: "pass" });
    expect(classifier.keydown(event(a, { key: "Shift", keyCode: 16, shiftKey: true }), false)).toEqual({ kind: "pass" });
    expect(classifier.keydown(event(a, { key: "Meta", keyCode: 91, metaKey: true }), false)).toEqual({ kind: "pass" });
    // None of them leaves a keypress awaited.
    expect(classifier.keypress(event(a, { charCode: 97 }))).toEqual({ kind: "pass" });
  });

  it("sends nothing for a keypress no keydown of its awaits — a dialog's Escape landing on the hole", () => {
    const classifier = createKeyClassifier();
    expect(classifier.keypress(event(a, { key: "Escape", keyCode: 27, charCode: 27 }))).toEqual({ kind: "pass" });
    // A keydown's keypress is its own: the next keydown forgets the last.
    expect(classifier.keydown(event(a), false)).toEqual({ kind: "await" });
    expect(classifier.keydown(event(a, { key: "Escape", keyCode: 27 }), false).kind).toBe("send");
    expect(classifier.keypress(event(a, { charCode: 97 }))).toEqual({ kind: "pass" });
    // And a keypress is sent once.
    expect(classifier.keydown(event(a), false)).toEqual({ kind: "await" });
    expect(classifier.keypress(event(a, { charCode: 97 })).kind).toBe("send");
    expect(classifier.keypress(event(a, { charCode: 97 }))).toEqual({ kind: "pass" });
  });

  it("copies the view's selection on Cmd+C, by its physical key on either layout, and selects all on Cmd+A, cancelling both", () => {
    const chord = (code: string, held: (row: Row) => boolean) => rows.filter((row) => row.code === code && row.meta && held(row));
    const copies = chord("KeyC", (row) => !row.ctrl && !row.alt);
    expect(new Set(copies.map((row) => row.layout))).toEqual(new Set(["abc", "russian"]));
    for (const row of copies) {
      expect(createKeyClassifier().keydown(event(row), true), place(row)).toEqual({ kind: "copy" });
      // With nothing selected it is any Cmd chord: sent, and left to the app.
      expect(createKeyClassifier().keydown(event(row), false), place(row)).toEqual({ kind: "send", press: row.press, cancel: false });
    }
    // Ctrl+C is the program's, and Cmd+Option+C no copy.
    for (const row of chord("KeyC", (r) => r.ctrl || r.alt)) expect(createKeyClassifier().keydown(event(row), true).kind, place(row)).toBe("send");
    const all = rows.filter(selectsAll);
    expect(new Set(all.map((row) => row.layout))).toEqual(new Set(["abc", "russian"]));
    for (const row of all) {
      expect(createKeyClassifier().keydown(event(row), false), place(row)).toEqual({ kind: "selectAll" });
      expect(createKeyClassifier().keydown(event(row), true), place(row)).toEqual({ kind: "selectAll" });
    }
    for (const row of chord("KeyA", (r) => !selectsAll(r))) expect(createKeyClassifier().keydown(event(row), false).kind, place(row)).toBe("send");
  });

  it("opens the find on Cmd+F, by its physical key on either layout, cancelled, and on no other chord of F", () => {
    const find = rows.filter(finds);
    expect(new Set(find.map((row) => row.layout))).toEqual(new Set(["abc", "russian"]));
    for (const row of find) {
      expect(createKeyClassifier().keydown(event(row), false), place(row)).toEqual({ kind: "find" });
      expect(createKeyClassifier().keydown(event(row), true), place(row)).toEqual({ kind: "find" });
    }
    // ⌃⌘F is the system's full screen, ⇧⌘F and ⌥⌘F any Cmd chord.
    const others = rows.filter((row) => row.code === "KeyF" && row.meta && !finds(row));
    expect(others.length).toBeGreaterThan(0);
    for (const row of others) expect(createKeyClassifier().keydown(event(row), false), place(row)).toMatchObject({ kind: "send", cancel: false });
  });
});

describe("isCopyChord — the copy, by the physical key", () => {
  const cmdC = { code: "KeyC", shiftKey: false, altKey: false, ctrlKey: false, metaKey: true };

  it("is Cmd+C, Shift or not, and no other key", () => {
    expect(isCopyChord(cmdC)).toBe(true);
    expect(isCopyChord({ ...cmdC, shiftKey: true })).toBe(true);
    expect(isCopyChord({ ...cmdC, code: "KeyV" })).toBe(false);
  });

  it("leaves Ctrl+C for SIGINT, and is no copy with Option or Ctrl held", () => {
    expect(isCopyChord({ ...cmdC, metaKey: false, ctrlKey: true })).toBe(false);
    expect(isCopyChord({ ...cmdC, altKey: true })).toBe(false);
    expect(isCopyChord({ ...cmdC, ctrlKey: true })).toBe(false);
  });
});

describe("isFindChord — the find, by the physical key", () => {
  const cmdF = { code: "KeyF", shiftKey: false, altKey: false, ctrlKey: false, metaKey: true };

  it("is Cmd+F with nothing else held, whatever the layout types", () => {
    expect(isFindChord(cmdF)).toBe(true);
    expect(isFindChord({ ...cmdF, code: "KeyG" })).toBe(false);
    expect(isFindChord({ ...cmdF, metaKey: false })).toBe(false);
  });

  it("leaves ⌃⌘F to the system, and is no find with Shift or Option", () => {
    expect(isFindChord({ ...cmdF, ctrlKey: true })).toBe(false);
    expect(isFindChord({ ...cmdF, shiftKey: true })).toBe(false);
    expect(isFindChord({ ...cmdF, altKey: true })).toBe(false);
  });
});
