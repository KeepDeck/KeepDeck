// Turns a macOS `script -r` recording into a diff-run stream (JSONL): the
// header, then each output record as one `bytes` step, with a quiet point at
// every gap of 300 ms or more between them and at the end.
//
//   node crates/keepdeck-vt/conformance/record/toStream.ts REC COLS ROWS SOURCE > NAME.jsonl
//
// A recording is records of `{u64 len, u64 sec, u32 usec, u32 direction}`
// (little-endian) followed by `len` bytes; only `o` records are output.

import { readFileSync } from "node:fs";

/** A gap this long with no output is a quiet point. */
const QUIET_MS = 300;
/** Every stream's scrollback but one. */
const SCROLLBACK = 1000;

const OUTPUT = "o".charCodeAt(0);

export interface Entry {
  ms: number;
  direction: number;
  data: Uint8Array;
}

/** The records of a `script -r` file. */
export function records(file: Uint8Array): Entry[] {
  const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
  const out: Entry[] = [];
  let at = 0;
  while (at + 24 <= file.byteLength) {
    const len = Number(view.getBigUint64(at, true));
    const sec = Number(view.getBigUint64(at + 8, true));
    const usec = view.getUint32(at + 16, true);
    const direction = view.getUint32(at + 20, true);
    at += 24;
    out.push({ ms: sec * 1000 + usec / 1000, direction, data: file.subarray(at, at + len) });
    at += len;
  }
  return out;
}

function hex(bytes: Uint8Array): string {
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** The JSONL stream of `file`'s output. */
export function toStream(file: Uint8Array, cols: number, rows: number, source: string): string {
  const lines = [JSON.stringify({ cols, rows, scrollback: SCROLLBACK, source })];
  let last: number | undefined;
  for (const record of records(file)) {
    if (record.direction !== OUTPUT || record.data.byteLength === 0) {
      continue;
    }
    if (last !== undefined && record.ms - last >= QUIET_MS) {
      lines.push(JSON.stringify({ quiet: true }));
    }
    lines.push(JSON.stringify({ bytes: hex(record.data) }));
    last = record.ms;
  }
  lines.push(JSON.stringify({ quiet: true }));
  return `${lines.join("\n")}\n`;
}

const [path, cols, rows, source] = process.argv.slice(2);
if (path && import.meta.url === `file://${process.argv[1]}`) {
  process.stdout.write(toStream(readFileSync(path), Number(cols), Number(rows), source ?? path));
}
