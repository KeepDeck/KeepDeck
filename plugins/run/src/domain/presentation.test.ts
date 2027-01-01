import { describe, expect, it } from "vitest";
import { logOf, openInTitle, spawnFailedText } from "./presentation";
import type { RunSession } from "./sessions";

const run = (over: Partial<RunSession> = {}): RunSession => ({
  id: "rs-1",
  workspace: { id: "ws-1", instance: "i-1" },
  name: "Dev",
  command: "pnpm dev",
  worktree: "/wt",
  place: "here",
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

describe("openInTitle", () => {
  it("names the target and the app it opens in", () => {
    expect(openInTitle("/wt/b", "IntelliJ IDEA")).toBe("Open /wt/b in IntelliJ IDEA");
  });
});
