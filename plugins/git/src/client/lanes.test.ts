import type { GitGraphRow } from "@keepdeck/plugin-api";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { Lane } from "./Lane";
import { createLanes, incomingColumns, laneX, type LaneRow } from "./lanes";

function commit(oid: string, ...parents: string[]): GitGraphRow {
  return { oid, parents, author: "Test", timestamp: 0, subject: oid, authorTruncated: false, subjectTruncated: false };
}

function draw(row: LaneRow) {
  return renderToStaticMarkup(createElement(Lane, { row, width: row.width }));
}

it("carries a merge across rows 127/128 and joins its branches at one shared parent", () => {
  const { append } = createLanes();
  for (let i = 0; i < 127; i++) append(commit(String(i), String(i + 1)));
  const merge = append(commit("127", "main", "topic"));
  const prior = draw(merge);
  const topic = append(commit("topic", "base"));
  const main = append(commit("main", "base"));
  const base = append(commit("base"));

  expect([...incomingColumns(merge)]).toEqual([merge.column]);
  expect(merge.parents).toEqual([main.column, topic.column]);
  expect(main.column).toBe(merge.column);
  expect([...incomingColumns(topic)]).toEqual([0, 1]);
  expect(topic.parents).toEqual([base.column]);
  expect(main.parents).toEqual([base.column]);
  expect([...incomingColumns(base)]).toEqual([base.column]);
  expect(base.parents).toEqual([]);
  expect(draw(merge)).toBe(prior);
});

it("starts new tips without a line above and reuses a closed slot without moving live branches", () => {
  const { append } = createLanes();
  const tip = append(commit("tip", "a", "b", "c", "b"));
  expect(tip.parents).toEqual([0, 1, 2]);
  const boundary = append(commit("b"));
  expect(boundary.parents).toEqual([]);
  const other = append(commit("other", "a", "d"));
  expect([...incomingColumns(other)]).toEqual([0, 2]);
  expect(other.column).toBe(boundary.column);
  expect(other.parents).toEqual([0, 1]);
  expect(append(commit("c")).column).toBe(2);
  expect(append(commit("d")).column).toBe(1);
  expect(append(commit("a")).column).toBe(0);
  const isolated = append(commit("isolated"));
  expect([...incomingColumns(isolated)]).toEqual([]);
  expect(isolated.width).toBe(20);
});

it("shares unchanged edges for 10k rows and batches the full width of a wide octopus", () => {
  const { append } = createLanes();
  const sides = Array.from({ length: 999 }, (_, i) => "side-" + i);
  const octopus = append(commit("merge", "1", ...sides));
  const history: LaneRow[] = [];
  for (let i = 1; i < 9000; i++) history.push(append(commit(String(i), String(i + 1))));
  history.push(append(commit("9000")));
  for (const id of sides) append(commit(id));

  expect(new Set(history.map((row) => row.incoming)).size).toBe(1);
  expect([...incomingColumns(history[0])]).toEqual(octopus.parents);
  const end = laneX(999);
  expect(octopus.width).toBeGreaterThan(end);
  const svg = draw(history[0]);
  expect(svg).toContain('height="34"');
  expect(svg).toContain(`M${end} 0V34`);
  expect(draw(octopus)).toContain(`${end} 34`);
  expect(svg.match(/<path /g)?.length).toBeLessThan(10);
});
