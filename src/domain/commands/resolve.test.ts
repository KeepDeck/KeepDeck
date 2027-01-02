import { describe, expect, it } from "vitest";
import type { AgentInfo } from "../agents";
import type { Project } from "../deck";
import { seatOnRoot, type SeatedPane } from "../deck/teams/testSupport";
import { createProjectInstance } from "../projectInstance";
import { resolvePaneRef, resolveProjectRef } from "./resolve";

const AGENTS: AgentInfo[] = [
  { id: "claude", label: "Claude", command: "claude", features: [], installed: true, path: "/c" },
  { id: "codex", label: "Codex", command: "codex", features: [], installed: true, path: "/x" },
];

const makeProject = ({ panes = [], ...over }: Partial<Omit<Project, "panes">> & { panes?: SeatedPane[] }): Project =>
  seatOnRoot({ id: "ws-1", instance: createProjectInstance(), name: "KeepDeck", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null, ...over, panes });

describe("resolveProjectRef", () => {
  const projects = [
    makeProject({ id: "ws-1", name: "KeepDeck" }),
    makeProject({ id: "ws-2", name: "Website" }),
    makeProject({ id: "ws-3", name: "web" }),
    makeProject({ id: "ws-4", name: "Web" }),
  ];

  it("matches an exact id first", () => {
    const r = resolveProjectRef(projects, "ws-2");
    expect(r).toEqual({ ok: true, value: projects[1] });
  });

  it("matches a unique name case-insensitively", () => {
    const r = resolveProjectRef(projects, "keepdeck");
    expect(r.ok && r.value.id).toBe("ws-1");
  });

  it("refuses an ambiguous name instead of guessing", () => {
    const r = resolveProjectRef(projects, "WEB");
    expect(r).toEqual({ ok: false, message: 'project name "WEB" is ambiguous' });
  });

  it("refuses an unknown reference", () => {
    const r = resolveProjectRef(projects, "nope");
    expect(r).toEqual({ ok: false, message: 'no project "nope"' });
  });
});

describe("resolvePaneRef", () => {
  const project = makeProject({
    panes: [
      { id: "p1", agentType: "claude" },
      { id: "p2", agentType: "claude", name: "reviewer" },
      { id: "p3", agentType: "codex" },
    ],
  });

  it("matches an exact pane id first", () => {
    const r = resolvePaneRef(project, AGENTS, "p3");
    expect(r.ok && r.value.id).toBe("p3");
  });

  it("matches the display title the header shows", () => {
    const r = resolvePaneRef(project, AGENTS, "claude 1");
    expect(r.ok && r.value.id).toBe("p1");
  });

  it("matches a user-given pane name", () => {
    const r = resolvePaneRef(project, AGENTS, "Reviewer");
    expect(r.ok && r.value.id).toBe("p2");
  });

  it("refuses unknown and reports the project", () => {
    const r = resolvePaneRef(project, AGENTS, "ghost");
    expect(r).toEqual({
      ok: false,
      message: 'no agent "ghost" in project "KeepDeck"',
    });
  });

  it("refuses an ambiguous reference", () => {
    const twin = makeProject({
      panes: [
        { id: "a", agentType: "claude", name: "dup" },
        { id: "b", agentType: "codex", name: "dup" },
      ],
    });
    const r = resolvePaneRef(twin, AGENTS, "dup");
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.message).toContain("ambiguous");
  });
});
