// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import type { PluginEvents, PluginKV } from "@keepdeck/plugin-api";
import { inertViewPorts, managerOf } from "../runPorts.test-support";
import { RunRuntimeContext } from "../runtime";
import { usePresets } from "./usePresets";

it("keeps usable presets through late reads, including a read overtaken by an edit", async () => {
  const reads: ((value: unknown) => void)[] = [];
  const slot: PluginKV = {
    get<T>(_key: string, accepts: (value: unknown) => value is T) {
      return new Promise<T | undefined>((resolve) => {
        reads.push((value) => resolve(accepts(value) ? value : undefined));
      });
    },
    set: vi.fn(async () => {}),
    delete: async () => {},
  };
  const onDeckChanged = vi.fn<PluginEvents["onDeckChanged"]>(() => ({ dispose: vi.fn() }));
  const ctx = inertViewPorts({ storage: { workspace: () => slot }, events: { onDeckChanged } });
  const host = document.createElement("div");
  const root = createRoot(host);
  const first = { id: "run-1", name: "Build", command: "make" };
  const added = { id: "run-2", name: "Check", command: "make check" };
  function Commands() {
    const [presets, save] = usePresets({ id: "w", instance: "one" });
    return createElement("button", { onClick: () => save([...presets, added]) },
      presets.map((preset) => preset.id).join(","));
  }

  const value = { manager: managerOf(), ctx };
  try {
    await act(async () => root.render(
      createElement(RunRuntimeContext.Provider, { value }, createElement(Commands)),
    ));
    const [load] = onDeckChanged.mock.calls[0];
    load();
    await act(async () => reads[1]([null, first, { command: 3 }]));
    await act(async () => reads[0]([]));
    load();
    act(() => host.querySelector("button")?.click());
    expect(slot.set).toHaveBeenCalledWith("presets", [first, added]);
    await act(async () => reads[2]([first]));
    expect(host.textContent).toBe("run-1,run-2");
  } finally {
    act(() => root.unmount());
  }
});
