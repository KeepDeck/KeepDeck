import { describe, expect, it } from "vitest";
import { recoveryOf, storeUnusable } from "./boardReadModels";

describe("the store's recovery, as the page reads it", () => {
  it("asks what a store can be recovered from only while its facts say it cannot be used", () => {
    expect(storeUnusable({ kind: "damaged" })).toBe(true);
    expect(storeUnusable({ kind: "missing" })).toBe(true);
    expect(storeUnusable({ kind: "too-new" })).toBe(true);
    // Usable, not said yet, or the boards off: nothing to ask.
    expect(storeUnusable({ kind: "ready" })).toBe(false);
    expect(storeUnusable({ kind: "pending" })).toBe(false);
    expect(storeUnusable(null)).toBe(false);
  });

  it("offers a damaged or missing store's backups, and a newer build's or a usable one nothing", () => {
    expect(recoveryOf({ kind: "damaged", error: { code: "corrupt", detail: "bad page" }, backups: [2, 1] })).toEqual({ kind: "damaged", backups: [2, 1] });
    expect(recoveryOf({ kind: "missing", left: { kind: "setAside" }, backups: [] })).toEqual({ kind: "missing", backups: [] });
    expect(recoveryOf({ kind: "tooNew", migration: "9" })).toBeNull();
    expect(recoveryOf({ kind: "ready" })).toBeNull();
  });
});
