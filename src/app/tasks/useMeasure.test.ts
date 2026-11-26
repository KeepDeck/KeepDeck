// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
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
function Probe({ text }: { text: string }) {
  shown = useMeasure(text, measure);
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
});
