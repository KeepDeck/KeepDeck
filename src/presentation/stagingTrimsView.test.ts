import { describe, expect, it } from "vitest";
import { STAGING_TRIM_KINDS, type StagingTrim } from "../domain/skills";
import { stagingTrimLines } from "./stagingTrimsView";

const trim = (over: Partial<StagingTrim & { projectInstance: string; projectName: string }>) => ({
  scope: "global" as const,
  skill: "review",
  kind: "link-out" as const,
  path: null,
  count: 1,
  projectInstance: "life-web",
  projectName: "web",
  ...over,
});

describe("stagingTrimLines", () => {
  it("names the skill, or the path inside it, and what became of it", () => {
    const lines = stagingTrimLines([
      trim({ kind: "too-large" }),
      trim({ skill: "deploy", kind: "link-out", path: "lib/x", count: 3 }),
    ]);
    expect(lines.map((line) => line.text)).toEqual([
      "review: larger than one skill may be — agents get its SKILL.md alone",
      "deploy/lib/x: links outside the skill — left out (and 2 more like it)",
    ]);
  });

  it("names a project skill's project, and says a global one once however many stages said it", () => {
    const lines = stagingTrimLines([
      trim({ projectInstance: "life-web", projectName: "web" }),
      trim({ projectInstance: "life-api", projectName: "api" }),
      trim({ scope: "project", skill: "mine", projectInstance: "life-web", projectName: "web" }),
      trim({ scope: "project", skill: "mine", projectInstance: "life-api", projectName: "api" }),
    ]);
    expect(lines.map((line) => line.text)).toEqual([
      "review: links outside the skill — left out",
      "mine (in web): links outside the skill — left out",
      "mine (in api): links outside the skill — left out",
    ]);
    expect(new Set(lines.map((line) => line.key)).size).toBe(lines.length);
  });

  it("keeps two projects' skills apart even when the projects share a name — two things to fix", () => {
    const lines = stagingTrimLines([
      trim({ scope: "project", skill: "mine", projectInstance: "life-1", projectName: "web" }),
      trim({ scope: "project", skill: "mine", projectInstance: "life-2", projectName: "web" }),
    ]);
    expect(lines).toHaveLength(2);
    expect(new Set(lines.map((line) => line.key)).size).toBe(2);
  });

  it("has words for every kind the stage can say", () => {
    const texts = STAGING_TRIM_KINDS.map((kind) => stagingTrimLines([trim({ kind })])[0].text);
    for (const text of texts) expect(text).toMatch(/^review: \S/);
    // Each kind says something of its own.
    expect(new Set(texts).size).toBe(STAGING_TRIM_KINDS.length);
  });
});
