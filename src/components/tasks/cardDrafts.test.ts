// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Measure } from "../../ipc/generated/tasks/Measure";
import { useComposer } from "./useComposer";

// The comment field of the open task's card, driven bare. Its rules are
// composer.ts's, tested there; here is the state between them, over a write
// whose answer the test holds.

let root: Root;
let composer: ReturnType<typeof useComposer>;
let answer: (landed: boolean) => Promise<void>;
let measured: boolean;

const written = vi.fn(
  (_taskId: string, _text: string) =>
    new Promise<boolean>((resolve) => {
      answer = (landed) => act(async () => resolve(landed));
    }),
);
const once = <T,>(value: T) => (measured ? Promise.resolve(value) : new Promise<T>(() => {}));
const measure = (_field: string, text: string) => once<Measure>({ kept: text.length, cap: 10, problem: null });

function Probe() {
  composer = useComposer("task-1", measure, written);
  return null;
}
const doing = (what: () => void) => act(async () => what());

beforeEach(async () => {
  written.mockClear();
  measured = true;
  root = createRoot(document.createElement("div"));
  await doing(() => root.render(createElement(Probe)));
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
});

it("writes nothing the board has not measured", async () => {
  measured = false;
  await act(async () => root.unmount());
  root = createRoot(document.createElement("div"));
  await doing(() => root.render(createElement(Probe)));
  await doing(() => composer.type("a note"));
  await doing(() => composer.send());
  expect(written).not.toHaveBeenCalled();
});
