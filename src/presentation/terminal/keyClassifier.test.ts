import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import type { Press } from "../../ipc/generated/terminal/Press";
import { createKeyClassifier, type KeyEventFields, type KeyVerdict } from "./keyClassifier";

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

/** What a row's key does on a hole: its keydown, and its keypress when the
 * keydown waits for one and WebKit sends one. */
function pressed(row: Row): { keydown: KeyVerdict; keypress: KeyVerdict | null } {
  const classifier = createKeyClassifier();
  const keydown = classifier.keydown(event(row));
  const charCode = row.event.charCode;
  const keypress = keydown.kind === "await" && charCode !== null ? classifier.keypress(event(row, { charCode })) : null;
  return { keydown, keypress };
}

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

  it("sends a character key with Ctrl from its keydown, cancelled, and one with Cmd alone uncancelled", () => {
    const ctrl = rows.filter((row) => row.press.key === "Char" && row.ctrl);
    const cmd = rows.filter((row) => row.press.key === "Char" && row.meta && !row.ctrl);
    expect(ctrl.length).toBeGreaterThan(0);
    expect(cmd.length).toBeGreaterThan(0);
    for (const row of ctrl) expect(pressed(row).keydown, place(row)).toEqual({ kind: "send", press: row.press, cancel: true });
    for (const row of cmd) expect(pressed(row).keydown, place(row)).toEqual({ kind: "send", press: row.press, cancel: false });
  });

  it("leaves any other character key's keydown alone and sends what its keypress types, cancelling the keypress", () => {
    const typed = rows.filter((row) => row.press.key === "Char" && !row.ctrl && !row.meta && row.event.charCode !== null);
    expect(typed.length).toBeGreaterThan(0);
    for (const row of typed) {
      expect(pressed(row), place(row)).toEqual({ keydown: { kind: "await" }, keypress: { kind: "send", press: row.press, cancel: true } });
    }
    // What it types is the keypress's character, whatever its key says.
    const classifier = createKeyClassifier();
    classifier.keydown(event(a));
    expect(classifier.keypress(event(a, { charCode: 0xe5 }))).toMatchObject({ press: { char: "a", text: "å" } });
  });

  it("passes a keydown that composes — an input method's, a dead key's — and a modifier alone", () => {
    const classifier = createKeyClassifier();
    expect(classifier.keydown(event(a, { isComposing: true }))).toEqual({ kind: "pass" });
    expect(classifier.keydown(event(a, { keyCode: 229 }))).toEqual({ kind: "pass" });
    expect(classifier.keydown(event(a, { key: "Dead" }))).toEqual({ kind: "pass" });
    expect(classifier.keydown(event(a, { key: "Shift", keyCode: 16, shiftKey: true }))).toEqual({ kind: "pass" });
    expect(classifier.keydown(event(a, { key: "Meta", keyCode: 91, metaKey: true }))).toEqual({ kind: "pass" });
    // None of them leaves a keypress awaited.
    expect(classifier.keypress(event(a, { charCode: 97 }))).toEqual({ kind: "pass" });
  });

  it("sends nothing for a keypress no keydown of its awaits — a dialog's Escape landing on the hole", () => {
    const classifier = createKeyClassifier();
    expect(classifier.keypress(event(a, { key: "Escape", keyCode: 27, charCode: 27 }))).toEqual({ kind: "pass" });
    // A keydown's keypress is its own: the next keydown forgets the last.
    expect(classifier.keydown(event(a))).toEqual({ kind: "await" });
    expect(classifier.keydown(event(a, { key: "Escape", keyCode: 27 })).kind).toBe("send");
    expect(classifier.keypress(event(a, { charCode: 97 }))).toEqual({ kind: "pass" });
    // And a keypress is sent once.
    expect(classifier.keydown(event(a))).toEqual({ kind: "await" });
    expect(classifier.keypress(event(a, { charCode: 97 })).kind).toBe("send");
    expect(classifier.keypress(event(a, { charCode: 97 }))).toEqual({ kind: "pass" });
  });
});
