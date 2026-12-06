// What the generators share: how a fixture is laid out, how bytes are
// written, and the check that the committed fixture is the one xterm makes.

import { readFileSync, writeFileSync } from "node:fs";
import { expect } from "vitest";

/** `VT_CONFORMANCE=write pnpm test:vt` rewrites the fixtures. */
export const WRITE = process.env.VT_CONFORMANCE === "write";

/** The standard every fixture is generated from. */
export const XTERM = "@xterm/xterm 5.5.0";

const fixtures = new URL("../tests/conformance/", import.meta.url);

/** The fixture file `name` under `tests/conformance`. */
export function fixture(name: string): URL {
  return new URL(name, fixtures);
}

/** Bytes as lowercase hex. */
export function hexBytes(bytes: Iterable<number>): string {
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** Text as the hex of its UTF-8, as `triggerDataEvent` data reaches the
 * PTY. */
export function hex(text: string): string {
  return hexBytes(new TextEncoder().encode(text));
}

/** Binary data as hex, one byte per char code, as `triggerBinaryEvent`
 * data reaches the PTY (DEFAULT mouse reports). */
export function latin1Hex(data: string): string {
  return hexBytes(Array.from(data, (char) => {
    const code = char.charCodeAt(0);
    expect(code, "binary data holds bytes").toBeLessThan(256);
    return code;
  }));
}

/** A table fixture: its header, then one row a line. */
export function table(header: object, rows: object[]): string {
  const lines = rows.map((row) => `    ${JSON.stringify(row)}`);
  return `{\n  "header": ${JSON.stringify(header)},\n  "rows": [\n${lines.join(",\n")}\n  ]\n}\n`;
}

/** Fails unless the committed file is `text`; writes it first when asked. */
export function check(file: URL, text: string): void {
  if (WRITE) {
    writeFileSync(file, text);
  }
  let committed = "";
  try {
    committed = readFileSync(file, "utf8");
  } catch {
    // A missing fixture is stale too.
  }
  expect(committed === text, `${file.pathname} is stale: VT_CONFORMANCE=write pnpm test:vt`).toBe(true);
}
