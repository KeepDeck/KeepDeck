import { beforeEach, describe, expect, it, vi } from "vitest";

const settings = vi.hoisted(() => ({
  current: null as { defaultYolo?: boolean } | null,
}));
vi.mock("./settingsManager", () => ({ getSettings: () => settings.current }));

import type { AgentInfo } from "../domain/agents";
import type { Project } from "../domain/deck";
import { seatOnRoot, type SeatedPane } from "../domain/deck/teams/testSupport";
import { createProjectInstance } from "../domain/projectInstance";
import { nextAgentType, nextYolo } from "./newAgentDefaults";

const agent = (id: string): AgentInfo => ({
  id,
  label: id,
  command: id,
  features: [{ id: "session.new", label: "New sessions" }],
  installed: true,
  path: "/bin",
});
const AGENTS = [agent("claude"), agent("codex")];

const makeProject = ({ panes = [], ...over }: Partial<Omit<Project, "panes">> & { panes?: SeatedPane[] } = {}): Project =>
  seatOnRoot({ id: "ws-1", instance: createProjectInstance(), name: "deck", folders: [{ id: "root", path: "/repo" }], worktreeBaseDir: null, ...over, panes });

beforeEach(() => {
  settings.current = null;
});

describe("nextAgentType", () => {
  it("prefills the last pane's agent when it is still selectable", () => {
    const project = makeProject({ panes: [{ id: "p1", agentType: "claude" }, { id: "p2", agentType: "codex" }] });
    expect(nextAgentType(AGENTS, project)).toBe("codex");
  });

  it("prefills the first selectable agent for the first member", () => {
    expect(nextAgentType([{ ...agent("claude"), installed: false }, agent("codex")], makeProject())).toBe("codex");
  });

  it("selects the first available agent when the previous plugin is gone", () => {
    // The last pane ran a since-removed agent; prefilling it would open the
    // dialog on a type the user cannot create.
    expect(
      nextAgentType(AGENTS, makeProject({ panes: [{ id: "p1", agentType: "retired" }] })),
    ).toBe("claude");
  });

  it("leaves the member without a selection when the catalog is empty", () => {
    expect(nextAgentType([], makeProject({ panes: [{ id: "p1", agentType: "codex" }] }))).toBeNull();
  });
});

describe("nextYolo", () => {
  it("starts a fresh agent from the global preference, read when asked", () => {
    expect(nextYolo()).toBe(false);
    settings.current = { defaultYolo: true };
    expect(nextYolo()).toBe(true);
  });
});
