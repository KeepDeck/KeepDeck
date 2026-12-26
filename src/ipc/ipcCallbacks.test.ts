// @vitest-environment happy-dom
import { invoke, transformCallback } from "@tauri-apps/api/core";
import { afterEach, describe, expect, it, vi } from "vitest";
import { pendingIpcCallbacks } from "./ipcCallbacks";

const GLUE = "__TAURI_INTERNALS__";

afterEach(() => {
  vi.restoreAllMocks();
  Reflect.deleteProperty(globalThis, GLUE);
});

it("keeps a subscription and both replies distinct when Tauri draws an occupied id", async () => {
  const callbacks = new Map<number, (value: unknown) => void>();
  const ids = [41, 41, 42, 42, 43, 41, 44];
  vi.spyOn(crypto, "getRandomValues").mockImplementation((array) => {
    const id = ids.shift();
    if (!(array instanceof Uint32Array) || id === undefined) throw new Error("unexpected draw");
    array[0] = id;
    return array;
  });
  const heard = vi.fn();
  Reflect.set(globalThis, GLUE, {
    callbacks,
    ipc: ({ callback, error }: { callback: number; error: number }) => {
      expect([callback, error]).toEqual([42, 43]);
      callbacks.get(error)?.("refused");
    },
  });
  const subscription = transformCallback(heard);
  await expect(invoke("command")).rejects.toBe("refused");
  const once = transformCallback(heard, true);
  callbacks.get(once)?.("once");
  callbacks.get(subscription)?.("report");
  expect([...callbacks.keys()]).toEqual([subscription]);
  expect(heard.mock.calls).toEqual([["once"], ["report"]]);
});

describe("pendingIpcCallbacks", () => {
  it("reads the size of the glue's callback registry", () => {
    Reflect.set(globalThis, GLUE, {
      callbacks: new Map([
        [1, () => {}],
        [2, () => {}],
        [3, () => {}],
      ]),
    });
    expect(pendingIpcCallbacks()).toBe(3);
  });

  it("answers null, not zero, when there is no Tauri glue", () => {
    expect(pendingIpcCallbacks()).toBeNull();
  });

  it("answers null when the glue exposes no registry", () => {
    Reflect.set(globalThis, GLUE, {});
    expect(pendingIpcCallbacks()).toBeNull();
  });
});
