// What xterm 5.5 sends for a paste (`browser/Clipboard.ts:13-26`), over a
// corpus of line breaks and text, bracketed and not: `paste.json`.

import { bracketTextForPaste, prepareTextForTerminal } from "browser/Clipboard";
import { describe, it } from "vitest";

import { XTERM, check, fixture, hex, table } from "./fixture";

const CORPUS = [
  "plain",
  "one\ntwo",
  "one\r\ntwo",
  "one\rtwo",
  "a\r\r\nb\n\nc\r",
  "\n",
  "\r\n",
  "",
  "é漢🙂 é",
  "x\u001b[201~y",
  "tab\tand\u0007bell",
];

describe("paste", () => {
  it("is what xterm sends", () => {
    const rows = CORPUS.flatMap((text) =>
      [false, true].map((bracketed) => ({
        text,
        bracketed,
        bytes: hex(bracketTextForPaste(prepareTextForTerminal(text), bracketed)),
      })),
    );
    check(fixture("paste.json"), table({ xterm: XTERM }, rows));
  });
});
