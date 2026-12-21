import { expect, it } from "vitest";
import { endAsyncQuestions, foldAsyncQuestions, isAsyncQuestions } from "./asyncQuestions";

// What the pane shows for these is tested through the deck's tracker, in
// integration/codexAsyncQuestions.test.ts. Here: what that cannot see.

const ask = (turn: string, call: string) => ({
  hook_event_name: "PostToolUse", turn_id: turn, tool_use_id: call,
  tool_name: "request_user_input_async", tool_input: { questions: [{ title: "Which one?" }] },
});

it("an ended turn opens nothing more, though its hook comes late", () => {
  const ended = endAsyncQuestions(foldAsyncQuestions(undefined, ask("t1", "one")));
  expect(ended.open.size).toBe(0);
  expect(foldAsyncQuestions(ended, ask("t1", "late"))).toBe(ended);
});

it("keeps its identity while nothing moves, so an unrelated hook commits nothing", () => {
  const asked = foldAsyncQuestions(undefined, ask("t1", "one"));
  expect(foldAsyncQuestions(asked, ask("t1", "one"))).toBe(asked);
  for (const hook_event_name of ["PreModelRequest", "PostToolUse", "PermissionRequest"]) {
    expect(foldAsyncQuestions(asked, { hook_event_name, turn_id: "t1" }), hook_event_name).toBe(asked);
  }
});

it("knows its own checkpoint from anything else the host hands back", () => {
  expect(isAsyncQuestions(foldAsyncQuestions(undefined, ask("t1", "one")))).toBe(true);
  for (const value of [undefined, null, {}, { ended: false, open: ["one"] }, { turn: 1, ended: false, open: new Set() }]) {
    expect(isAsyncQuestions(value)).toBe(false);
  }
});
