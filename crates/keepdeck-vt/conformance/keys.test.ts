// Key presses on the two kept macOS layouts, ABC and Russian – PC, through
// xterm 5.5's key path as today's pane runs it: `keys.json`. Each row is a
// physical key with a combination of Shift, Option, Ctrl and Cmd (and DECCKM
// both ways for the arrows, Home and End), the event WebKit gives the page
// (`webkit.ts`), and three columns:
// - `xterm`: what xterm sends (`xterm/keyPath.ts`);
// - `today`: what KeepDeck sends today: its xterm pane's key handler on the
//   keydown (Shift+Enter alone as CSI 13;2u), and xterm's bytes where it
//   lets the event through (Cmd+C is modelled with no selection);
// - `press`: the key press the page's classifier must hand keepdeck-vt.
//   With Ctrl or Cmd held the page sends it from the keydown, so it types
//   nothing.
// A row whose event rests on what macOS gives with Option, Ctrl or Cmd held
// is `assumed`; `manual/assumed-events.json` lists those events for a person
// to confirm (`manual/README.md`).

import { describe, expect, it } from "vitest";

import { XTERM, check, fixture, hex, table } from "./fixture";
import { CHARACTER_KEYS, LAYOUTS } from "./layouts";
import { NAMED_KEYS, pageKey } from "./webkit";
import type { Held, MacKey, PageKey } from "./webkit";
import { xtermKey } from "./xterm/keyPath";

/** The modifiers of index `n`: Shift 1 | Option 2 | Ctrl 4 | Cmd 8. */
function held(n: number): Held {
  return { shift: (n & 1) !== 0, alt: (n & 2) !== 0, ctrl: (n & 4) !== 0, meta: (n & 8) !== 0 };
}

function bytes(text: string | null): string | null {
  return text === null || text === "" ? null : hex(text);
}

/** KeepDeck's xterm pane's handler on the keydown: Shift+Enter, nothing
 * else held, it took and sent as CSI 13;2u — the bytes the terminal core
 * sends for it now; every other key it left to xterm. */
function today(page: PageKey, xterm: string | null): string | null {
  const { key, shiftKey, altKey, ctrlKey, metaKey } = page.keydown;
  return key === "Enter" && shiftKey && !altKey && !ctrlKey && !metaKey ? "\x1b[13;2u" : xterm;
}

/** The `KeyPress` keepdeck-vt reads: the key's class from its `keyCode`,
 * its one-character DOM `key`, and the keypress's character — none with
 * Ctrl or Cmd held, whose keys the page sends from the keydown. */
function press(page: PageKey, named: string | undefined, mods: Held): object {
  const ev = page.keydown;
  if (named) {
    return { key: named.replace(/^Arrow/, ""), ...mods };
  }
  const keyCode = ev.keyCode;
  const code =
    keyCode >= 65 && keyCode <= 90
      ? { code: "Letter", value: keyCode }
      : keyCode >= 48 && keyCode <= 57
        ? { code: "Digit", value: keyCode - 48 }
        : { code: ({ 32: "Space", 219: "BracketLeft", 220: "Backslash", 221: "BracketRight" } as Record<number, string>)[keyCode] ?? "Other" };
  return {
    key: "Char",
    ...code,
    char: ev.key.length === 1 ? ev.key : null,
    text: mods.ctrl || mods.meta || page.keypressCharCode === null ? null : String.fromCharCode(page.keypressCharCode),
    ...mods,
  };
}

interface Row {
  layout: string;
  code: string;
  shift: boolean;
  alt: boolean;
  ctrl: boolean;
  meta: boolean;
  decckm: boolean;
  event: { key: string; keyCode: number; charCode: number | null };
  press: object;
  xterm: string | null;
  today: string | null;
  assumed?: true;
}

function row(layout: string, key: MacKey, mods: Held, decckm: boolean, assumed: boolean): Row {
  const page = pageKey(key, mods);
  const xterm = bytes(xtermKey(page, decckm));
  return {
    layout,
    code: key.code,
    ...mods,
    decckm,
    event: { key: page.keydown.key, keyCode: page.keydown.keyCode, charCode: page.keypressCharCode },
    press: press(page, key.named, mods),
    xterm,
    today: bytes(today(page, xtermKey(page, decckm))),
    ...(assumed ? { assumed: true as const } : {}),
  };
}

function rows(): Row[] {
  const out: Row[] = [];
  for (const layout of LAYOUTS) {
    for (const { code, mac } of CHARACTER_KEYS) {
      const levels = layout.keys[code];
      for (let n = 0; n < 16; n++) {
        const characters = levels[n];
        if (characters === null) {
          continue;
        }
        const mods = held(n);
        const key = { mac, code, characters, charactersIgnoringModifiers: levels[n & 1] ?? "" };
        out.push(row(layout.name, key, mods, false, mods.alt || mods.ctrl || mods.meta));
      }
    }
    for (const named of NAMED_KEYS) {
      const key = { mac: named.mac, code: named.name, characters: named.characters, charactersIgnoringModifiers: named.characters, named: named.name };
      for (let n = 0; n < 16; n++) {
        for (const decckm of named.cursor ? [false, true] : [false]) {
          out.push(row(layout.name, key, held(n), decckm, false));
        }
      }
    }
  }
  return out;
}

/** The events a person confirms with `manual/keylog.html`: for each assumed
 * row, the keydown's `key` and `keyCode`, and the keypress's `charCode`
 * (`null`: no keypress). A JSON array, one event a line. */
function assumedEvents(all: Row[]): string {
  const events = all
    .filter((r) => r.assumed)
    .map((r) =>
      JSON.stringify({
        layout: r.layout,
        code: r.code,
        shift: r.shift,
        alt: r.alt,
        ctrl: r.ctrl,
        meta: r.meta,
        key: r.event.key,
        keyCode: r.event.keyCode,
        charCode: r.event.charCode,
      }),
    );
  return `[\n${events.map((event) => `  ${event}`).join(",\n")}\n]\n`;
}

describe("keys", () => {
  it("are what xterm and today's pane send", () => {
    const all = rows();
    expect(all.filter((r) => r.today !== r.xterm).map((r) => r.code), "KeepDeck's own keys").toEqual(
      LAYOUTS.flatMap(() => ["Enter"]),
    );
    check(fixture("keys.json"), table({ xterm: XTERM, isMac: true, macOptionIsMeta: false, layouts: LAYOUTS.map((l) => l.id) }, all));
    check(new URL("./manual/assumed-events.json", import.meta.url), assumedEvents(all));
  });
});
