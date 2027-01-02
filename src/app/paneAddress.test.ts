import { expect, it } from "vitest";
import { teamedProject } from "../domain/deck/reducer.testSupport";
import { paneAddress } from "./paneAddress";

it("looks up the latest pane and project without rescanning the same roster", () => {
  const project = teamedProject("ws-1", ["pane-1", "pane-2"]);
  let reads = 0;
  const first = { ...project.panes[0], get id() { reads++; return "pane-1"; } };
  const deck = [{ ...project, panes: [first, project.panes[1]] }];
  expect(paneAddress(deck, "pane-2")?.project).toBe(deck[0]);
  const warm = reads;
  expect(warm).toBeGreaterThan(0);
  expect(paneAddress(deck, "missing")).toBeUndefined();
  expect(paneAddress(deck, "pane-1")?.pane).toBe(first);
  expect(reads).toBe(warm);
  const next = [teamedProject("ws-2", ["pane-2"])];
  expect(paneAddress(next, "pane-1")).toBeUndefined();
  expect(paneAddress(next, "pane-2")).toEqual({ project: next[0], pane: next[0].panes[0] });
});
