import { describe, expect, it, vi } from "vitest";
import { readModelCatalog, type PluginExecReadRequest } from "@keepdeck/plugin-api";
import { claudeModels, parseModels } from "./models";

/** `list_models` as claude 2.1.358 answered it. */
const RECORDED = [
  {"value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default (recommended)", "description": "Use the default model (currently Opus 5.6) · $4/$20 per Mtok", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"], "supportsAdaptiveThinking": true, "supportsAutoMode": true, "supportsThinkingOff": false},
  {"value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus", "description": "Opus 5.6 · For complex work and everyday tasks · $4/$20 per Mtok", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"], "supportsAdaptiveThinking": true, "supportsAutoMode": true, "supportsThinkingOff": false},
  {"value": "fable", "resolvedModel": "claude-fable-5-2", "displayName": "Fable", "description": "Fable 5.2 · For your toughest challenges · $8/$40 per Mtok", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"], "supportsAdaptiveThinking": true, "supportsFastMode": true, "supportsAutoMode": true, "supportsThinkingOff": false},
  {"value": "sonnet", "resolvedModel": "claude-sonnet-5-6", "displayName": "Sonnet", "description": "Sonnet 5.6 · Most efficient for simpler tasks · $2/$10 per Mtok", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"], "supportsAdaptiveThinking": true, "supportsAutoMode": true, "supportsThinkingOff": false},
  {"value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Haiku", "description": "Haiku 5.5 · Fastest for quick answers · $0.10/$0.50 per Mtok ($0.50/$2.50 for prompts over 100k)", "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"], "supportsAdaptiveThinking": true, "supportsAutoMode": true, "supportsThinkingOff": false},
];

const answer = (request_id: string, models: unknown) =>
  JSON.stringify({ type: "control_response", response: { subtype: "success", request_id, response: { models } } });
const failure = (request_id: string) =>
  JSON.stringify({ type: "control_response", response: { subtype: "error", request_id, error: "unknown request" } });
const ids = (stdout: string) => parseModels(stdout)?.models.map(({ id }) => id);

const LEVELS = ["low", "medium", "high", "xhigh", "max"].map((id) => ({ id, label: id }));
const [, OPUS] = RECORDED;

describe("claude's list of models", () => {
  it("is every row claude gives, in its order and under its names", () => {
    const catalog = parseModels(answer("models", RECORDED));
    expect(catalog).toEqual({
      models: [
        { id: "default", label: "Default (recommended)", description: "Use the default model (currently Opus 5.6) · $4/$20 per Mtok", resolvedId: "claude-opus-5-6", efforts: LEVELS },
        { id: "opus", label: "Opus", version: "5.6", resolvedId: "claude-opus-5-6", description: "For complex work and everyday tasks · $4/$20 per Mtok", efforts: LEVELS },
        { id: "fable", label: "Fable", version: "5.2", description: "For your toughest challenges · $8/$40 per Mtok", resolvedId: "claude-fable-5-2", efforts: LEVELS },
        { id: "sonnet", label: "Sonnet", version: "5.6", resolvedId: "claude-sonnet-5-6", description: "Most efficient for simpler tasks · $2/$10 per Mtok", efforts: LEVELS },
        { id: "haiku", label: "Haiku", version: "5.5", description: "Fastest for quick answers · $0.10/$0.50 per Mtok ($0.50/$2.50 for prompts over 100k)", resolvedId: "claude-haiku-5-5", efforts: LEVELS },
      ],
    });
    expect(readModelCatalog(catalog)).toEqual(catalog);
  });

  it("leaves out a disabled row, and what a row does not say", () => {
    const rows = [
      { ...OPUS, disabled: true },
      { value: "a", displayName: "A", description: "Good at A · fast" },
      { value: "b", displayName: "B", description: "B is good", supportsEffort: false, supportedEffortLevels: ["low"] },
      { value: "c", displayName: "C", description: "C · Quick" },
    ];
    expect(parseModels(answer("models", rows))).toEqual({
      models: [
        { id: "a", label: "A", description: "Good at A · fast", efforts: [] },
        { id: "b", label: "B", description: "B is good", efforts: [] },
        { id: "c", label: "C", description: "Quick", efforts: [] },
      ],
    });
  });

  it("is found among other lines, and in `initialize` where `list_models` fails", () => {
    const init = answer("init", [{ value: "init", displayName: "Init" }]);
    const noise = ["", "warning: {", "null", JSON.stringify({ type: "system", subtype: "init" })];
    expect(ids([...noise, init, answer("models", [OPUS]), ...noise].join("\n"))).toEqual(["opus"]);
    expect(ids([init, failure("models")].join("\n"))).toEqual(["init"]);
  });

  it.each([
    ["two errors", [failure("init"), failure("models")].join("\n")],
    ["a row without a name", answer("models", [OPUS, { value: "secret" }])],
  ])("rejects over %s, without a word of it", async (_what, stdout) => {
    const list = claudeModels({ services: { exec: { read: async () => ({ ok: true, stdout }) } } });
    await expect(list({ workspace: { id: "ws", instance: "ws-1" }, cwd: "/repo" })).rejects.toThrow(
      /^claude gave no list of its models that can be read$/,
    );
  });

  it("is asked of one run in the folder, and counts though the run failed", async () => {
    const read = vi.fn(async (_request: PluginExecReadRequest) => ({ ok: false, stdout: answer("models", [OPUS]) }));
    const { models } = await claudeModels({ services: { exec: { read } } })({
      workspace: { id: "ws", instance: "ws-1" },
      cwd: "/repo",
    });
    expect(models.map(({ id }) => id)).toEqual(["opus"]);
    expect(read).toHaveBeenCalledTimes(1);
    const { command, args, env, cwd, input } = read.mock.calls[0][0];
    expect([command, cwd, env]).toEqual(["claude", "/repo", [["ENABLE_CLAUDEAI_MCP_SERVERS", "false"]]]);
    // What keeps the user's hooks and servers from starting, and a session
    // from being written.
    expect(args).toEqual(
      expect.arrayContaining(['{"disableAllHooks":true}', "--strict-mcp-config", "--no-session-persistence"]),
    );
    expect(input?.split("\n").filter(Boolean).map((line) => JSON.parse(line).request.subtype)).toEqual([
      "initialize",
      "list_models",
    ]);
  });
});
