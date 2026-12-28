import { expect, it } from "vitest";
import { teamedWorkspace } from "../domain/deck/reducer.testSupport";
import { paneAddress } from "./paneAddress";

it("looks up the latest pane and workspace without rescanning the same roster", () => {
  const ws = teamedWorkspace("ws-1", ["pane-1", "pane-2"]);
  let reads = 0;
  const first = { ...ws.panes[0], get id() { reads++; return "pane-1"; } };
  const deck = [{ ...ws, panes: [first, ws.panes[1]] }];
  expect(paneAddress(deck, "pane-2")?.ws).toBe(deck[0]);
  const warm = reads;
  expect(warm).toBeGreaterThan(0);
  expect(paneAddress(deck, "missing")).toBeUndefined();
  expect(paneAddress(deck, "pane-1")?.pane).toBe(first);
  expect(reads).toBe(warm);
  const next = [teamedWorkspace("ws-2", ["pane-2"])];
  expect(paneAddress(next, "pane-1")).toBeUndefined();
  expect(paneAddress(next, "pane-2")).toEqual({ ws: next[0], pane: next[0].panes[0] });
});
