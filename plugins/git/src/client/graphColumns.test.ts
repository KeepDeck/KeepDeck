import { expect, it } from "vitest";
import { columnPair, graphLayout, readGraphWidths } from "./graphColumns";

it("keeps the message legible in a narrow dock without losing wider preferences", () => {
  const saved = readGraphWidths({ graph: 840, author: 200, date: 240, sha: 80, refs: 160, message: -1, bogus: 300 });
  expect(readGraphWidths({ graph: Infinity, date: 5000, author: 1.5, sha: "90" })).toEqual({});
  for (const width of [270, 380, 440, 660, 690, 939, 940, 1450]) {
    const { keys, sizes } = graphLayout(width, saved);
    expect(keys.reduce((sum, key) => sum + sizes[key], 0)).toBe(width);
    expect(sizes.message).toBeGreaterThanOrEqual(94);
  }
  expect(graphLayout(270, saved).keys).toEqual(["graph", "message", "sha"]);
  expect(graphLayout(1450, saved).keys).toEqual(["graph", "refs", "message", "author", "date", "sha"]);
  expect(graphLayout(2000, saved).sizes).toMatchObject({ graph: 840, refs: 160, author: 200 });
});

it("limits dragging to the adjacent visible columns at either end of the range", () => {
  const table = graphLayout(900);
  const pair = columnPair(table, 1);
  if (!pair) throw new Error("Missing message separator");
  expect(pair.left).toBe("message");
  expect(pair.right).toBe("author");
  const shrink = pair.resize(-3000);
  const grow = pair.resize(3000);
  expect(shrink.message).toBe(pair.min);
  expect(grow.message).toBe(pair.max);
  for (const sizes of [shrink, grow]) {
    expect(sizes.message + sizes.author).toBe(table.sizes.message + table.sizes.author);
    expect(sizes).toMatchObject({ date: table.sizes.date, graph: table.sizes.graph, sha: table.sizes.sha });
  }
});

it("transfers only the edited pair's preferred widths when the dock compresses them", () => {
  const saved = { graph: 448, refs: 146, author: 266, date: 202, sha: 98 };
  const narrow = graphLayout(720, saved);
  const pair = columnPair(narrow, narrow.keys.indexOf("author"));
  if (!pair) throw new Error("Missing author separator");
  expect(pair.preferences(0)).toBeUndefined();
  const next = readGraphWidths(pair.preferences(16));
  const released = graphLayout(720, next).sizes;
  expect(released).toEqual({ ...narrow.sizes, author: narrow.sizes.author + 16, date: narrow.sizes.date - 16 });
  expect(pair.resize(16)).toEqual(released);
  // The dock fitted half the preferred excess above each minimum.
  expect(graphLayout(1450, next).sizes).toMatchObject({ ...saved, author: 298, date: 170 });
});

it("resizes only the message neighbour and leaves responsive defaults unset", () => {
  const saved = { graph: 448, refs: 146, author: 266, date: 202, sha: 98 };
  const narrow = graphLayout(720, saved);
  const pair = columnPair(narrow, narrow.keys.indexOf("message"));
  if (!pair) throw new Error("Missing message separator");
  const next = readGraphWidths(pair.preferences(16));
  expect(next).toEqual({ ...saved, author: 226 });
  expect(graphLayout(720, next).sizes.author).toBe(narrow.sizes.author - 16);
  expect(graphLayout(1450, next).sizes).toMatchObject(next);

  const dock = graphLayout(640, { refs: 150 });
  expect(columnPair(dock, 0)?.preferences(8)).toEqual({ refs: 150, graph: 78 });
});
