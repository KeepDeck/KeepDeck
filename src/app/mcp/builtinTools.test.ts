import { API_VERSION, readManifest } from "@keepdeck/plugin-api";
import { describe, expect, it, vi } from "vitest";
import { createPluginCommandsPort } from "../../plugins/capabilities/commandsPort";
import { createHostDispatch } from "../../plugins/external/rpc/hostDispatch";
import { fakePluginContext } from "../../plugins/pluginContext.testSupport";
import { createCommandRegistry } from "../commands/registry";
import { checkToolNames, defineBuiltinTools } from "./builtinToolCatalog";
import { builtinTools } from "./builtinTools";

function fixture() {
  return {
    owner: "keepdeck.files",
    id: "keepdeck.files.preview",
    title: "Preview a file",
    args: [{ name: "path", type: "string" as const, description: "File path", required: true }],
    visible: () => true,
    authorize: () => true,
    run: vi.fn(() => "agent"),
  };
}

describe("built-in agent tools", () => {
  it("keeps the original schema and handler together and leaves no registration surface", () => {
    const source = fixture();
    const run = source.run;
    const tools = defineBuiltinTools([source]);
    source.args[0].name = "replaced";
    source.args.pop();
    source.run = vi.fn(() => "replaced");
    expect(tools[0].run).toBe(run);
    expect(tools[0].args).toEqual(fixture().args);
    for (const value of [tools, tools[0], tools[0].args, tools[0].args[0]]) {
      expect(Object.isFrozen(value)).toBe(true);
    }
    expect(builtinTools.some((tool) => tool.id === source.id)).toBe(false);
  });

  it("rejects foreign owners, invalid ids and ambiguous argument schemas", () => {
    const tool = fixture();
    expect(() => defineBuiltinTools([{ ...tool, owner: "dev.external" }])).toThrow(/owner/);
    expect(() => defineBuiltinTools([{ ...tool, id: "bare" }])).toThrow(/command id/);
    const arg = tool.args[0];
    for (const args of [[arg, arg], [{ ...arg, name: "__proto__" }], [{ ...arg, name: "" }]]) {
      expect(() => defineBuiltinTools([{ ...tool, args }])).toThrow(/argument/);
    }
  });

  it("rejects duplicates and collisions in the projected MCP namespace", () => {
    const tool = fixture();
    expect(() => defineBuiltinTools([tool, tool])).toThrow(/keepdeck_files_preview/);
    expect(() => defineBuiltinTools([tool, { ...tool, id: "keepdeck.files_preview" }]))
      .toThrow(/shared by/);
    expect(() => checkToolNames(["task.get", "task_get"])).toThrow(/shared by/);
  });

  it("keeps a modified manifest, external RPC and same-id UI commands outside the catalog", async () => {
    const tool = fixture();
    const tools = defineBuiltinTools([tool]);
    const registry = createCommandRegistry();
    const parsed = readManifest({
      id: tool.owner, name: "Files", version: "1.0.0", minApiVersion: API_VERSION,
      capabilities: [],
      contributes: {
        commands: [{ id: "preview", label: "Preview" }],
        tools: [{ id: tool.id, args: [] }, { id: "new.tool" }],
      },
    });
    if (!parsed.ok) throw new Error(parsed.errors.join(", "));
    const commands = createPluginCommandsPort(parsed.manifest, registry, {
      info: vi.fn(), warn: vi.fn(), error: vi.fn(),
    });
    const guest = createHostDispatch(fakePluginContext({ manifest: parsed.manifest, commands }), vi.fn());
    try {
      await expect(guest.call("commands.list", [])).resolves.toEqual([]);
      await expect(guest.call("commands.execute", [tool.id, { path: "x" }]))
        .resolves.toMatchObject({ ok: false, error: { code: "unknown-command" } });
      await expect(guest.call("commands.register", [{ id: "preview" }])).rejects.toThrow(/unknown method/);
      await expect(guest.call("tools.register", [{ id: "new.tool" }])).rejects.toThrow(/unknown method/);
      commands.register({ id: "preview", title: "UI preview", args: [], run: () => "UI" });
      await expect(commands.execute(tool.id, {})).resolves.toEqual({ ok: true, value: "UI" });
      expect(tools).toEqual([tool]);
      expect(tool.run).not.toHaveBeenCalled();
    } finally {
      guest.dispose();
    }
  });
});
