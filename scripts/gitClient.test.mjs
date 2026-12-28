import { existsSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { gitClientFixture } from "./gitClient.test-support.mjs";

describe("Git client acceptance repositories", () => {
  it("recreates the same divergent branches and conflict without retaining any checkout", () => {
    const ids = [];
    for (let i = 0; i < 2; i++) {
      const fixture = gitClientFixture(201);
      const { git, work, peer, conflict, detached, empty, sha256, root } = fixture;
      try {
        expect(git(work, "rev-list", "--first-parent", "--count", "HEAD")).toBe("202");
        expect(git(work, "rev-list", "--count", "--merges", "HEAD")).toBe("2");
        expect(git(work, "rev-list", "--left-right", "--count", "HEAD...@{upstream}")).toBe("1\t1");
        expect(git(peer, "rev-parse", "HEAD")).toBe(git(work, "rev-parse", "@{upstream}"));
        expect(git(work, "status", "--short")).toContain("MM src/search.ts");
        expect(git(work, "show", ":src/search.ts")).toContain("30;");
        expect(git(work, "diff", "--", "src/search.ts")).toContain("50;");
        expect(git(conflict, "status", "--short")).toBe("UU src/search.css\nUU src/search.ts");
        expect(git(conflict, "rev-parse", "MERGE_HEAD")).toBe(git(work, "rev-parse", "HEAD"));
        expect(git(detached, "branch", "--show-current")).toBe("");
        expect(git(empty, "rev-list", "--all", "--count")).toBe("0");
        expect(git(sha256, "rev-parse", "HEAD")).toMatch(/^[a-f0-9]{64}$/);
        ids.push(git(conflict, "rev-parse", "HEAD", "MERGE_HEAD", "origin/main"));
      } finally {
        fixture.cleanup();
      }
      expect(existsSync(root)).toBe(false);
    }
    expect(ids[0]).toBe(ids[1]);
  });
});
