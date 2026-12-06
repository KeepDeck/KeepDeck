// Holds the shim in `types.ts` to xterm's declarations: each `const enum`
// the generators read has the same members with the same values, or
// `tsc -p crates/keepdeck-vt/conformance` fails. An @xterm/xterm update that
// renumbers one would otherwise generate wrong fixtures.

import type * as Xterm from "common/Types";

import type * as Shim from "./types";

type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;
type Holds<T extends true> = T;

/** Each member's value, by name, as text. */
type Values<E extends Record<string, number | string>> = { [K in keyof E]: `${E[K]}` };

export type Checked = [
  Holds<Same<Values<typeof Shim.ScrollSource>, Values<typeof Xterm.ScrollSource>>>,
  Holds<Same<Values<typeof Shim.KeyboardResultType>, Values<typeof Xterm.KeyboardResultType>>>,
  Holds<Same<Values<typeof Shim.CoreMouseButton>, Values<typeof Xterm.CoreMouseButton>>>,
  Holds<Same<Values<typeof Shim.CoreMouseAction>, Values<typeof Xterm.CoreMouseAction>>>,
  Holds<Same<Values<typeof Shim.CoreMouseEventType>, Values<typeof Xterm.CoreMouseEventType>>>,
  Holds<Same<Values<typeof Shim.ColorRequestType>, Values<typeof Xterm.ColorRequestType>>>,
  Holds<Same<Values<typeof Shim.SpecialColorIndex>, Values<typeof Xterm.SpecialColorIndex>>>,
];
