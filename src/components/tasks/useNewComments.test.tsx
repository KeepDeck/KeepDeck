// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { momentOf } from "../../presentation/tasks";
import { useNewComments } from "./useNewComments";

const thread = (count: number) =>
  Array.from({ length: count }, (_, i) => ({ n: i + 1, name: `comment ${i + 1}`, mine: false, who: "lead", at: momentOf(0, 0), body: "said" }));

describe("useNewComments", () => {
  let root: Root;
  let hook: ReturnType<typeof useNewComments>;
  /** The rows the list was asked to show, in order. */
  let asked: string[];
  /** What each render had to say, in order. */
  let said: (string | null)[];

  function Card({ count }: { count: number | null }) {
    hook = useNewComments({ comments: thread(count ?? 0), detailsRead: count !== null }, (row) => asked.push(row));
    said.push(hook.news?.words ?? null);
    return null;
  }
  const show = (count: number | null) => act(() => root.render(<Card count={count} />));

  beforeEach(() => {
    said = [];
    asked = [];
    root = createRoot(document.createElement("div"));
  });
  afterEach(() => act(() => root.unmount()));

  it("announces what comes after the first answer, and nothing of it", () => {
    show(null);
    show(6);
    expect(said.every((words) => words === null)).toBe(true);
    show(8);
    expect(hook.news?.words).toBe("2 new comments");
  });

  it("announces nothing at the foot, not even for one render, and counts from there once the reader leaves it", () => {
    show(6);
    act(() => hook.onFootChange(true));
    show(7);
    act(() => hook.onFootChange(false));
    expect(said.every((words) => words === null)).toBe(true);
    show(8);
    expect(hook.news).toEqual({ words: "1 new comment", row: "comment:8" });
  });

  it("goes when the reader reaches the foot by themselves", () => {
    show(6);
    show(7);
    act(() => hook.onFootChange(true));
    expect(hook.news).toBeNull();
  });

  it("shows the first new comment on a press and goes; the next comment brings it back with one", () => {
    show(6);
    show(8);
    act(() => hook.open());
    expect([hook.news, asked]).toEqual([null, ["comment:7"]]);
    show(9);
    expect(hook.news).toEqual({ words: "1 new comment", row: "comment:9" });
    // The list is asked for nothing until the reader presses again.
    expect(asked).toEqual(["comment:7"]);
  });
});
