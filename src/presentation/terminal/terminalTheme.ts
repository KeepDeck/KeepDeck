import { TERMINAL_FONT_SIZE, TERMINAL_LINE_HEIGHT, type TERMINAL_THEME } from "@keepdeck/terminal-kit";
import type { Rgba } from "../../ipc/generated/terminal/Rgba";
import type { TerminalTheme } from "../../ipc/generated/terminal/TerminalTheme";
import type { TextSize } from "../../ipc/generated/terminal/TextSize";

/** The text of the window's terminals, as the page's claim brings it: the
 * agents' terminal face and its line. */
export const TERMINAL_TEXT: TextSize = { size: TERMINAL_FONT_SIZE, lineHeight: TERMINAL_LINE_HEIGHT };

/** A terminal theme as the page writes it: terminal-kit's, the one source of
 * its colours. */
type PageTheme = typeof TERMINAL_THEME;

/** A theme's colour, by its name: every key of the theme but its extended
 * palette. */
type ColourName = Exclude<keyof PageTheme, "extendedAnsi">;

const HEX = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i;
const RGBA = /^rgba\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d*\.?\d+)\s*\)$/;

/** The colours only the native terminals draw, which the page's xterm
 * theme has no names for: the tint over found text and over the found text
 * the search stands on — yellow and orange, tints since highlights are drawn
 * over the glyphs — and the scrollbar's thumb. */
const NATIVE_COLOURS = {
  found: "rgba(255, 254, 61, 0.35)",
  foundCurrent: "rgba(238, 146, 59, 0.55)",
  scrollbar: "rgba(255, 255, 255, 0.35)",
} as const;

/** A colour as written — `#rrggbb` opaque, or `rgba(r, g, b, a)` with its
 * alpha in [0, 1] — as a channel a byte. The colours are the page's own, so
 * one written any other way is a mistake in them, said by `name`. */
function colourOf(written: string | undefined, name: string): Rgba {
  const hex = HEX.exec(written ?? "");
  if (hex) return { r: parseInt(hex[1], 16), g: parseInt(hex[2], 16), b: parseInt(hex[3], 16), a: 255 };
  const rgba = RGBA.exec(written ?? "");
  const rgb = rgba ? [rgba[1], rgba[2], rgba[3]].map(Number) : [];
  const alpha = rgba ? Number(rgba[4]) : NaN;
  if (rgb.length !== 3 || rgb.some((channel) => channel > 255) || !(alpha <= 1)) {
    throw new Error(`the terminal theme's ${name} is no colour it can send: ${JSON.stringify(written)}`);
  }
  const [r, g, b] = rgb;
  return { r, g, b, a: Math.round(alpha * 255) };
}

/** `theme` — the page's terminal theme, its one source of colour — as the
 * window's terminals take it: the selection is its `selectionBackground`,
 * the sixteen ANSI colours in xterm's order, and the colours only the native
 * terminals draw ({@link NATIVE_COLOURS}). Its `cursorAccent` is xterm's
 * alone: a native block cursor draws its glyph in the glyph's own colour. */
export function terminalTheme(theme: PageTheme): TerminalTheme {
  const c = (name: ColourName) => colourOf(theme[name], name);
  const native = (name: keyof typeof NATIVE_COLOURS) => colourOf(NATIVE_COLOURS[name], name);
  return {
    foreground: c("foreground"),
    background: c("background"),
    cursor: c("cursor"),
    selection: c("selectionBackground"),
    found: native("found"),
    foundCurrent: native("foundCurrent"),
    scrollbar: native("scrollbar"),
    ansi: [
      c("black"),
      c("red"),
      c("green"),
      c("yellow"),
      c("blue"),
      c("magenta"),
      c("cyan"),
      c("white"),
      c("brightBlack"),
      c("brightRed"),
      c("brightGreen"),
      c("brightYellow"),
      c("brightBlue"),
      c("brightMagenta"),
      c("brightCyan"),
      c("brightWhite"),
    ],
  };
}
