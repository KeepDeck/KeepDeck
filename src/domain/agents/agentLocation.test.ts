import { describe, expect, it } from "vitest";
import {
  canStartFromSession,
  dialogStartingYolo,
  isKnownBaseBranch,
  type SessionPickRow,
} from "./agentLocation";

describe("isKnownBaseBranch", () => {
  const branches = ["develop", "main"];

  it("empty input defers to HEAD — always fine", () => {
    expect(isKnownBaseBranch("", branches)).toBe(true);
    expect(isKnownBaseBranch("   ", branches)).toBe(true);
  });

  it("accepts exactly a listed local branch, trimmed", () => {
    expect(isKnownBaseBranch("develop", branches)).toBe(true);
    expect(isKnownBaseBranch(" develop ", branches)).toBe(true);
    expect(isKnownBaseBranch("dev", branches)).toBe(false);
    expect(isKnownBaseBranch("origin/main", branches)).toBe(false);
  });

  it("a missing list validates everything — degrade, don't block the dialog", () => {
    expect(isKnownBaseBranch("anything", null)).toBe(true);
  });
});

describe("dialogStartingYolo", () => {
  const pick = (ranYolo?: boolean): SessionPickRow => ({
    handle: { agent: "claude", sessionId: "s-1", cwd: "/repo" },
    mtime: 1,
    ...(ranYolo !== undefined && { ranYolo }),
  });

  it("stands as the continued session ran, resumed or forked", () => {
    expect(dialogStartingYolo(false, "fork", pick(true))).toBe(true);
    expect(dialogStartingYolo(true, "resume", pick(false))).toBe(false);
  });

  it("stands at the preference starting fresh, with nothing picked, or on a session KeepDeck never ran", () => {
    // A pick left over from a continuation mode is not what a fresh
    // session starts from.
    expect(dialogStartingYolo(false, "new", pick(true))).toBe(false);
    expect(dialogStartingYolo(true, "fork", null)).toBe(true);
    expect(dialogStartingYolo(true, "resume", pick())).toBe(true);
  });
});

describe("canStartFromSession", () => {
  it("a fresh session always passes — the picker doesn't apply", () => {
    expect(canStartFromSession("new", false, true)).toBe(true);
    // Leftover pick state from a mode the user backed out of is inert.
    expect(canStartFromSession("new", true, false)).toBe(true);
  });

  it("continuing needs a picked session", () => {
    expect(canStartFromSession("resume", false, true)).toBe(false);
    expect(canStartFromSession("fork", false, true)).toBe(false);
  });

  it("resume additionally needs a resumable pick; fork is the escape hatch", () => {
    expect(canStartFromSession("resume", true, true)).toBe(true);
    expect(canStartFromSession("resume", true, false)).toBe(false);
    // The exact sessions resume refuses are the ones fork exists for.
    expect(canStartFromSession("fork", true, false)).toBe(true);
  });
});
