// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { NotRead } from "../../ipc/generated/tasks/NotRead";
import { LAST_LIFE, heldAt } from "../../presentation/tasks/published.test-support";
import type { BoardDoors } from "./useBoardDialog";
import { useGlance, useGlances } from "./useGlance";

let root: Root;
beforeEach(() => {
  root = createRoot(document.body.appendChild(document.createElement("div")));
});
afterEach(() => act(() => root.unmount()));

const TEAMS = [{ id: "team-1", name: "api" }];
const { board } = heldAt(LAST_LIFE.life, LAST_LIFE.version);
/** What was read, each let go by the test. */
let asked: { id: string; answer: (body: string) => void; refuse: (why: unknown) => void }[];
const task: BoardDoors["task"] = (_, id, read) =>
  new Promise((resolve, reject) => {
    expect(read).toEqual({ kind: "details" });
    asked.push({
      id,
      answer: (body) => resolve({ life: 1, version: 1, rev: null, answer: { kind: "details", task: { uid: id, id, body, bodyV: 1, comments: [], briefs: [], log: [], handIn: null } } }),
      refuse: reject,
    });
  });
const warn = vi.fn();
beforeEach(() => {
  asked = [];
  warn.mockClear();
});

let brief: string | null | undefined;
function Probe({ id, now }: { id: string; now: number }) {
  brief = useGlance(id, useGlances({ doors: { task }, warn }, "ws-1", board, "team-1", TEAMS, now))?.brief;
  return null;
}
const looks = (id: string, now = 0) => act(() => root.render(createElement(Probe, { id, now })));
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

describe("a glance at a linked task", () => {
  it("shows what the page holds at once, reads the task once while it is looked at, and tells its brief once that came", async () => {
    looks("task-1");
    expect(brief).toBeNull();
    // The clock and the board go on: it is not read again.
    looks("task-1", 60_000);
    expect(asked.map(({ id }) => id)).toEqual(["task-1"]);
    asked[0].answer("Its brief.");
    await settle();
    expect(brief).toBe("Its brief.");
  });

  it("lets go an answer that comes once another is looked at", async () => {
    looks("task-1");
    looks("task-2");
    asked[1].answer("Of the second.");
    await settle();
    asked[0].answer("Of the first.");
    await settle();
    expect(brief).toBe("Of the second.");
    // Nor does what was read of it stand for the next.
    looks("task-3");
    expect(brief).toBeNull();
  });

  it("says nothing of a refusal, and anything else that went wrong goes to the log", async () => {
    looks("task-1");
    const refused: NotRead = { kind: "board", refusal: { kind: "off" } };
    asked[0].refuse(refused);
    await settle();
    expect([brief, warn.mock.calls]).toEqual([null, []]);
    looks("task-2");
    asked[1].refuse(new Error("the bridge is down"));
    await settle();
    expect(brief).toBeNull();
    expect(present(warn.mock.calls[0], "a line of the log")[0]).toContain("the bridge is down");
  });
});
