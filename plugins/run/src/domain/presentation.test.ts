import { describe, expect, it } from "vitest";
import { logOf, openInTitle, spawnFailedText, takesInput } from "./presentation";
import type { RunSession } from "./sessions";

const run = (over: Partial<RunSession> = {}): RunSession => ({
  id: "rs-1",
  workspace: { id: "ws-1", instance: "i-1" },
  name: "Dev",
  command: "pnpm dev",
  worktree: "/wt",
  status: { kind: "running" },
  terminal: null,
  ...over,
});

describe("logOf", () => {
  it("shows the run's terminal while it has one — after its exit too", () => {
    expect(logOf(run({ terminal: "12" }))).toEqual({ kind: "terminal", terminal: "12" });
    expect(logOf(run({ terminal: "12", status: { kind: "exited", code: 1 } }))).toEqual({ kind: "terminal", terminal: "12" });
  });

  it("says why when the spawn failed, and shows nothing while it spawns", () => {
    expect(logOf(run({ status: { kind: "failed", message: "No such file or directory" } }))).toEqual({
      kind: "failed",
      text: "spawn failed: No such file or directory",
    });
    expect(logOf(run())).toEqual({ kind: "starting" });
  });
});

describe("spawnFailedText", () => {
  it("names the failure and keeps the OS's reason", () => {
    expect(spawnFailedText("no such file or directory")).toBe("spawn failed: no such file or directory");
  });
});

describe("takesInput", () => {
  it("takes input only for the armed terminal of a running program", () => {
    const live = run({ terminal: "12" });
    expect(takesInput(live, "12")).toBe(true);
    expect(takesInput(live, null)).toBe(false);
    expect(takesInput(run(), null)).toBe(false);
    expect(takesInput(run({ terminal: "13" }), "12")).toBe(false);
    expect(takesInput(run({ ...live, status: { kind: "stopping" } }), "12")).toBe(false);
    expect(takesInput(run({ ...live, status: { kind: "exited", code: 0 } }), "12")).toBe(false);
    expect(takesInput(undefined, "12")).toBe(false);
  });
});

describe("openInTitle", () => {
  it("names the target and the app it opens in", () => {
    expect(openInTitle("/wt/b", "IntelliJ IDEA")).toBe("Open /wt/b in IntelliJ IDEA");
  });
});
