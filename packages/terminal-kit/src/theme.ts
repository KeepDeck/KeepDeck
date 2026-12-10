/** A terminal's colours, as the page writes them: CSS colours, `#rrggbb`
 * or `rgba(r, g, b, a)` — the ink, the tile, the cursor, the selection's
 * tint, and the sixteen ANSI colours by their standard names. */
export interface TerminalPalette {
  background: string;
  foreground: string;
  cursor: string;
  selectionBackground: string;
  black: string;
  red: string;
  green: string;
  yellow: string;
  blue: string;
  magenta: string;
  cyan: string;
  white: string;
  brightBlack: string;
  brightRed: string;
  brightGreen: string;
  brightYellow: string;
  brightBlue: string;
  brightMagenta: string;
  brightCyan: string;
  brightWhite: string;
}

/**
 * How every terminal in the deck is drawn — the agents' panes and the run
 * log alike, so the two can never disagree on a colour.
 *
 * The page hands the window's terminals these colours as values, not CSS
 * custom properties, so they are written out here; tokens.test.ts holds each
 * one that has a token (the tile, the text, the status hues) to tokens.css.
 * The background is the tile the terminal sits in. The sixteen ANSI colours
 * are tuned for that near-black: the four status hues ARE the status palette,
 * the rest keep the standard lightness order (black darkest, bright white
 * lightest) so a TUI's own chrome still reads.
 */
export const TERMINAL_THEME: TerminalPalette = {
  background: "#121214",
  foreground: "#d4d4d8",
  cursor: "#ececef",
  selectionBackground: "rgba(114, 165, 243, 0.32)",
  black: "#2a2a2f",
  red: "#ef6f6f",
  green: "#4fbf7a",
  yellow: "#e9ae48",
  blue: "#72a5f3",
  magenta: "#c38be8",
  cyan: "#5ec4d1",
  white: "#c9c9cf",
  brightBlack: "#6e6e78",
  brightRed: "#f58f8f",
  brightGreen: "#6fd695",
  brightYellow: "#eec070",
  brightBlue: "#92bbf7",
  brightMagenta: "#d4a8f0",
  brightCyan: "#85d6e0",
  brightWhite: "#ececef",
};

/** The terminals' text size, in CSS px: the chrome's normal step (13px),
 * as a number the page's claim hands the window's terminals. The host's
 * tokens.test holds it equal to tokens.css. */
export const TERMINAL_FONT_SIZE = 13;

/** An agent's terminal line, in CSS px, at TERMINAL_FONT_SIZE: the height
 * of a row of the native terminal, whose cell the display measures from the
 * two (a 13 px face on a 16 px line, as on the stand it was built on). */
export const TERMINAL_LINE_HEIGHT = 16;
