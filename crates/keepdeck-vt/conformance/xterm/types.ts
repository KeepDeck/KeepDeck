// The values of xterm's `const enum`s from `common/Types`, which the
// generators' runtime reads here: they live in a declaration file esbuild
// cannot read (`common/Types.d.ts:66-69, 93-98, 291-315, 349-361,
// 416-434`). `vitest.vt.config.ts` resolves `common/Types` to this file; the
// type check reads xterm's declarations themselves, and `typesCheck.ts` holds
// these values to them.

export enum ScrollSource {
  TERMINAL,
  VIEWPORT,
}

export enum KeyboardResultType {
  SEND_KEY,
  SELECT_ALL,
  PAGE_UP,
  PAGE_DOWN,
}

export enum CoreMouseButton {
  LEFT = 0,
  MIDDLE = 1,
  RIGHT = 2,
  NONE = 3,
  WHEEL = 4,
  AUX1 = 8,
  AUX2 = 9,
  AUX3 = 10,
  AUX4 = 11,
  AUX5 = 12,
  AUX6 = 13,
  AUX7 = 14,
  AUX8 = 15,
}

export enum CoreMouseAction {
  UP = 0,
  DOWN = 1,
  LEFT = 2,
  RIGHT = 3,
  MOVE = 32,
}

export enum CoreMouseEventType {
  NONE = 0,
  DOWN = 1,
  UP = 2,
  DRAG = 4,
  MOVE = 8,
  WHEEL = 16,
}

export enum ColorRequestType {
  REPORT = 0,
  SET = 1,
  RESTORE = 2,
}

export enum SpecialColorIndex {
  FOREGROUND = 256,
  BACKGROUND = 257,
  CURSOR = 258,
}
