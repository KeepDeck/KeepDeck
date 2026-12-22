// @vitest-environment happy-dom
import { act, useRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { useReturn } from "./useReturn";

const PLACE = { row: "comment:1", nth: 0, openLines: new Set<string>(), link: "task-2" };

let host: HTMLElement;
let root: Root;
beforeEach(() => {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function Card({ drawn, show }: { drawn: boolean; show(row: string): void }) {
  const card = useRef<HTMLElement>(null);
  useReturn(card, PLACE, true, show);
  return (
    <aside ref={card}>
      {drawn && (
        <div data-row="comment:1">
          <button data-task="task-2" />
        </div>
      )}
    </aside>
  );
}

const link = () => host.querySelector<HTMLElement>("button");
const frames = (count: number) =>
  act(async () => {
    for (let frame = 0; frame < count; frame += 1) await new Promise((resolve) => requestAnimationFrame(resolve));
  });

describe("useReturn", () => {
  it("lands on the link only once it stands still", async () => {
    const show = vi.fn();
    act(() => root.render(<Card drawn show={show} />));
    let top = 0;
    let moves = true;
    vi.spyOn(present(link(), "the link"), "getBoundingClientRect").mockImplementation(() => new DOMRect(0, moves ? (top += 10) : top, 10, 10));
    const into = vi.spyOn(present(link(), "the link"), "scrollIntoView");
    await frames(6);
    expect(document.activeElement).toBe(document.body);
    expect(into).not.toHaveBeenCalled();
    moves = false;
    await frames(6);
    expect(document.activeElement).toBe(link());
    expect(into).toHaveBeenCalledTimes(1);
    expect(show).not.toHaveBeenCalled();
  });

  it("asks the list once for a row that is not drawn, or is no longer, and lands when it is", async () => {
    const show = vi.fn();
    act(() => root.render(<Card drawn show={show} />));
    act(() => root.render(<Card drawn={false} show={show} />));
    await frames(4);
    expect(show.mock.calls).toEqual([["comment:1"]]);
    act(() => root.render(<Card drawn show={show} />));
    await frames(6);
    expect(document.activeElement).toBe(link());
    expect(show).toHaveBeenCalledTimes(1);
  });
});
