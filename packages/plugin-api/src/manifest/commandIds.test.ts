import { describe, expect, it } from "vitest";
import type { Capability } from "./capabilities.ts";
import { commandsCover, isCommandId, isCommandPattern } from "./commandIds.ts";
import { readManifest } from "./manifest.ts";

describe("isCommandId", () => {
  it("accepts namespaced ids", () => {
    expect(isCommandId("team.create")).toBe(true);
    expect(isCommandId("workspace.switch")).toBe(true);
    expect(isCommandId("keepdeck.voice.listen")).toBe(true);
    expect(isCommandId("pane.writeText")).toBe(true);
    // A hyphenated plugin id is a namespace verbatim.
    expect(isCommandId("dev.example-preview.open")).toBe(true);
  });

  it("rejects bare names — the first segment is the owner's namespace", () => {
    expect(isCommandId("create")).toBe(false);
  });

  it("rejects malformed segments", () => {
    expect(isCommandId("team..create")).toBe(false);
    expect(isCommandId(".team.create")).toBe(false);
    expect(isCommandId("team.create.")).toBe(false);
    expect(isCommandId("Team.create")).toBe(false);
    expect(isCommandId("team.9create")).toBe(false);
    expect(isCommandId("team.cre ate")).toBe(false);
    expect(isCommandId("")).toBe(false);
  });
});

describe("isCommandPattern", () => {
  it("accepts exact ids and namespace wildcards", () => {
    expect(isCommandPattern("team.create")).toBe(true);
    expect(isCommandPattern("agent.*")).toBe(true);
    expect(isCommandPattern("keepdeck.voice.*")).toBe(true);
  });

  it("rejects a bare wildcard — all-commands access must name namespaces", () => {
    expect(isCommandPattern("*")).toBe(false);
    expect(isCommandPattern(".*")).toBe(false);
  });

  it("rejects infix wildcards and a namespace no id could have", () => {
    expect(isCommandPattern("agent.*.focus")).toBe(false);
    expect(isCommandPattern("Agent.*")).toBe(false);
  });

  it("is the manifest gate's own check: a pattern it refuses, the manifest refuses", () => {
    const manifest = (execute: string[]) => ({
      id: "dev.example",
      name: "Example",
      version: "1.0.0",
      minApiVersion: 86,
      capabilities: [{ kind: "commands", execute }],
    });
    expect(readManifest(manifest(["agent.*", "team.create"])).ok).toBe(true);
    for (const bad of ["*", "agent.*.focus", "Agent.*", "create"]) expect(readManifest(manifest([bad])).ok).toBe(false);
  });
});

describe("commandsCover", () => {
  const commands = (...execute: string[]): Capability[] => [{ kind: "commands", execute }];

  it("covers an exact id, and only it", () => {
    expect(commandsCover(commands("team.create"), "team.create")).toBe(true);
    expect(commandsCover(commands("team.create"), "team.add")).toBe(false);
  });

  it("covers a namespace wildcard across the rest of the id", () => {
    expect(commandsCover(commands("agent.*"), "agent.focus")).toBe(true);
    expect(commandsCover(commands("agent.*"), "agent.x.y")).toBe(true);
    expect(commandsCover(commands("agent.*"), "workspace.switch")).toBe(false);
  });

  it("does not let a wildcard cover a sibling namespace by prefix", () => {
    expect(commandsCover(commands("agent.*"), "agents.list")).toBe(false);
  });

  it("is true when any pattern of any commands capability covers the id, and false with none", () => {
    expect(commandsCover([...commands("run.*"), ...commands("team.create")], "team.create")).toBe(true);
    expect(commandsCover(commands("run.*"), "team.create")).toBe(false);
    expect(commandsCover([{ kind: "notifications" }], "team.create")).toBe(false);
    expect(commandsCover([], "team.create")).toBe(false);
  });
});
