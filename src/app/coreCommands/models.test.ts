// FIRST: the doubles register when this module evaluates.
import { PERSON, setup, workspace } from "./testSupport";
import { describe, expect, it } from "vitest";

const attached = () => workspace({ teams: [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/wt/api" } }] });

describe("agent.models", () => {
  it("lists what the agent offers in the team's directory, each model as team.add takes it", async () => {
    const { registry, models, deck } = setup([attached()]);
    models.ask.mockResolvedValue({
      kind: "ready",
      catalog: {
        models: [
          { id: "one", label: "One", version: "1.5", resolvedId: "one-5", efforts: [{ id: "low", label: "Low" }, { id: "team", label: "Team", description: "Shares the work out" }], defaultEffort: "low" },
          { id: "plain", label: "Plain", efforts: [] },
        ],
        defaultId: "one",
      },
      age: "stale",
      gap: null,
    });
    expect(await registry.execute("agent.models", { agentType: "claude", workspace: "web", team: "api" }, PERSON)).toEqual({
      ok: true,
      value: {
        agentType: "claude",
        state: "ready",
        models: [
          { model: "id:one", label: "One", version: "1.5", resolvedId: "one-5", efforts: [{ effort: "low" }, { effort: "team", description: "Shares the work out" }], defaultEffort: "low" },
          { model: "id:plain", label: "Plain", efforts: [] },
        ],
        default: "id:one",
        stale: true,
      },
    });
    const place = { agent: "claude", workspace: { id: "ws-1", instance: deck.workspaces[0].instance }, cwd: "/wt/api" };
    expect(models.ask).toHaveBeenCalledExactlyOnceWith(place, "held", undefined);
  });

  it("says that an agent gives no list, and refuses one that is not installed", async () => {
    const { registry, models } = setup([attached()]);
    models.ask.mockResolvedValue({ kind: "notOffered" });
    expect(await registry.execute("agent.models", { agentType: "claude", workspace: "web" }, PERSON)).toEqual({
      ok: true,
      value: { agentType: "claude", state: "not-offered", models: [] },
    });
    const unknown = await registry.execute("agent.models", { agentType: "nobody", workspace: "web" }, PERSON);
    expect(unknown).toMatchObject({ ok: false, error: { message: 'unknown agent type "nobody"' } });
  });
});
