// What xterm 5.5 answers a program, under today's pane options, byte for
// byte: `replies.json`. The core's answers come from `@xterm/headless`; the
// colour answers and the focus reports the browser terminal adds come
// through `xterm/browserReplies.ts`. Each row writes its setup, drops what
// that answered, then writes its query (and moves the focus as the row
// says) and keeps the answer.

import { Terminal } from "@xterm/headless";
import { describe, it } from "vitest";

import { TERMINAL_THEME } from "../../../packages/terminal-kit/src/theme";
import { XTERM, check, fixture, hex, table } from "./fixture";
import { answerAsBrowser } from "./xterm/browserReplies";

const OPTIONS = { cols: 80, rows: 24, scrollback: 10000, convertEol: true, cursorBlink: true };

const ESC = "\u001b";
const CSI = `${ESC}[`;
const OSC = `${ESC}]`;
const DCS = `${ESC}P`;
const ST = `${ESC}\\`;
const BEL = "\u0007";

interface Row {
  id: string;
  setup?: string;
  /** The focus after the setup, before the answers are kept. */
  focused?: boolean;
  query: string;
  /** Focus moves after the query. */
  focus?: boolean[];
}

function answer(row: Row): string {
  const term = new Terminal({ ...OPTIONS, allowProposedApi: true });
  const pane = answerAsBrowser(term, TERMINAL_THEME);
  const core = (term as unknown as { _core: { writeSync(data: string): void } })._core;
  let data = "";
  term.onData((sent) => (data += sent));
  core.writeSync(row.setup ?? "");
  pane.setFocused(row.focused ?? false);
  data = "";
  core.writeSync(row.query);
  for (const focused of row.focus ?? []) {
    pane.setFocused(focused);
  }
  term.dispose();
  return data;
}

const ANSI_MODES = Array.from({ length: 31 }, (_, mode) => mode);
const PRIVATE_MODES = [
  1, 2, 3, 5, 6, 7, 8, 9, 12, 25, 45, 47, 66, 67, 999, 1000, 1001, 1002, 1003, 1004, 1005, 1006, 1015, 1016, 1047,
  1048, 1049, 2004, 2026, 9999,
];
const COLOR_SPECS = [
  "rgb:8/8/8",
  "rgb:80/80/80",
  "rgb:800/800/800",
  "rgb:8000/8000/8000",
  "#888",
  "#808080",
  "#800800800",
  "#800080008000",
  "RGB:A/B/C",
  "#ABC",
  "rgb:f/ff/f",
  "#12345",
  "",
  "red",
];
const PROBES = [`${CSI}>0q`, `${CSI}?u`, `${CSI}>1u`, `${CSI}<u`, `${CSI}>4;2m`, `${CSI}=c`, `${DCS}+q544e${ST}`];

function rows(): Row[] {
  const rows: Row[] = [];
  for (const params of ["", "0", "1", "2"]) {
    rows.push({ id: `da1 ${params}`, query: `${CSI}${params}c` });
    rows.push({ id: `da2 ${params}`, query: `${CSI}>${params}c` });
  }
  for (const n of [5, 6, 0, 15]) {
    rows.push({ id: `dsr ${n}`, query: `${CSI}${n}n` });
  }
  for (const n of [6, 5, 15, 25, 26, 53]) {
    rows.push({ id: `private dsr ${n}`, query: `${CSI}?${n}n` });
  }
  rows.push({ id: "cpr after cup", setup: `${CSI}5;10H`, query: `${CSI}6n` });
  rows.push({ id: "cpr in decom", setup: `${CSI}3;10r${CSI}?6h${CSI}2;4H`, query: `${CSI}6n${CSI}?6n` });
  rows.push({ id: "cpr at the pending wrap", setup: "x".repeat(80), query: `${CSI}6n${CSI}?6n` });
  for (const mode of ANSI_MODES) {
    for (const set of ["h", "l"]) {
      rows.push({ id: `decrqm ansi ${mode} ${set}`, setup: `${CSI}${mode}${set}`, query: `${CSI}${mode}$p` });
    }
  }
  for (const mode of PRIVATE_MODES) {
    for (const set of ["h", "l"]) {
      rows.push({ id: `decrqm private ${mode} ${set}`, setup: `${CSI}?${mode}${set}`, query: `${CSI}?${mode}$p` });
    }
    rows.push({ id: `decrqm private ${mode} at start`, query: `${CSI}?${mode}$p` });
  }
  for (let n = 0; n <= 24; n++) {
    rows.push({ id: `xtwinops ${n}`, query: `${CSI}${n}t` });
  }
  const decrqss = (setting: string): string => `${DCS}$q${setting}${ST}`;
  for (const [id, setup] of [
    ["start", ""],
    ["protected", `${CSI}1"q`],
    ["region", `${CSI}3;10r`],
    ["sgr", `${CSI}1;31m`],
    ["bar", `${CSI}6 q`],
    ["steady underline", `${CSI}4 q`],
  ]) {
    for (const setting of ['"q', '"p', "r", "m", " q", "x", "$}"]) {
      rows.push({ id: `decrqss ${setting} after ${id}`, setup, query: decrqss(setting) });
    }
  }
  rows.push({ id: "decrqss ended by bel", query: `${DCS}$qm${BEL}x` });
  for (let shape = 0; shape <= 7; shape++) {
    rows.push({ id: `decscusr ${shape}`, setup: `${CSI}${shape} q`, query: `${CSI}?12$p${decrqss(" q")}` });
  }
  for (const probe of PROBES) {
    rows.push({ id: `probe ${JSON.stringify(probe)}`, query: `${probe}${CSI}6n${decrqss("m")}` });
  }
  for (let index = 0; index <= 256; index++) {
    rows.push({ id: `osc 4 query ${index}`, query: `${OSC}4;${index};?${BEL}` });
  }
  for (const id of [10, 11, 12]) {
    rows.push({ id: `osc ${id} query`, query: `${OSC}${id};?${BEL}` });
    rows.push({ id: `osc ${id} query st`, query: `${OSC}${id};?${ST}` });
    rows.push({ id: `osc ${id} set`, query: `${OSC}${id};#123456${BEL}${OSC}${id};?${BEL}` });
    for (const spec of COLOR_SPECS) {
      rows.push({ id: `osc ${id} spec ${JSON.stringify(spec)}`, query: `${OSC}${id};${spec}${BEL}${OSC}${id};?${BEL}` });
    }
  }
  for (const spec of COLOR_SPECS) {
    rows.push({ id: `osc 4 spec ${JSON.stringify(spec)}`, query: `${OSC}4;1;${spec}${BEL}${OSC}4;1;?${BEL}` });
  }
  const changed = `${OSC}4;1;#010203;2;#040506${BEL}${OSC}10;#111${BEL}${OSC}11;#222${BEL}${OSC}12;#333${BEL}`;
  const queries = `${OSC}4;1;?;2;?${BEL}${OSC}10;?;?;?${BEL}`;
  rows.push({ id: "osc 104 one index", setup: changed, query: `${OSC}104;1${BEL}${queries}` });
  rows.push({ id: "osc 104 two indices", setup: changed, query: `${OSC}104;1;2${BEL}${queries}` });
  rows.push({ id: "osc 104 all", setup: changed, query: `${OSC}104${BEL}${queries}` });
  rows.push({ id: "osc 104 bad index", setup: changed, query: `${OSC}104;x;300;2${BEL}${queries}` });
  for (const id of [110, 111, 112]) {
    rows.push({ id: `osc ${id}`, setup: changed, query: `${OSC}${id}${BEL}${queries}` });
  }
  rows.push({ id: "osc 4 pairs", query: `${OSC}4;1;?;2;?;300;?;3;?${BEL}` });
  rows.push({ id: "osc 4 set pairs", query: `${OSC}4;1;#111111;bad;#222222;2;#333333${BEL}${queries}` });
  rows.push({ id: "osc 10 runs on", query: `${OSC}10;#aaaaaa;#bbbbbb;#cccccc${BEL}${queries}` });
  rows.push({ id: "osc 11 runs on", query: `${OSC}11;?;#bbbbbb${BEL}${queries}` });
  rows.push({ id: "set then ris", setup: `${changed}${ESC}c`, query: queries });
  rows.push({ id: "restore then ris", setup: `${changed}${OSC}104${BEL}${OSC}110${BEL}${ESC}c`, query: queries });
  rows.push({ id: "decset 1004 unfocused", query: `${CSI}?1004h` });
  rows.push({ id: "decset 1004 twice", query: `${CSI}?1004h${CSI}?1004h` });
  rows.push({ id: "decset 1004;1004", query: `${CSI}?1004;1004h` });
  rows.push({ id: "decset 1004 focused", focused: true, query: `${CSI}?1004h` });
  rows.push({ id: "focus with 1004", setup: `${CSI}?1004h`, query: "", focus: [true, false, false, true] });
  rows.push({ id: "focus without 1004", query: "", focus: [true, false] });
  rows.push({ id: "focus after 1004 reset", setup: `${CSI}?1004h${CSI}?1004l`, query: "", focus: [true] });
  rows.push({ id: "focus kept through ris", focused: true, query: `${ESC}c${CSI}?1004h` });
  return rows;
}

/** A colour as six hex digits. */
function rgb(css: string | undefined): string {
  if (css === undefined || !/^#[0-9a-f]{6}$/i.test(css)) {
    throw new Error(`the theme writes its colours as #rrggbb: ${css}`);
  }
  return css.slice(1).toLowerCase();
}

describe("replies", () => {
  it("are what xterm answers", () => {
    const t = TERMINAL_THEME;
    const ansi = [
      t.black,
      t.red,
      t.green,
      t.yellow,
      t.blue,
      t.magenta,
      t.cyan,
      t.white,
      t.brightBlack,
      t.brightRed,
      t.brightGreen,
      t.brightYellow,
      t.brightBlue,
      t.brightMagenta,
      t.brightCyan,
      t.brightWhite,
    ];
    const header = {
      xterm: XTERM,
      ...OPTIONS,
      foreground: rgb(t.foreground),
      background: rgb(t.background),
      cursor: rgb(t.cursor),
      ansi: ansi.map(rgb),
    };
    const table_rows = rows().map((row) => {
      const reply = answer(row);
      return {
        id: row.id,
        setup: hex(row.setup ?? ""),
        focused: row.focused ?? false,
        query: hex(row.query),
        focus: row.focus ?? [],
        reply: reply === "" ? null : hex(reply),
      };
    });
    check(fixture("replies.json"), table(header, table_rows));
  });
});
