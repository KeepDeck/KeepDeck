import { describe, expect, it } from "vitest";
import {
  createProjectInstance,
  isProjectInstance,
  UNMINTED_INSTANCE,
  projectInstanceOf,
} from "./projectInstance";

describe("project instance", () => {
  it("knows every lifetime it mints, and each one apart", () => {
    const first = createProjectInstance();
    const second = createProjectInstance();
    expect(isProjectInstance(first)).toBe(true);
    expect(isProjectInstance(second)).toBe(true);
    expect(first).not.toBe(second);
    expect(projectInstanceOf(first)).toBe(first);
  });

  it("carries a lifetime it never minted as one that names nothing", () => {
    for (const forged of ["", "ws-1", "project-", "project-x-y-z", "project-a-b-1 "]) {
      expect(isProjectInstance(forged)).toBe(false);
      expect(projectInstanceOf(forged)).toBe(UNMINTED_INSTANCE);
    }
    expect(isProjectInstance(42)).toBe(false);
  });
});
