// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "../../domain/settings";
import { DEFAULT_SETTINGS } from "../../domain/settings";
import { GeneralSection } from "./GeneralSection";
import { present } from "@keepdeck/plugin-api/testing";

const settings = vi.hoisted(() => ({ current: null as Settings | null }));
const settingsWrite = vi.hoisted(() => ({ updateSettings: vi.fn() }));
vi.mock("../../app/useSettings", async () =>
  (await import("../../app/testing")).settingsHooksOver(settings, settingsWrite.updateSettings),
);

// ArmRefusals reads the catalog. There are no refusals in this fixture.
vi.mock("../../app/useAgents", () => ({
  useAgents: () => ({ agents: [], loading: false }),
}));

// The MCP server row reads the transport's confirmed status from the app
// runtime, which these tests run without; its own suite drives the states.
vi.mock("../../app/mcp/useMcpStatus", () => ({
  useMcpStatus: () => ({
    socket: null,
    error: null,
  }),
}));
vi.mock("../../app/runtimeContext", async () =>
  (await import("../../app/runtimeContext.test-support")).runtimePartsModule({
    clipboard: {
      writeText: async () => {},
      readText: async () => "",
      readImageTempPath: async () => null,
    },
  }),
);

describe("GeneralSection", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    settingsWrite.updateSettings.mockReset();
    settings.current = { ...DEFAULT_SETTINGS };
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  const mount = () => act(() => root.render(createElement(GeneralSection)));

  const suspendedButtons = () =>
    new Map(
      Array.from(host.querySelectorAll<HTMLButtonElement>("button")).flatMap((b) =>
        b.textContent === "Keep pane" || b.textContent === "Tray"
          ? [[b.textContent, b] as const]
          : [],
      ),
    );

  it("keeps suspended panes by default and writes the tray placement alone", () => {
    mount();
    expect(suspendedButtons().get("Keep pane")?.className).toContain(
      "form__type--active",
    );
    expect(suspendedButtons().get("Tray")?.className).not.toContain(
      "form__type--active",
    );

    act(() => present(suspendedButtons().get("Tray"), "entry \"Tray\" in suspendedButtons()").click());
    expect(settingsWrite.updateSettings).toHaveBeenCalledTimes(1);
    expect(settingsWrite.updateSettings).toHaveBeenCalledWith({
      suspendedAgentPlacement: "tray",
    });
  });

  it("explains that restoring a suspended tray entry keeps it stopped", () => {
    settings.current = {
      ...DEFAULT_SETTINGS,
      suspendedAgentPlacement: "tray",
    };
    mount();
    expect(
      Array.from(host.querySelectorAll(".settings__hint"))
        .map((hint) => hint.textContent)
        .join(" "),
    ).toContain("restoring one keeps it stopped");
  });

  it("carries the MCP server row — a fact, not a preference, but it lives here", () => {
    mount();
    const labels = Array.from(host.querySelectorAll(".form__label")).map(
      (label) => label.textContent,
    );
    expect(labels[labels.length - 1]).toBe("MCP server");
  });
});
