// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { RunSession } from "../domain";
import { RunRuntimeContext, type RunRuntime } from "../runtime";
import { inertViewPorts, managerOf } from "../runPorts.test-support";
import { RunLog } from "./RunLog";

const run = (over: Partial<RunSession> = {}): RunSession => ({
  id: "rs-1",
  workspace: { id: "ws-1", instance: "instance-1" },
  name: "Dev",
  command: "pnpm dev",
  worktree: "/wt/1",
  place: "here",
  status: { kind: "running" },
  terminal: "12",
  ...over,
});

/** The log as it draws a run: the host's terminal view, given what to show
 * (a marker here), or why the spawn failed. */
describe("RunLog", () => {
  let host: HTMLElement;
  let root: Root;
  let runtime: RunRuntime;

  beforeEach(() => {
    runtime = { manager: managerOf(), ctx: inertViewPorts() };
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  const render = (session: RunSession) => act(() => root.render(
    <RunRuntimeContext.Provider value={runtime}>
      <RunLog session={session} interactive />
    </RunRuntimeContext.Provider>,
  ));
  const view = () => host.querySelector<HTMLElement>(".run__log > .terminal-view-of");

  it("shows the run's terminal through the host's view, its links opening from the run's worktree", () => {
    render(run());
    expect(view()?.dataset).toMatchObject({ terminal: "12", input: "true", autofocus: "false", cwd: "/wt/1" });
    expect(host.querySelector(".run__logfail")).toBeNull();
  });

  it("keeps the log readable during shutdown and after exit", () => {
    render(run({ status: { kind: "stopping" } }));
    expect(view()?.dataset.input).toBe("false");
    render(run({ status: { kind: "exited", code: 1 } }));
    expect(view()?.dataset).toMatchObject({ terminal: "12", input: "false" });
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
