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

/** `theme`'s colour `name`, as a channel a byte: `#rrggbb` opaque, or
 * `rgba(r, g, b, a)` with its alpha in [0, 1]. The theme is the page's own,
 * so a colour written any other way is a mistake in it, said by name. */
function colour(theme: PageTheme, name: ColourName): Rgba {
  const written = theme[name] ?? "";
  const hex = HEX.exec(written);
  if (hex) return { r: parseInt(hex[1], 16), g: parseInt(hex[2], 16), b: parseInt(hex[3], 16), a: 255 };
  const rgba = RGBA.exec(written);
  const rgb = rgba ? [rgba[1], rgba[2], rgba[3]].map(Number) : [];
  const alpha = rgba ? Number(rgba[4]) : NaN;
  if (rgb.length !== 3 || rgb.some((channel) => channel > 255) || !(alpha <= 1)) {
    throw new Error(`the terminal theme's ${name} is no colour it can send: ${JSON.stringify(theme[name])}`);
  }
  const [r, g, b] = rgb;
  return { r, g, b, a: Math.round(alpha * 255) };
}

/** `theme` — the page's terminal theme, its one source of colour — as the
 * window's terminals take it: the text under a block cursor is its
 * `cursorAccent`, the selection its `selectionBackground`, and the sixteen
 * ANSI colours in xterm's order. */
export function terminalTheme(theme: PageTheme): TerminalTheme {
  const c = (name: ColourName) => colour(theme, name);
  return {
    foreground: c("foreground"),
    background: c("background"),
    cursor: c("cursor"),
    cursorText: c("cursorAccent"),
    selection: c("selectionBackground"),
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
