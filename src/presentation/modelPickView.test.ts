import { describe, expect, it } from "vitest";
import type { ModelChoice } from "@keepdeck/plugin-api";
import type { ModelCatalog } from "../ipc/generated/model-catalog/ModelCatalog";
import type { ModelsAge } from "../ipc/generated/model-catalog/ModelsAge";
import type { ModelsAnswer } from "../ipc/generated/model-catalog/ModelsAnswer";
import type { ModelsGap } from "../ipc/generated/model-catalog/ModelsGap";
import { MODEL_PICK_WORDS as words, modelPickView, newModelPick, withEffort, withModel, type ModelPick } from "./modelPickView";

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
  it("offer the CLI's own settings, then every row in its order, with what a row stands for beside it", () => {
    const { model, effort, blocked } = shown(state(null, ready()));
    expect(model).toEqual({
      rows: [
        { value: "", name: words.own, aside: "Small" },
        { value: "big", name: "Big 5.6", aside: "big-5-6" },
        { value: "small", name: "Small" },
        { value: "plain", name: "Plain" },
      ],
      value: "",
      idle: false,
      hint: null,
    });
    expect(effort).toBeNull();
    expect(blocked).toBe(false);
  });

  it("offer the levels of a model that has some, a described one with its description, the picked one's under the field", () => {
    const { effort } = shown(state({ id: "big", effort: "team" }, ready()));
    expect(effort).toEqual({
      rows: [
        { value: "", name: words.modelDefault, aside: "Low" },
        { value: "low", name: "Low" },
        { value: "team", name: "Team", description: "Hands work to other agents" },
      ],
      value: "team",
      idle: false,
      hint: "Hands work to other agents",
    });
    expect(shown(state({ id: "big", effort: "low" }, ready())).effort?.hint).toBeNull();
    expect(shown(state({ id: "plain" }, ready())).effort).toBeNull();
  });

  it("show what is remembered and open nothing until the first answer", () => {
    const { model, effort, blocked } = shown(state({ id: "big", effort: "team" }, null));
    expect(model).toMatchObject({ value: "big", idle: true, hint: words.reading });
    expect(model.rows).toContainEqual({ value: "big", name: "big" });
    expect(effort).toMatchObject({ value: "team", idle: true });
    expect(effort?.rows).toContainEqual({ value: "team", name: "team" });
    expect(blocked).toBe(false);

    expect(shown(state(null, null))).toMatchObject({ model: { value: "", idle: true }, effort: null });
    expect(shown(state({ id: "big" }, null)).effort).toBeNull();
  });

  it("are none for an agent that offers no list", () => {
    expect(modelPickView(state({ id: "big" }, { kind: "notOffered" }))).toBeNull();
  });

  it("leave the remembered pair and the CLI's own settings where the list could not be read", () => {
    const failed = state({ id: "big", effort: "team" }, FAILED);
    const { model, effort, blocked } = shown(failed);
    expect(model).toMatchObject({ value: "big", idle: false, hint: words.failed });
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

  it("say that a list may be out of date, and take its word all the same", () => {
    expect(shown(state({ id: "big" }, ready("stale")))).toMatchObject({ model: { hint: words.stale }, blocked: false });
    expect(shown(state({ id: "gone" }, ready("stale", "model"))).blocked).toBe(true);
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

  it("say nothing against a pick while a newer list is read", () => {
    const { model, effort, blocked } = shown(state({ id: "gone", effort: "max" }, ready("refreshing", "model")));
    expect(model).toMatchObject({ value: "gone", hint: null });
    expect(model.rows[1]).toEqual({ value: "gone", name: "gone" });
    // What Create would send is on show.
    expect(effort?.rows[1]).toEqual({ value: "max", name: "max" });
    expect(blocked).toBe(false);
  });
});

describe("picking a model", () => {
  it("keeps the effort the new one has, and else goes to its default", () => {
    expect(withModel(state({ id: "big", effort: "low" }, ready()), "small").pick).toEqual({ id: "small", effort: "low" });
    expect(withModel(state({ id: "big", effort: "team" }, ready()), "small").pick).toEqual({ id: "small" });
    expect(withModel(state({ id: "big", effort: "low" }, ready()), "").pick).toBeNull();
  });

  it("changes nothing where the same is picked again", () => {
    const now = state({ id: "big", effort: "low" }, ready());
    expect(withModel(now, "big")).toBe(now);
    expect(withEffort(now, "low")).toBe(now);
  });
});
