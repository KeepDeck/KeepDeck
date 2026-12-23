// @vitest-environment happy-dom
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { BoardLine } from "./BoardLine";

describe("BoardLine", () => {
  it("keeps each key it names whole, and its words as they are", () => {
    const words = "The parent task-5100 waits on task-5001, and “task-list” is no key";
    const host = document.createElement("div");
    host.innerHTML = renderToStaticMarkup(<BoardLine tone="alarm" words={words} />);
    expect([...host.querySelectorAll(".tasks__key-word")].map((key) => key.textContent)).toEqual(["task-5100", "task-5001"]);
    expect(host.querySelector('[role="alert"]')?.textContent).toBe(words);
  });
});
