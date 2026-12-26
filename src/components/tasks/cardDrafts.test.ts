// @vitest-environment happy-dom
import { act, createElement, useMemo } from "react";
import { createRoot, type Root } from "react-dom/client";
import type { Written } from "../../presentation/tasks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { createBoardMemory, type BoardMemory } from "../../app/testing";
import { useComposer } from "./useComposer";

// The comment field of the open task's card, driven bare. Its rules are
// composer.ts's, tested there; here is the state between them, over a write
// whose answer the test holds.

let root: Root;
let composer: ReturnType<typeof useComposer>;
let answer: (landed: boolean) => Promise<void>;
let measured: boolean;
let memory: BoardMemory;
/** The task the card is on. */
let card: string;

const written = vi.fn(
  (_taskId: string, _text: string) =>
    new Promise<Written>((resolve) => {
      answer = (landed) => act(async () => resolve(landed ? { ok: true } : { ok: false, why: { kind: "unanswered" } }));
    }),
);
const once = <T,>(value: T) => (measured ? Promise.resolve(value) : new Promise<T>(() => {}));
const measure = (_field: string, text: string) => once<Measure>({ kept: text.length, cap: 10, problem: null });

function Probe({ id }: { id: string }) {
  const kept = useMemo(() => memory.comment("ws-1", `uid-${id}`), [id]);
  composer = useComposer(id, kept, measure, written);
  return null;
}
/** The card of the task `id`, made anew as the dialog makes it. */
const opens = (id: string) => {
  card = id;
  return doing(() => root.render(createElement(Probe, { key: card, id: card })));
};
const doing = (what: () => void) => act(async () => what());

beforeEach(async () => {
  written.mockClear();
  measured = true;
  memory = createBoardMemory({ listen: () => () => {} });
  root = createRoot(document.createElement("div"));
  await opens("task-1");
});
afterEach(() => act(() => root.unmount()));

describe("the comment field", () => {
  it("sends its draft once, and keeps what was typed while the send was out", async () => {
    await doing(() => composer.type("first"));
    expect(composer.count?.text).toBe("5/10");
    await doing(() => composer.send());
    expect(composer.sendable).toBe(false);
    await doing(() => composer.send());
    expect(written.mock.calls).toEqual([["task-1", "first"]]);
    await doing(() => composer.type("first and more"));
    await answer(true);
    expect(composer.draft).toBe("first and more");
    expect(composer.sendable).toBe(true);
  });

  it("clears once the comment is accepted, and keeps a refused one", async () => {
    await doing(() => composer.type("a note"));
    await doing(() => composer.send());
    await answer(false);
    expect(composer.draft).toBe("a note");
    await doing(() => composer.send());
    await answer(true);
    expect(composer.draft).toBe("");
    expect(written).toHaveBeenCalledTimes(2);
  });

  it.each([
    { accepted: false, left: "for one" },
    { accepted: true, left: "" },
  ])("finishes the draft that was sent, though the card is on another task when the answer comes (accepted: $accepted)", async ({ accepted, left }) => {
    await opens("task-1");
    await doing(() => composer.type("for one"));
    await doing(() => composer.send());
    await opens("task-2");
    expect(composer.draft).toBe("");
    // The very same words: another task's, not the ones that were sent.
    await doing(() => composer.type("for one"));
    await answer(accepted);
    expect(composer.draft).toBe("for one");
    await opens("task-1");
    expect(composer.draft).toBe(left);
    expect(written.mock.calls).toEqual([["task-1", "for one"]]);
  });
});

it("writes nothing the board has not measured", async () => {
  measured = false;
  await act(async () => root.unmount());
  root = createRoot(document.createElement("div"));
  await opens("task-1");
  await doing(() => composer.type("a note"));
  await doing(() => composer.send());
  expect(written).not.toHaveBeenCalled();
});
