import { describe, expect, it, vi } from "vitest";
import type { PluginRpc, RpcCall } from "@keepdeck/plugin-api";
import { codexModels } from "./models";

const LEVELS = [
  { id: "low", description: "Fast responses with lighter reasoning" },
  { id: "ultra", description: "Maximum reasoning with automatic task delegation" },
  { id: "persistent", description: "Keep working on long-running tasks" },
];

/** Rows of a `model/list` answer of Codex 0.180.0, shortened. The third is
 * one it gives only with `includeHidden`. */
const ASTRA = {
  id: "gpt-6.3-astra", model: "gpt-6.3-astra", upgrade: null, displayName: "GPT-6.3-Astra",
  description: "Our most capable and intuitive model.", hidden: false,
  supportedReasoningEfforts: LEVELS.map(({ id, description }) => ({ reasoningEffort: id, description })),
  defaultReasoningEffort: "low", isDefault: true,
};
const TERRA = { ...ASTRA, id: "terra-row", model: "gpt-6.1-terra", displayName: "GPT-6.1 Terra", isDefault: false };
const HIDDEN = { ...ASTRA, id: "codex-auto-review", model: "codex-auto-review", hidden: true, isDefault: false };

/** Codex's app-server, giving `pages` one after another. */
function serving(...pages: unknown[]) {
  const request = vi.fn(async (_call: RpcCall) => ({
    result: JSON.stringify(pages[Math.min(request.mock.calls.length, pages.length) - 1]),
    sentAt: 1,
  }));
  const rpc: PluginRpc = { request };
  const list = () => codexModels(rpc)({ workspace: { id: "ws-1", instance: "i-1" }, cwd: "/repo" });
  return { request, list };
}

describe("codex's models", () => {
  it("are every page's rows under codex's names, by the id a start takes, without its hidden ones", async () => {
    const { request, list } = serving(
      { data: [ASTRA, HIDDEN], nextCursor: "2" },
      { data: [{ ...TERRA, defaultReasoningEffort: "medium" }], nextCursor: null },
    );
    const levels = LEVELS.map((level) => ({ ...level, label: level.id }));
    expect(await list()).toStrictEqual({
      models: [
        { id: "gpt-6.3-astra", label: "GPT-6.3-Astra", efforts: levels, defaultEffort: "low" },
        // A default that is not among its levels is none.
        { id: "gpt-6.1-terra", label: "GPT-6.1 Terra", efforts: levels },
      ],
    });
    expect(request.mock.calls.map(([call]) => call)).toMatchObject([
      { server: "app-server", method: "model/list", params: {}, shared: { command: "codex" } },
      { server: "app-server", method: "model/list", params: { cursor: "2" }, shared: { command: "codex" } },
    ]);
  });

  it("are none when the answer cannot be read, and the error repeats nothing of it", async () => {
    for (const page of [
      null,
      { nextCursor: null },
      { data: ["secret"], nextCursor: null },
      { data: [{ ...ASTRA, model: undefined }], nextCursor: null },
      { data: [{ ...ASTRA, supportedReasoningEfforts: [{}] }], nextCursor: null },
      { data: [ASTRA], nextCursor: 2 },
    ]) {
      await expect(serving(page).list()).rejects.toThrow(/^codex gave no list of its models that can be read$/);
    }
  });

  it("are asked for ten pages at most", async () => {
    const { request, list } = serving({ data: [ASTRA], nextCursor: "again" });
    await expect(list()).rejects.toThrow("no list of its models");
    expect(request).toHaveBeenCalledTimes(10);
  });
});
