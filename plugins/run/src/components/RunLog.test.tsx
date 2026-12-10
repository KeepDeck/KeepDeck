// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { RunSession } from "../domain";
import { setRuntime } from "../runtime";
import { inertViewPorts, managerOf } from "../runPorts.test-support";
import { RunLog } from "./RunLog";

const run = (over: Partial<RunSession> = {}): RunSession => ({
  id: "rs-1",
  workspace: { id: "ws-1", instance: "instance-1" },
  name: "Dev",
  command: "pnpm dev",
  worktree: "/wt/1",
  status: { kind: "running" },
  terminal: "12",
  ...over,
});

/** The log as it draws a run: the host's terminal view, given what to show
 * (a marker here), or why the spawn failed. */
describe("RunLog", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    setRuntime({ manager: managerOf(), ctx: inertViewPorts() });
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    setRuntime(null);
    document.body.innerHTML = "";
  });

  const render = (session: RunSession, input = false) => act(() => root.render(createElement(RunLog, { session, input })));
  const view = () => host.querySelector<HTMLElement>(".run__log > .terminal-view-of");

  it("shows the run's terminal through the host's view, its links opening from the run's worktree", () => {
    render(run());
    expect(view()?.dataset).toMatchObject({ terminal: "12", input: "false", cwd: "/wt/1" });
    expect(host.querySelector(".run__logfail")).toBeNull();
  });

  it("lets the person's input through only while it is armed", () => {
    render(run(), true);
    expect(view()?.dataset.input).toBe("true");
    render(run(), false);
    expect(view()?.dataset.input).toBe("false");
  });

  it("keeps showing the terminal after the program exits", () => {
    render(run({ status: { kind: "exited", code: 1 } }));
    expect(view()?.dataset.terminal).toBe("12");
  });

  it("says why the spawn failed, selectable, where the log would be", () => {
    render(run({ terminal: null, status: { kind: "failed", message: "No such file or directory (os error 2)" } }));
    expect(view()).toBeNull();
    const failed = host.querySelector(".run__log > .run__logfail.kd-selectable");
    expect(failed?.textContent).toBe("spawn failed: No such file or directory (os error 2)");
  });

  it("shows nothing while the spawn is out", () => {
    render(run({ terminal: null }));
    expect(host.querySelector(".run__log")?.children.length).toBe(0);
  });
});
