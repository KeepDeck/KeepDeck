import { describe, expect, it } from "vitest";
import { createContributionRegistry } from "../plugins/registries/contributions";
import { createPlanInputs } from "./planInputs";

/** A source that moves when told to. */
function source<T>(value: T) {
  const listeners = new Set<() => void>();
  let current = value;
  return {
    get: () => current,
    set(next: T) {
      current = next;
      for (const listener of [...listeners]) listener();
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

function rig() {
  const agents = createContributionRegistry<{ id: string }>();
  const settings = source<Record<string, unknown>>({});
  const socket = source<string | null>("/run/mcp.sock");
  const library = source(0);
  const inputs = createPlanInputs({
    agents,
    settings: { of: (pluginId) => settings.get()[pluginId], subscribe: settings.subscribe },
    mcp: { socket: socket.get, subscribe: socket.subscribe },
    library: { subscribe: library.subscribe },
  });
  let told = 0;
  inputs.subscribe(() => {
    told += 1;
  });
  return { agents, settings, socket, library, inputs, told: () => told };
}

describe("what a plan for an agent is built from beyond the deck", () => {
  it("moves with its plugin's contribution registered anew, and not with another plugin's", () => {
    const r = rig();
    const first = r.agents.add("plugin-a", { id: "claude" });
    const before = JSON.stringify(r.inputs.of("claude"));
    r.agents.add("plugin-b", { id: "codex" });
    expect(JSON.stringify(r.inputs.of("claude"))).toBe(before);
    first.dispose();
    r.agents.add("plugin-a", { id: "claude" });
    expect(JSON.stringify(r.inputs.of("claude"))).not.toBe(before);
  });

  it("moves with its own plugin's settings, and not with another plugin's", () => {
    const r = rig();
    r.agents.add("plugin-a", { id: "claude" });
    const before = JSON.stringify(r.inputs.of("claude"));
    r.settings.set({ "plugin-b": { model: "x" } });
    expect(JSON.stringify(r.inputs.of("claude"))).toBe(before);
    r.settings.set({ "plugin-a": { model: "y" } });
    expect(JSON.stringify(r.inputs.of("claude"))).not.toBe(before);
  });

  it("moves with the app's MCP socket", () => {
    const r = rig();
    const before = JSON.stringify(r.inputs.of("claude"));
    r.socket.set("/run/mcp-2.sock");
    expect(JSON.stringify(r.inputs.of("claude"))).not.toBe(before);
    expect(r.told()).toBe(1);
  });

  it("moves with each edit of the user's MCP library, counted before anyone is told", () => {
    const r = rig();
    const seen: string[] = [];
    r.inputs.subscribe(() => seen.push(JSON.stringify(r.inputs.of("claude"))));
    const before = JSON.stringify(r.inputs.of("claude"));
    r.library.set(1);
    expect(seen).toHaveLength(1);
    expect(seen[0]).not.toBe(before);
    r.library.set(2);
    expect(seen[1]).not.toBe(seen[0]);
  });

  it("counts no library edit once disposed", () => {
    const r = rig();
    const before = JSON.stringify(r.inputs.of("claude"));
    r.inputs.dispose();
    r.library.set(1);
    expect(JSON.stringify(r.inputs.of("claude"))).toBe(before);
    expect(r.told()).toBe(0);
  });
});
