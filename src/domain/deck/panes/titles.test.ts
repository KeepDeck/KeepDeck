import { describe, expect, it } from "vitest";
import { paneTitleIn, type Pane } from ".";

const agents = [{ id: "claude", label: "Claude Code" }];
const pane = (id: string, name?: string): Pane => ({
  id,
  agentType: "claude",
  team: { roleId: null, teamId: "team-1", role: id },
  ...(name === undefined ? {} : { name }),
});

describe("paneTitleIn", () => {
  const project = { panes: [pane("pane-1"), pane("pane-7", "api"), pane("pane-3")] };

  it("names a pane by its id as the deck names it: its own name first", () => {
    expect(paneTitleIn(project, "pane-7", agents)).toBe("api");
  });

  it("numbers a pane with no name by its place in the project, not by its id", () => {
    expect(paneTitleIn(project, "pane-3", agents)).toBe("Claude Code 3");
    expect(paneTitleIn(project, "pane-1", agents)).toBe("Claude Code 1");
  });

  it("names no pane the project does not have", () => {
    expect(paneTitleIn(project, "pane-9", agents)).toBeNull();
  });
});
