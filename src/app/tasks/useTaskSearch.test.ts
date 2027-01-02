// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { TextAnswer } from "../../presentation/tasks/foundView";
import { boardRig } from "./testSupport";
import { SEARCH_DELAY_MS, useTaskSearch } from "./useTaskSearch";

let root: Root;
beforeEach(() => {
  vi.useFakeTimers();
  root = createRoot(document.createElement("div"));
});
afterEach(() => {
  act(() => root.unmount());
  vi.useRealTimers();
});

/** The hook over a door whose answers the test gives: each found task is
 * named by the text it answers. */
function searching(palette?: { life: number; teams: Record<string, string> }) {
  const asked: { project: string; text: string; answer(id: string): void; fail(): void }[] = [];
  const { access, warned } = boardRig({
    search: (project, text) =>
      new Promise((resolve, reject) =>
        asked.push({
          project,
          text,
          answer: (id) => resolve({ life: 1, version: 1, rev: 1, answer: { hits: [{ id, number: false, title: [], snippet: null }], more: false } }),
          fail: () => reject(new Error("no answer")),
        }),
      ),
  });
  const seen: { now: TextAnswer | null } = { now: null };
  function Probe({ text, board }: { text: string; board: unknown }) {
    seen.now = useTaskSearch(access, "ws-1", text, board, palette, typeof board === "number" ? board : undefined);
    return null;
  }
  const board = {};
  const type = (text: string, on: unknown = board) => act(() => root.render(createElement(Probe, { text, board: on })));
  const pause = (ms = SEARCH_DELAY_MS) => act(() => vi.advanceTimersByTimeAsync(ms));
  const found = () => seen.now && [seen.now.text, seen.now.matches?.hits.map((hit) => hit.id) ?? null];
  const ask = (at: number) => present(asked[at], `ask ${at}`);
  return { asked, warned, type, pause, found, ask };
}

describe("useTaskSearch", () => {
  it("asks once the typing pauses, for the text trimmed, and never for an empty one", async () => {
    const { asked, type, pause } = searching();
    type("");
    await pause();
    type("l");
    await pause(SEARCH_DELAY_MS - 1);
    type("li");
    await pause(SEARCH_DELAY_MS - 1);
    expect(asked).toEqual([]);
    await pause(1);
    type("li ");
    await pause();
    expect(asked.map(({ project, text }) => [project, text])).toEqual([["ws-1", "li"]]);
  });

  it("throws away the answer to an older text, and keeps the last one up until the new one lands", async () => {
    const { type, pause, found, ask } = searching();
    type("li");
    await pause();
    type("limits");
    await pause();
    ask(1).answer("task-2");
    await pause(0);
    ask(0).answer("task-1");
    await pause(0);
    expect(found()).toEqual(["limits", ["task-2"]]);
    type("limitsx");
    await pause();
    expect(found()).toEqual(["limits", ["task-2"]]);
    ask(2).answer("task-3");
    await pause(0);
    expect(found()).toEqual(["limitsx", ["task-3"]]);
  });

  it("holds nothing with the text cleared, nor for the next one until it is answered", async () => {
    const { type, pause, found, ask } = searching();
    type("li");
    await pause();
    ask(0).answer("task-1");
    await pause(0);
    type("");
    expect(found()).toBeNull();
    type("bell");
    expect(found()).toBeNull();
  });

  it("withholds palette answers from a previous snapshot while the board catches up", async () => {
    const { type, pause, ask, found } = searching({ life: 1, teams: {} });
    type("li", 1);
    await pause();
    ask(0).answer("task-2");
    await pause(0);
    expect(found()).toEqual(["li", ["task-2"]]);
    type("li", 2);
    expect(found()).toBeNull();
    await pause();
    ask(1).answer("task-2");
    await pause(0);
    expect(found()).toBeNull();
  });

  it("asks again when the board changes", async () => {
    const { asked, type, pause } = searching();
    type("li");
    await pause();
    type("li", { changed: true });
    await pause();
    expect(asked.map(({ text }) => text)).toEqual(["li", "li"]);
  });

  it("on a board that keeps changing takes what lands, and nothing older over it", async () => {
    const { asked, type, pause, found, ask } = searching();
    type("li");
    // Changes closer together than the pause put no ask off.
    for (let at = 0; at < 4; at++) {
      await pause(SEARCH_DELAY_MS / 2);
      type("li", { at });
    }
    expect(asked).toHaveLength(2);
    ask(0).answer("task-1");
    await pause(0);
    expect(found()).toEqual(["li", ["task-1"]]);
    await pause();
    ask(2).answer("task-3");
    await pause(0);
    ask(1).answer("task-2");
    await pause(0);
    expect(found()).toEqual(["li", ["task-3"]]);
  });

  it("says a search that was not answered, and logs why", async () => {
    const { warned, type, pause, found, ask } = searching();
    type("li");
    await pause();
    ask(0).fail();
    await pause(0);
    expect(found()).toEqual(["li", null]);
    expect(warned).toEqual(["tasks: a search of ws-1 was not answered — no answer"]);
  });
});
