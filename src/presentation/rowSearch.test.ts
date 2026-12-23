import { describe, expect, it } from "vitest";
import { matching } from "./rowSearch";

describe("what a typed text leaves", () => {
  const rows = [
    { value: "a", key: "task-12", name: "Fix the label row", aside: "2 of 8 done" },
    { value: "b", key: "task-3", name: "Every pane is cut", aside: "unassigned" },
    { value: "c", name: "Tracker audit", also: "tracker-picker-palette" },
  ];
  const left = (text: string) => matching([{ title: "All", items: rows }], text).flatMap((section) => section.items.map((row) => row.value));

  it("asks every word, in any order, of the number, the name and what else it is found by", () => {
    expect(left("row label")).toEqual(["a"]);
    expect(left("ROW  Label ")).toEqual(["a"]);
    expect(left("label pane")).toEqual([]);
    expect(left("task-3")).toEqual(["b"]);
    expect(left("task-3 cut")).toEqual(["b"]);
    expect(left("tracker-picker-palette")).toEqual(["c"]);
    expect(left("   ")).toEqual(["a", "b", "c"]);
  });

  it("finds words, not letters that come in order, and never by what stands at the end", () => {
    // e-p-i-c stand in order in "Every pane is cut".
    expect(left("epic")).toEqual([]);
    expect(left("done")).toEqual([]);
    expect(left("unassigned")).toEqual([]);
  });
});
