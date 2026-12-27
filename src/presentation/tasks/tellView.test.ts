import { describe, expect, it } from "vitest";
import type { AgentDown, AgentLifecycle } from "../../domain/deck";
import type { PaneActivity } from "../../domain/status";
import { tellText, tellView } from "./tellView";

const UP: AgentLifecycle = { kind: "running" };
const WORKING: PaneActivity = { state: "working", since: 1 };
const waits = (reason: "permission" | "question"): PaneActivity => ({ state: "waiting", since: 1, reason });

describe("telling whoever runs the board", () => {
  it("types the task's number with room to write on", () => {
    expect(tellText("task-7")).toBe("task-7 ");
  });

  it("is offered by their address while their terminal keeps what is typed: working, quiet, on its way up", () => {
    const offered = { label: "Tell chief", tip: "Put this task's number in chief's input line", refused: false };
    expect(tellView("chief", UP, WORKING, false)).toEqual(offered);
    expect(tellView("chief", UP, { state: "ready", since: 1 }, false)).toEqual(offered);
    expect(tellView("chief", UP, undefined, false)).toEqual(offered);
    expect(tellView("chief", { kind: "starting" }, undefined, false)).toEqual(offered);
  });

  it("blocks input on an early prompt without attributing it to the new launch", () => {
    expect(tellView("lead", { kind: "restarting" }, waits("question"), false)).toMatchObject({ refused: true, tip: "lead is restarting" });
    expect(tellView("lead", { kind: "starting" }, waits("question"), false)).toMatchObject({ refused: true, tip: "lead is starting" });
  });

  it("is off while they wait for an answer, which a typed digit could give", () => {
    for (const reason of ["permission", "question"] as const) {
      expect(tellView("lead", UP, waits(reason), false)).toMatchObject({ refused: true, tip: "lead waits for your answer — give it in its pane first" });
    }
  });

  it("is off with their agent down, and says how it stands — not by what it said last", () => {
    const down = (why: AgentDown) => tellView("lead", { kind: why }, waits("question"), false);
    expect(down("suspended")).toMatchObject({ refused: true, tip: "lead is suspended" });
    expect(down("exited")).toMatchObject({ refused: true, tip: "lead has exited" });
    expect(tellView("lead", null, undefined, false)).toMatchObject({ refused: true, tip: "lead's agent is not running" });
  });

  it("is off with nobody who runs the board, and while the app asks something over Tasks", () => {
    expect(tellView(null, null, undefined, false)).toEqual({ label: "Tell the lead", tip: "Nobody on the team runs its board", refused: true });
    expect(tellView("lead", UP, WORKING, true)).toMatchObject({ refused: true, tip: "Answer what the app asks first" });
  });
});
