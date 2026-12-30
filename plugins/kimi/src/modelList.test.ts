import { describe, expect, it } from "vitest";
import { readModelCatalog, type PluginExecReadRequest } from "@keepdeck/plugin-api";
import { kimiModelList } from "./modelList";

/** `kimi provider list --json` as 2.11.0 printed it. */
const RECORDED = {
  providers: { fake: { baseUrl: "http://127.0.0.1:9/v1", type: "openai", apiKey: "sk-made-up" } },
  models: {
    plain: { provider: "fake", model: "plain-1", maxContextSize: 100000 },
    deep: {
      provider: "fake",
      model: "deep-1",
      maxContextSize: 100000,
      capabilities: ["thinking"],
      displayName: "Deep",
      supportEfforts: ["low", "medium", "high"],
      defaultEffort: "medium",
    },
    over: {
      provider: "fake",
      model: "over-1",
      displayName: "Row",
      supportEfforts: ["low", "high"],
      defaultEffort: "low",
      overrides: { displayName: "Over", supportEfforts: ["low", "max"], defaultEffort: "max" },
    },
  },
};
const levels = (...ids: string[]) => ids.map((id) => ({ id, label: id }));

/** The list read from what kimi printed, and how it was asked. */
function read(stdout: string) {
  const asked: PluginExecReadRequest[] = [];
  const exec = { read: async (request: PluginExecReadRequest) => (asked.push(request), { ok: true, stdout }) };
  const list = async () => kimiModelList({ services: { exec } })({ workspace: { id: "ws", instance: "ws-1" }, cwd: "/repo" });
  return { list, asked };
}

describe("kimi's list of models", () => {
  it("is every model the user set up, as kimi takes it, and nothing of the providers", async () => {
    const { list, asked } = read(JSON.stringify(RECORDED));
    const catalog = await list();
    expect(catalog).toEqual({
      models: [
        { id: "plain", label: "plain", resolvedId: "plain-1", efforts: [] },
        { id: "deep", label: "Deep", resolvedId: "deep-1", efforts: levels("low", "medium", "high"), defaultEffort: "medium" },
        { id: "over", label: "Over", resolvedId: "over-1", efforts: levels("low", "max"), defaultEffort: "max" },
      ],
    });
    expect(readModelCatalog(catalog)).toEqual(catalog);
    expect(asked).toEqual([{ command: "kimi", args: ["provider", "list", "--json"], cwd: "/repo" }]);
  });

  it("is empty where none is set up, and names no default that is not among the levels", async () => {
    expect(await read('{"providers":{},"models":{}}').list()).toEqual({ models: [] });
    const { models } = await read('{"models":{"a":{"supportEfforts":["low"],"defaultEffort":"max"}}}').list();
    expect(models).toEqual([{ id: "a", label: "a", efforts: levels("low") }]);
  });

  it.each(["", "sk-made-up", '{"providers":{"fake":{"apiKey":"sk-made-up"}}}', '{"models":["sk-made-up"]}', '{"models":{"a":"sk-made-up"}}'])(
    "rejects what is no list, without a word of it: %s",
    async (stdout) => {
      await expect(read(stdout).list()).rejects.toThrow(/^kimi gave no list of its models that can be read$/);
    },
  );
});
