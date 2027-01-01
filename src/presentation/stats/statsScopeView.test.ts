import { describe, expect, it } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { StatsTab } from "../../domain/usage/statsTabs";
import type { UsedWorkspace } from "../../ipc/generated/usage/UsedWorkspace";
import { pickedNow, scopeWorkspace, statsScopeView, type ScopeOptionView, type StatsScopeView } from "./statsScopeView";
import { menuAnswer, sumOf, workspaceOf } from "./usageReply.testSupport";

const A = workspaceOf("A");
const B = workspaceOf("B");
const C = workspaceOf("C");
const OLD = workspaceOf("Old");
const spent = (costUsd: number) => sumOf({ input: 1_000 }, { costs: { input: costUsd } });
const MENU = menuAnswer([[A, spent(6)], [B, spent(3)], [C, spent(1)]], "spend");
const DECK = [A, B, C].map(({ name, folder }) => ({ id: name, name, folders: [{ path: folder }] }));

const scope = (picked: UsedWorkspace | null, { tab = "overview", menu = MENU, deck = DECK }: { tab?: StatsTab; menu?: typeof MENU | null; deck?: typeof DECK } = {}) =>
  statsScopeView(menu, { tab, picked, deck });
const shown = (option: ScopeOptionView) =>
  option.kind === "every" ? [option.name, option.amount] : option.kind === "used" ? [option.whole, option.amount, option.share] : [option.whole, option.note];
const last = (view: StatsScopeView) => shown(present(view.options[view.options.length - 1], "the last option"));

describe("the workspace scope", () => {
  it("offers every workspace with the period's total, then each one with usage in it", () => {
    expect(scope(null).options.map(shown)).toEqual([
      ["All workspaces", "≈$10.00"],
      ["A", "≈$6.00", "60%"],
      ["B", "≈$3.00", "30%"],
      ["C", "≈$1.00", "10%"],
    ]);
    expect(scope(null).options.flatMap((option) => (option.kind === "used" ? [option.bar] : []))).toEqual([0.6, 0.3, 0.1]);
  });

  it("marks an amount that leaves something out, and gives no share where there is none", () => {
    const partly = sumOf({ input: 1_000 }, { costs: { input: 4 }, unpriced: { input: 10 } });
    const view = scope(null, { menu: menuAnswer([[A, partly], [B, sumOf({ input: 5 })]], "spend") });
    expect(view.options.map(shown)).toEqual([["All workspaces", "≈$4.00+"], ["A", "≈$4.00+", "100%"], ["B", "—", ""]]);
  });

  it("counts in the measure the answer was asked in", () => {
    const menu = menuAnswer([[A, sumOf({ input: 900 })], [B, sumOf({ input: 100, cacheReads: 50_000 }, { costs: { input: 6 } })]]);
    expect(scope(null, { menu }).options.map(shown)).toEqual([["All workspaces", "1k"], ["A", "900", "90%"], ["B", "100", "10%"]]);
  });

  it("keeps a picked workspace listed, and says so, when the period holds none of its usage", () => {
    expect(last(scope(OLD))).toEqual(["Old · closed", "no usage in 7 days"]);
    expect(last(scope(OLD, { menu: menuAnswer([[A, spent(1)]], "spend", { kind: "today" }) }))).toEqual(["Old · closed", "no usage today"]);
    const view = scope(OLD);
    expect(scopeWorkspace(view, view.value)).toBe(OLD);
  });

  it("hands back the workspace an option stands for — none for every workspace", () => {
    const view = scope(B);
    expect(view.options.map((option) => scopeWorkspace(view, option.value))).toEqual([null, A, B, C]);
    expect(scopeWorkspace(view, view.value)).toBe(B);
    expect(scopeWorkspace(view, scope(null).value)).toBeNull();
  });

  it("idles on a tab that never narrows, keeping the pick, with no way back offered there", () => {
    expect(scope(B)).toMatchObject({ idle: false, clear: "Show every workspace" });
    expect(scope(B, { tab: "breakdown" }).idle).toBe(false);
    for (const tab of ["limits", "weekly", "achievements"] as const) {
      expect(scope(B, { tab, menu: null })).toMatchObject({ idle: true, clear: null, value: scope(B).value });
      expect(last(scope(B, { tab, menu: null }))).toEqual(["B", ""]);
    }
    expect(statsScopeView(null, { tab: "overview", repairing: true, picked: B, deck: [] })).toMatchObject({ idle: true, clear: null });
    // Nothing to clear while every workspace shows.
    expect(scope(null).clear).toBeNull();
  });

  it("says what a pick narrows and what always counts every workspace", () => {
    expect(scope(null).note).toBe("Narrows Overview and Breakdown. Limits, Weekly and Achievements always count every workspace.");
  });
});

describe("the picked workspace", () => {
  it("is what the newest answer says of it, and stays itself while that is the same", () => {
    expect(pickedNow(MENU, B)).toBe(B);
    expect(pickedNow(MENU, { ...B })).toEqual(B);
    expect(pickedNow(MENU, { ...B, name: "Before it was renamed" })).toBe(B);
    expect(pickedNow(MENU, OLD), "it had no usage in the period").toBe(OLD);
    expect(pickedNow(null, B)).toBe(B);
    expect(pickedNow(MENU, null)).toBeNull();
  });
});
