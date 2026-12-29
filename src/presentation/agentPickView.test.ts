import { describe, expect, it } from "vitest";
import { NO_AGENT_MESSAGE } from "../domain/deck";
import type { AgentInfo } from "../domain/agents";
import { agentPickView, sourceAgentBlock } from "./agentPickView";

const agent = (id: string, features: string[], installed = true): AgentInfo => ({
  id,
  label: id.toUpperCase(),
  command: id,
  features: features.map((feature) => ({ id: feature, label: feature })),
  installed,
  path: null,
});
const claude = agent("claude", ["session.new", "session.fork"]);
const codex = agent("codex", ["session.new", "session.fork"]);
const forker = agent("forker", ["session.fork"]);

describe("agentPickView", () => {
  it("shows the list with the picked agent while there is one to pick, loading or not", () => {
    expect(agentPickView([claude], false, "claude", null)).toEqual({ kind: "pick", value: "claude", options: [claude] });
    expect(agentPickView([claude, codex, forker], true, "codex", null)).toEqual({ kind: "pick", value: "codex", options: [claude, codex] });
  });

  it("shows nothing — not an empty status line — between the catalog arriving and a pick", () => {
    expect(agentPickView([claude, codex], false, null, null)).toEqual({ kind: "settling" });
  });

  it("asks to wait while the catalog is still loading", () => {
    expect(agentPickView([], true, null, null)).toEqual({ kind: "notice", text: "Looking for installed agents…" });
  });

  it("names the way out once the catalog loaded empty, whatever was picked before", () => {
    expect(agentPickView([], false, "claude", null)).toEqual({ kind: "notice", text: NO_AGENT_MESSAGE });
    expect(agentPickView([], false, "claude", "codex")).toEqual({ kind: "notice", text: NO_AGENT_MESSAGE });
  });

  it("lists the agent of the session it opened on whatever the catalog says of it — once", () => {
    const optionsOf = (agents: AgentInfo[], source: string) => {
      const view = agentPickView(agents, false, source, source);
      return view.kind === "pick" ? view.options.map(({ id, label }) => [id, label]) : view.kind;
    };
    expect(optionsOf([claude, codex], "codex")).toEqual([["claude", "CLAUDE"], ["codex", "CODEX"]]);
    expect(optionsOf([claude, forker], "forker")).toEqual([["claude", "CLAUDE"], ["forker", "FORKER"]]);
    expect(optionsOf([claude], "codex")).toEqual([["claude", "CLAUDE"], ["codex", "codex"]]);
    expect(optionsOf([], "codex")).toEqual([["codex", "codex"]]);
  });
});

describe("sourceAgentBlock", () => {
  it("lets a fork-only agent fork, and says it starts nothing new", () => {
    expect(sourceAgentBlock([claude, forker], false, "forker", "fork")).toBeNull();
    expect(sourceAgentBlock([claude, forker], false, "forker", "new")).toBe("FORKER cannot start a new session");
  });

  it("tells an agent still being looked for from one that is gone, not installed, or cannot fork", () => {
    const gone = agent("codex", ["session.new", "session.fork"], false);
    expect(sourceAgentBlock([claude], true, "codex", "fork")).toBe("Looking for installed agents…");
    expect(sourceAgentBlock([claude], false, "codex", "fork")).toContain("“codex” is not available");
    expect(sourceAgentBlock([claude, gone], false, "codex", "fork")).toContain("CODEX is not installed");
    expect(sourceAgentBlock([claude, agent("codex", ["session.new"])], false, "codex", "fork")).toBe("CODEX cannot fork a session");
    // No CLI that forks found at all: each that could is offered, whatever
    // else is installed.
    expect(sourceAgentBlock([gone], false, "codex", "fork")).toBeNull();
    expect(sourceAgentBlock([agent("claude", ["session.new"]), gone], false, "codex", "fork")).toBeNull();
    expect(sourceAgentBlock([agent("claude", ["session.new"]), gone], false, "codex", "new")).toContain("CODEX is not installed");
  });
});
