import { describe, expect, it } from "vitest";
import {
  DEFAULT_SETTINGS,
  SCROLLBACK_MAX,
  SCROLLBACK_MIN,
  clampScrollback,
  defaultSettingsDocument,
  serializeSettings,
  settingsCodecs,
  withPluginMuted,
  withSettings,
} from ".";
import { restore } from "./settings.testSupport";

/** How a chosen value enters a document, and the two value helpers. */

describe("withSettings", () => {
  it("records the patched key as chosen and resolves the value", () => {
    const doc = withSettings(defaultSettingsDocument(), { suspendedAgentPlacement: "tray" });
    expect(doc.chosen).toEqual({ suspendedAgentPlacement: "tray" });
    expect(doc.settings.suspendedAgentPlacement).toBe("tray");
    // Everything else still resolves to its default, and stays unchosen.
    expect(doc.settings.usageDisplay).toBe(DEFAULT_SETTINGS.usageDisplay);
    expect(serializeSettings(doc)).not.toContain("usageDisplay");
  });

  it("records a value that equals the default — choosing it IS a decision", () => {
    const doc = withSettings(defaultSettingsDocument(), { artifacts: false });
    expect(doc.chosen).toEqual({ artifacts: false });
    expect(JSON.parse(serializeSettings(doc)).artifacts).toBe(false);
  });

  it("accumulates decisions and never mutates its input", () => {
    const base = defaultSettingsDocument();
    const once = withSettings(base, { defaultYolo: true });
    const twice = withSettings(once, { suspendedAgentPlacement: "tray" });
    expect(twice.chosen).toEqual({ defaultYolo: true, suspendedAgentPlacement: "tray" });
    expect(once.chosen).toEqual({ defaultYolo: true });
    expect(base.chosen).toEqual({});
  });

  it("keeps the stored file's unknown keys across a change", () => {
    const stored = restore('{"futureToggle":true}');
    expect(withSettings(stored, { defaultYolo: true }).extras).toMatchObject({
      futureToggle: true,
    });
  });

  it("drops an explicit undefined instead of recording an erased decision", () => {
    // `Partial<Settings>` admits `{artifacts: undefined}`, and JSON.stringify
    // then omits the key — so recording it would mark a setting chosen and
    // erased at the same time.
    const doc = withSettings(defaultSettingsDocument(), {
      artifacts: undefined,
      suspendedAgentPlacement: "tray",
    });
    expect(doc.chosen).toEqual({ suspendedAgentPlacement: "tray" });
    expect(doc.settings.artifacts).toBe(false);
  });

  it("drops a key the settings table does not know", () => {
    // A wider object is a Partial<Settings> to the compiler — the way a stray
    // key reaches a patch in typed code.
    const patch = { suspendedAgentPlacement: "tray" as const, bogus: 1 };
    const doc = withSettings(defaultSettingsDocument(), patch);
    expect(doc.chosen).toEqual({ suspendedAgentPlacement: "tray" });
    expect(serializeSettings(doc)).not.toContain("bogus");
  });

  it("the resolved settings always equal the defaults overlaid with the decisions", () => {
    const doc = withSettings(restore('{"scrollback":20000}'), { suspendedAgentPlacement: "tray" });
    expect(doc.settings).toEqual({ ...DEFAULT_SETTINGS, ...doc.chosen });
  });
});

describe("DEFAULT_SETTINGS", () => {
  it("is every table default, in the table's key order", () => {
    // The order is the saved key order, and SETTINGS_KEYS is read off it.
    expect(Object.entries(DEFAULT_SETTINGS)).toEqual(
      settingsCodecs().map(([key, codec]) => [key, codec.default]),
    );
  });
});

describe("clampScrollback", () => {
  it("keeps in-range values and pulls the rest to the nearest bound", () => {
    expect(SCROLLBACK_MIN).toBe(10_000);
    expect(SCROLLBACK_MAX).toBe(1_000_000);
    expect(clampScrollback(10_000)).toBe(10_000);
    expect(clampScrollback(1_000_000)).toBe(1_000_000);
    expect(clampScrollback(5)).toBe(SCROLLBACK_MIN);
    expect(clampScrollback(1e9)).toBe(SCROLLBACK_MAX);
    expect(clampScrollback(20_000.7)).toBe(20_001);
  });
});

describe("withPluginMuted", () => {
  it("adds once, removes cleanly, and never mutates the input", () => {
    const prefs = {
      enabled: true,
      mode: "system-and-app" as const,
      mutedPlugins: ["a"],
    };
    const muted = withPluginMuted(withPluginMuted(prefs, "b", true), "b", true);
    expect(muted.mutedPlugins).toEqual(["a", "b"]); // dedup: no stacking
    expect(withPluginMuted(muted, "b", false).mutedPlugins).toEqual(["a"]);
    expect(withPluginMuted(prefs, "a", false).mutedPlugins).toEqual([]);
    expect(prefs.mutedPlugins).toEqual(["a"]); // input untouched
  });
});
