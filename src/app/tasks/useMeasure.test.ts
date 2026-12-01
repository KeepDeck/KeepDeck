// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { log } from "../../ipc/log";
import { useMeasure } from "./useMeasure";

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
});

/** Every text asked, with the answer the test gives it. */
const asked: { text: string; answer: (kept: number) => void }[] = [];
const measure = (text: string) => new Promise<number>((resolve) => asked.push({ text, answer: resolve }));

let shown: number | null = null;
function Probe({ text, door = measure }: { text: string; door?: (text: string) => Promise<number> }) {
  shown = useMeasure(text, door);
  return null;
}
const type = (text: string) => act(() => root.render(createElement(Probe, { text })));
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

describe("useMeasure", () => {
  beforeEach(() => {
    asked.length = 0;
    shown = null;
  });

  it("asks at each change of the text, and never holds the typing for the answer", () => {
    type("a");
    type("ab");
    type("ab");
    expect(asked.map((ask) => ask.text)).toEqual(["a", "ab"]);
    expect(shown).toBeNull();
  });

  it("keeps the answer for the text typed last, whatever order the answers come in", async () => {
    type("a");
    type("ab");
    asked[1].answer(2);
    asked[0].answer(1);
    await settle();
    expect(shown).toBe(2);
  });

  it("keeps the last answer shown while the next is out", async () => {
    type("a");
    asked[0].answer(1);
    await settle();
    type("ab");
    expect(shown).toBe(1);
    asked[1].answer(2);
    await settle();
    expect(shown).toBe(2);
  });

  it("keeps the answer shown when a measure fails, and says so in the log", async () => {
    const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
    onTestFinished(() => warn.mockRestore());
    type("a");
    asked[0].answer(1);
    await settle();
    act(() => root.render(createElement(Probe, { text: "ab", door: () => Promise.reject(new Error("the board is off")) })));
    await settle();
    expect(shown).toBe(1);
    expect(warn).toHaveBeenCalledWith("web:tasks", "the text was not measured — the board is off");
  });

  it("asks through the door the latest render handed it", () => {
    const other: string[] = [];
    type("a");
    act(() => root.render(createElement(Probe, { text: "ab", door: (text) => (other.push(text), new Promise<number>(() => {})) })));
    expect(asked.map((ask) => ask.text)).toEqual(["a"]);
    expect(other).toEqual(["ab"]);
  });
});
