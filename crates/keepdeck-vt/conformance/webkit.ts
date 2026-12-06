// The key events WebKit on macOS gives a page, ported from WebKit's public
// sources: `Source/WebCore/platform/mac/PlatformEventFactoryMac.mm`
// (`windowsKeyCodeForKeyEvent`, `keyForKeyEvent`, and the keypress text of
// `disambiguateKeyDownEvent`) and `Source/WebCore/platform/cocoa/
// KeyEventCocoa.mm` (`windowsKeyCodeForCharCode`, `windowsKeyCodeForKeyCode`).
// Only what the tables' keys reach is ported.

import type { IKeyboardEvent } from "common/Types";

export interface Held {
  readonly shift: boolean;
  readonly alt: boolean;
  readonly ctrl: boolean;
  readonly meta: boolean;
}

/** A key as AppKit reports it: its macOS key code, `characters` (for every
 * modifier held) and `charactersIgnoringModifiers` (Shift alone). */
export interface MacKey {
  readonly mac: number;
  readonly characters: string;
  readonly charactersIgnoringModifiers: string;
  /** The DOM `code` of the key's place. */
  readonly code: string;
  /** The DOM `key` of a key that types no character, from its key code. */
  readonly named?: string;
}

/** What the page sees: the keydown, and the `charCode` of the keypress that
 * follows unless the keydown is cancelled (`null`: WebKit sends none). */
export interface PageKey {
  readonly keydown: IKeyboardEvent;
  readonly keypressCharCode: number | null;
}

/** `windowsKeyCodeForCharCode`: Roman letters, and the punctuation of a US
 * keyboard; no digits and no controls. */
export function windowsKeyCodeForCharCode(charCode: number): number {
  const char = String.fromCharCode(charCode);
  if (/^[a-zA-Z]$/.test(char)) {
    return char.toUpperCase().charCodeAt(0);
  }
  const punctuation: Record<string, number> = {
    ";": 186, ":": 186,
    "=": 187, "+": 187,
    ",": 188, "<": 188,
    "-": 189, _: 189,
    ".": 190, ">": 190,
    "/": 191, "?": 191,
    "`": 192, "~": 192,
    "[": 219, "{": 219,
    "\\": 220, "|": 220,
    "]": 221, "}": 221,
    "'": 222, '"': 222,
  };
  // NSInsertFunctionKey; the other function-key characters the table maps
  // (F21–F24, Pause, Print…) are on no key of these tables.
  if (charCode === 0xf727) {
    return 45;
  }
  return punctuation[char] ?? 0;
}

/** `windowsKeyCodeForKeyCode`, for the keys of these tables: the US
 * position's code. */
const KEY_CODE: Readonly<Record<number, number>> = {
  0x00: 65, 0x01: 83, 0x02: 68, 0x03: 70, 0x04: 72, 0x05: 71, 0x06: 90, 0x07: 88,
  0x08: 67, 0x09: 86, 0x0a: 192, 0x0b: 66, 0x0c: 81, 0x0d: 87, 0x0e: 69, 0x0f: 82,
  0x10: 89, 0x11: 84, 0x12: 49, 0x13: 50, 0x14: 51, 0x15: 52, 0x16: 54, 0x17: 53,
  0x18: 187, 0x19: 57, 0x1a: 55, 0x1b: 189, 0x1c: 56, 0x1d: 48, 0x1e: 221, 0x1f: 79,
  0x20: 85, 0x21: 219, 0x22: 73, 0x23: 80, 0x24: 13, 0x25: 76, 0x26: 74, 0x27: 222,
  0x28: 75, 0x29: 186, 0x2a: 220, 0x2b: 188, 0x2c: 191, 0x2d: 78, 0x2e: 77, 0x2f: 190,
  0x30: 9, 0x31: 32, 0x32: 192, 0x33: 8, 0x35: 27,
  // F5–F12 and F1–F4.
  0x60: 116, 0x61: 117, 0x62: 118, 0x63: 114, 0x64: 119, 0x65: 120, 0x67: 122,
  0x6d: 121, 0x6f: 123, 0x76: 115, 0x78: 113, 0x7a: 112,
  // Help (Insert on a PC keyboard), Home, PageUp, Delete, End, PageDown and
  // the arrows.
  0x72: 45, 0x73: 36, 0x74: 33, 0x75: 46, 0x77: 35, 0x79: 34,
  0x7b: 37, 0x7c: 39, 0x7d: 40, 0x7e: 38,
};

export function windowsKeyCodeForKeyCode(mac: number): number {
  const code = KEY_CODE[mac];
  if (code === undefined) {
    throw new Error(`no Windows key code for mac key ${mac}`);
  }
  return code;
}

/** `windowsKeyCodeForKeyEvent` for a key off the keypad: the modified
 * characters, then the unmodified ones, then the key's place. */
export function windowsKeyCodeForKeyEvent(key: MacKey): number {
  for (const text of [key.characters, key.charactersIgnoringModifiers]) {
    const code = text.length > 0 ? windowsKeyCodeForCharCode(text.charCodeAt(0)) : 0;
    if (code) {
      return code;
    }
  }
  return windowsKeyCodeForKeyCode(key.mac);
}

/** `keyForKeyEvent`: a named key by its code; else the characters without
 * modifiers but Shift when Ctrl is held, the characters otherwise; none is
 * `Dead`. */
export function keyForKeyEvent(key: MacKey, held: Held): string {
  if (key.named) {
    return key.named;
  }
  const text = held.ctrl ? key.charactersIgnoringModifiers : key.characters;
  return text.length > 0 ? text : "Dead";
}

/** The keypress's `charCode`: the first character, unless there is none or
 * it is one of AppKit's function-key characters (U+F700–U+F7FF), which get
 * no keypress. */
export function keypressCharCode(key: MacKey): number | null {
  if (key.characters.length === 0) {
    return null;
  }
  const first = key.characters.charCodeAt(0);
  return first >= 0xf700 && first <= 0xf7ff ? null : first;
}

export function pageKey(key: MacKey, held: Held): PageKey {
  return {
    keydown: {
      type: "keydown",
      key: keyForKeyEvent(key, held),
      code: key.code,
      keyCode: windowsKeyCodeForKeyEvent(key),
      shiftKey: held.shift,
      altKey: held.alt,
      ctrlKey: held.ctrl,
      metaKey: held.meta,
    },
    keypressCharCode: keypressCharCode(key),
  };
}

/** The keys that type no character: their DOM `key` and `code`, macOS key
 * code, and the `characters` AppKit gives them (controls, or a function-key
 * character). */
export const NAMED_KEYS: readonly { readonly name: string; readonly mac: number; readonly characters: string; readonly cursor: boolean }[] = [
  { name: "Backspace", mac: 0x33, characters: "\u007f", cursor: false },
  { name: "Tab", mac: 0x30, characters: "\t", cursor: false },
  { name: "Enter", mac: 0x24, characters: "\r", cursor: false },
  { name: "Escape", mac: 0x35, characters: "\u001b", cursor: false },
  { name: "ArrowLeft", mac: 0x7b, characters: "", cursor: true },
  { name: "ArrowUp", mac: 0x7e, characters: "", cursor: true },
  { name: "ArrowRight", mac: 0x7c, characters: "", cursor: true },
  { name: "ArrowDown", mac: 0x7d, characters: "", cursor: true },
  { name: "Insert", mac: 0x72, characters: "", cursor: false },
  { name: "Delete", mac: 0x75, characters: "", cursor: false },
  { name: "Home", mac: 0x73, characters: "", cursor: true },
  { name: "End", mac: 0x77, characters: "", cursor: true },
  { name: "PageUp", mac: 0x74, characters: "", cursor: false },
  { name: "PageDown", mac: 0x79, characters: "", cursor: false },
  ...[0x7a, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6d, 0x67, 0x6f].map((mac, i) => ({
    name: `F${i + 1}`,
    mac,
    characters: String.fromCharCode(0xf704 + i),
    cursor: false,
  })),
];
