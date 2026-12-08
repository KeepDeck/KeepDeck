import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { TERMINAL_FONT_SIZE, TERMINAL_THEME } from "@keepdeck/terminal-kit";
import { TERMINAL_TEXT, terminalTheme } from "./terminalTheme";

/** The sixteen ANSI colours by name, in xterm's order. */
const ANSI = [
  "black",
  "red",
  "green",
  "yellow",
  "blue",
  "magenta",
  "cyan",
  "white",
  "brightBlack",
  "brightRed",
  "brightGreen",
  "brightYellow",
  "brightBlue",
  "brightMagenta",
  "brightCyan",
  "brightWhite",
] as const;

type Named = (typeof ANSI)[number] | "foreground" | "background" | "cursor" | "cursorAccent" | "selectionBackground";

const at = (name: Named): string => {
  const written = TERMINAL_THEME[name];
  if (typeof written !== "string") throw new Error(`the theme has no ${name}`);
  return written;
};

/** A colour as the theme writes it, read here on its own: `#rrggbb`, or
 * `rgba(r, g, b, a)`. */
function bytes(written: string) {
  if (written.startsWith("#")) {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(written.slice(i, i + 2), 16));
    return { r, g, b, a: 255 };
  }
  const [r, g, b, a] = written.slice("rgba(".length, -1).split(",").map(Number);
  return { r, g, b, a: Math.round(a * 255) };
}

describe("terminalTheme — the page's terminal theme as the window's terminals take it", () => {
  it("sends every colour of the page's theme, each where the terminals read it", () => {
    const sent = terminalTheme(TERMINAL_THEME);
    expect(sent).toEqual({
      foreground: bytes(at("foreground")),
      background: bytes(at("background")),
      cursor: bytes(at("cursor")),
      cursorText: bytes(at("cursorAccent")),
      selection: bytes(at("selectionBackground")),
      found: { r: 255, g: 254, b: 61, a: 89 },
      foundCurrent: { r: 238, g: 146, b: 59, a: 140 },
      scrollbar: { r: 255, g: 255, b: 255, a: 89 },
      ansi: ANSI.map((name) => bytes(at(name))),
    });
    // The selection is see-through, as the theme writes it.
    expect(sent.selection.a).toBeLessThan(255);
  });

  it("reads an rgba colour's alpha in [0, 1] as a byte", () => {
    const theme = { ...TERMINAL_THEME, selectionBackground: "rgba(1, 2, 3, 1)", cursorAccent: "rgba(4,5,6,0)", foreground: "rgba(7, 8, 9, .5)" };
    const sent = terminalTheme(theme);
    expect(sent.selection).toEqual({ r: 1, g: 2, b: 3, a: 255 });
    expect(sent.cursorText).toEqual({ r: 4, g: 5, b: 6, a: 0 });
    expect(sent.foreground).toEqual({ r: 7, g: 8, b: 9, a: 128 });
  });

  it("says by name a colour it cannot send", () => {
    expect(() => terminalTheme({ ...TERMINAL_THEME, cursor: "white" })).toThrow(/cursor/);
    expect(() => terminalTheme({ ...TERMINAL_THEME, red: "rgba(256, 0, 0, 1)" })).toThrow(/red/);
    expect(() => terminalTheme({ ...TERMINAL_THEME, blue: "rgba(0, 0, 0, 2)" })).toThrow(/blue/);
    expect(() => terminalTheme({ ...TERMINAL_THEME, brightWhite: undefined })).toThrow(/brightWhite/);
  });
});

describe("TERMINAL_TEXT — the text the page's claim brings", () => {
  it("is the agents' terminal face on its 16 px line", () => {
    expect(TERMINAL_TEXT).toEqual({ size: TERMINAL_FONT_SIZE, lineHeight: 16 });
  });
});

describe("the native terminals' presentation", () => {
  it("names nothing of xterm, which it replaces: the theme's type is terminal-kit's", () => {
    const dir = fileURLToPath(new URL("./", import.meta.url));
    const production = readdirSync(dir).filter((name) => /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name));
    expect(production).toContain("terminalTheme.ts");
    expect(production.filter((name) => readFileSync(join(dir, name), "utf8").includes("@xterm"))).toEqual([]);
  });
});
