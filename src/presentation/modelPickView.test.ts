import { describe, expect, it } from "vitest";
import type { ModelChoice } from "@keepdeck/plugin-api";
import type { ModelCatalog } from "../ipc/generated/model-catalog/ModelCatalog";
import type { ModelsAge } from "../ipc/generated/model-catalog/ModelsAge";
import type { ModelsAnswer } from "../ipc/generated/model-catalog/ModelsAnswer";
import type { ModelsGap } from "../ipc/generated/model-catalog/ModelsGap";
import { MODEL_PICK_WORDS as words, modelPickView, newModelPick, rowsFound, withEffort, withModel, type ModelPick } from "./modelPickView";

const CATALOG: ModelCatalog = {
  models: [
    {
      id: "big",
      label: "Big",
      version: "5.6",
      resolvedId: "big-5-6",
      efforts: [
        { id: "low", label: "Low" },
        { id: "team", label: "Team", description: "Hands work to other agents" },
      ],
      defaultEffort: "low",
    },
    { id: "small", label: "Small", resolvedId: "small", efforts: [{ id: "low", label: "Low" }] },
    { id: "plain", label: "Plain", efforts: [] },
  ],
  defaultId: "small",
};
const ready = (age: ModelsAge = "fresh", gap: ModelsGap | null = null): ModelsAnswer => ({ kind: "ready", catalog: CATALOG, age, gap });
const FAILED: ModelsAnswer = { kind: "failed" };

const state = (choice: ModelChoice | null, answer: ModelsAnswer | null): ModelPick => ({ ...newModelPick(choice), answer });
function shown(pick: ModelPick) {
  const view = modelPickView(pick);
  if (!view) throw new Error("no fields");
  return view;
}
const values = (field: { rows: { value: string }[] } | null) => field?.rows.map((row) => row.value);

describe("the model fields", () => {
  it("leave the remembered pair and the CLI's own settings where the list could not be read", () => {
    const failed = state({ id: "big", effort: "team" }, FAILED);
    const { model, effort, blocked } = shown(failed);
    expect(model).toMatchObject({ value: "big", idle: false, status: words.failed, hint: null });
    expect(values(model)).toEqual(["", "big"]);
    expect(values(effort)).toEqual(["", "team"]);
    expect(blocked).toBe(false);

    const own = withModel(failed, "");
    expect(own.pick).toBeNull();
    expect(shown(own)).toMatchObject({ model: { value: "" }, effort: null });
    expect(withModel(own, "big").pick).toEqual({ id: "big", effort: "team" });
    expect(values(shown(withEffort(failed, "")).effort)).toEqual(["", "team"]);
    expect(values(shown(state(null, FAILED)).model)).toEqual([""]);
  });

  it("keep a model no longer offered picked and refused, and wait for another", () => {
    const gone = state({ id: "gone", effort: "low" }, ready("fresh", "model"));
    const { model, effort, blocked } = shown(gone);
    expect(model.value).toBe("gone");
    expect(model.rows[1]).toEqual({ value: "gone", name: "gone, no longer offered", disabled: true });
    expect(effort).toBeNull();
    expect(blocked).toBe(true);
    for (const other of ["", "small"]) expect(shown(withModel(gone, other)).blocked).toBe(false);
  });

  it.each(["big", "plain"])("keep an effort %s no longer has, and wait for another", (id) => {
    const gone = state({ id, effort: "max" }, ready("fresh", "effort"));
    const { model, effort, blocked } = shown(gone);
    expect(model.value).toBe(id);
    expect(effort?.value).toBe("max");
    expect(effort?.rows[1]).toEqual({ value: "max", name: "max, no longer offered", disabled: true });
    expect(blocked).toBe(true);
    const other = withEffort(gone, "");
    expect(other.pick).toEqual({ id });
    expect(shown(other).blocked).toBe(false);
  });
});

describe("picking a model", () => {
  it("keeps the effort the new one has, and else goes to its default", () => {
    expect(withModel(state({ id: "big", effort: "low" }, ready()), "small").pick).toEqual({ id: "small", effort: "low" });
    expect(withModel(state({ id: "big", effort: "team" }, ready()), "small").pick).toEqual({ id: "small" });
    expect(withModel(state({ id: "big", effort: "low" }, ready()), "").pick).toBeNull();
  });
});

describe("searching the models", () => {
  it("goes by the name, by what stands beside it and by the id, in any order of words, never by the description", () => {
    const model = (id: string, label: string, more: { description?: string; resolvedId?: string } = {}) => ({ id, label, efforts: [], ...more });
    const catalog: ModelCatalog = {
      models: [
        model("zai/opus", "Opus", { description: "Deep work" }),
        model("cloud/opus", "Opus", { resolvedId: "claude-5" }),
        model("opencode/glm-plus", "GLM-5.4 Plus (opencode)"),
      ],
      defaultId: "cloud/opus",
    };
    const { rows } = shown(state(null, { kind: "ready", catalog, age: "fresh", gap: null })).model;
    expect(rows[1]?.description).toBe("Deep work");
    const found = (text: string) => rowsFound(rows, text).map((row) => row.value);
    // The default's name stands beside the CLI's own settings, which it does not find.
    expect(found("opus")).toEqual(["zai/opus", "cloud/opus"]);
    expect(found("own settings")).toEqual([""]);
    expect([found("opus zai"), found("zai opus")]).toEqual([["zai/opus"], ["zai/opus"]]);
    expect(found("claude")).toEqual(["cloud/opus"]);
    expect(found("deep")).toEqual([]);
  });
});
