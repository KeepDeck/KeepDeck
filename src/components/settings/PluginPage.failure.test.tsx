// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { InstalledPlugin } from "../../plugins";
import { PluginPage } from "./PluginPage";
import { API_VERSION } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";

const setEnabled = vi.hoisted(() => vi.fn(async () => {}));
const activate = vi.hoisted(() => vi.fn(async () => {}));
const restartPlugin = vi.hoisted(() => vi.fn(async () => {}));

vi.mock("../../app/runtimeContext", async () =>
  (await import("../../app/runtimeContext.test-support")).runtimePartsModule({
    plugins: {
      externalPluginInfo: () => null,
      pluginHost: { setEnabled, activate },
      restartPlugin,
    },
  }));
vi.mock("../../app/useSettings", () => ({ useSettings: () => null, useSettingsWrite: () => () => {} }));

const FAILED_PLUGIN: InstalledPlugin = {
  manifest: {
    id: "keepdeck.git",
    name: "Git",
    version: "1.4.0",
    minApiVersion: API_VERSION,
    category: "deck",
    capabilities: [],
    contributes: {},
  },
  source: "builtin",
  required: true,
  status: { kind: "failed", reason: "spawn keepdeck-git ENOENT" },
};

describe("PluginPage — the failure reason a user has to copy", () => {
  let root: Root;

  const render = (plugin: InstalledPlugin) => act(() =>
    root.render(createElement(PluginPage, { plugin, section: null, featureCatalog: [] })),
  );

  beforeEach(() => {
    document.body.innerHTML = '<div id="host"></div>';
    root = createRoot(present(document.getElementById("host"), "element \"host\""));
    setEnabled.mockClear();
    activate.mockClear();
    restartPlugin.mockClear();
    render(FAILED_PLUGIN);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const diagnostic = () =>
    [...document.querySelectorAll<HTMLElement>(".settings__hint")].find((el) =>
      el.textContent?.includes("failed:"),
    );

  it("spells out why the plugin broke, and lets that text be selected", () => {
    const line = diagnostic();
    expect(line, "no line carries the failure reason").toBeDefined();
    expect(present(line, "line").textContent).toContain("keepdeck.git");
    expect(present(line, "line").textContent).toContain("1.4.0");
    expect(present(line, "line").textContent).toContain("spawn keepdeck-git ENOENT");
    // The document baseline makes chrome unselectable; diagnostic text has to
    // ask for the exception by name, or it cannot be copied into a bug report.
    expect(present(line, "line").classList.contains("kd-selectable")).toBe(true);
  });

  it("keeps that selectable text OUT of the enable toggle's label", () => {
    // Selecting text inside a <label> activates the label, and this one's
    // control is the plugin's enable checkbox — so a press-drag across the
    // error would have disabled the plugin the user was trying to report.
    // Any future selectable text placed in this page owes the same distance.
    const line = diagnostic();
    expect(present(line, "line").closest("label")).toBeNull();

    for (const selectable of document.querySelectorAll(".kd-selectable")) {
      expect(
        selectable.closest("label"),
        `selectable text sits inside a <label>: ${selectable.textContent}`,
      ).toBeNull();
    }
  });

  it("keeps required plugins on and offers retry only for compatible failures", () => {
    const box = present(document.querySelector<HTMLInputElement>('input[type="checkbox"]'), "the toggle");
    expect(box.disabled).toBe(true);
    expect(box.checked).toBe(true);
    act(() => box.click());
    expect(setEnabled).not.toHaveBeenCalled();
    const retry = present(document.querySelector("button"), "retry");
    expect(retry.textContent).toBe("Retry");
    act(() => retry.click());
    expect(activate).toHaveBeenCalledExactlyOnceWith(FAILED_PLUGIN.manifest.id);
    expect(restartPlugin).not.toHaveBeenCalled();
    render({ ...FAILED_PLUGIN, status: { kind: "active" } });
    const restart = present(document.querySelector("button"), "restart");
    expect(restart.textContent).toBe("Restart");
    act(() => restart.click());
    expect(restartPlugin).toHaveBeenCalledExactlyOnceWith(FAILED_PLUGIN.manifest.id);
    render({ ...FAILED_PLUGIN, manifest: { ...FAILED_PLUGIN.manifest, minApiVersion: API_VERSION + 1 } });
    expect(document.querySelector("button")).toBeNull();
    expect(diagnostic()).toBeDefined();
  });

  it("still toggles an optional plugin from the label that remains", () => {
    render({ ...FAILED_PLUGIN, required: false, manifest: { ...FAILED_PLUGIN.manifest, id: "keepdeck.files", name: "Files" } });
    // The distance above must not have cost the toggle its own hit area.
    const label = present(document.querySelector<HTMLElement>(".settings__toggle"), "element \".settings__toggle\"");
    const name = present(label.querySelector<HTMLElement>(".settings__plugin-name"), "element \".settings__plugin-name\"");
    expect(name.closest("label")).toBe(label);

    const box = present(label.querySelector<HTMLInputElement>('input[type="checkbox"]'), "element 'input[type=\"checkbox\"]'");
    act(() => box.click());
    expect(setEnabled).toHaveBeenCalledTimes(1);
  });
});
