// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createFakeHost,
  fakeManifest,
} from "../../../../packages/plugin-guest/src/fakeHost";
import { createBindingsStore } from "../bindingsStore";
import { clearRuntime, setRuntime } from "../runtime";
import type { VoiceSnapshot } from "../controller";
import { MODEL_CATALOG } from "../modelCatalog";
import { createRecordingLatch } from "../recordingLatch";
import { holdCommandsToTheManifest, shippedHost } from "../shippedHost.test-support";
import { TAB_TEXT } from "../tabView";
import { controllerOf, downloadsOf, modelsOf } from "../voiceFakes.test-support";
import type { ViewInstance, VisibleView } from "@keepdeck/plugin-api";
import { createVoiceView } from "./VoiceTab";
import { elementOf, elementsOf, present, speechTranscript } from "@keepdeck/plugin-api/testing";

const panel: VisibleView = {
  place: "panel", interactive: true, selectedPaneId: null,
  workspace: { id: "ws", instance: "one", cwd: "/repo", name: "app", panes: [], teams: [] },
};

const flush = () => new Promise((r) => setTimeout(r, 0));

/** A snapshot with two history rows of different tones. */
function snapshotWithHistory(): VoiceSnapshot {
  return {
    phase: "idle",
    mode: null,
    level: 0,
    device: null,
    reading: null,
    readingAt: 0,
    lastHold: null,
    micPick: null,
    history: [
      { at: 1, tone: "heard", text: "привет" },
      { at: 2, tone: "done", text: "готово" },
    ],
  };
}

describe("VoiceTab history click-to-copy", () => {
  let stage: HTMLElement;
  let root: Root;
  let view: ViewInstance;
  let writeText: ReturnType<typeof vi.fn>;
  let snap: VoiceSnapshot;
  let chooseMicrophone: ReturnType<typeof vi.fn>;

  beforeEach(async () => {
    document.body.innerHTML = "";
    stage = document.createElement("div");
    document.body.appendChild(stage);
    root = createRoot(stage);
    view = createVoiceView(panel);

    const host = createFakeHost({ manifest: fakeManifest("keepdeck.voice") });
    await flush();

    // Spy the clipboard write — the single thing this feature does.
    writeText = vi.fn(async (_text: string) => {});
    host.ctx.services.clipboard.writeText = writeText;

    snap = snapshotWithHistory();
    const controller = controllerOf({
      snapshot: () => snap,
      start: vi.fn(async () => {}),
      stop: vi.fn(async () => {}),
      clearHistory: vi.fn(),
      chooseMicrophone: (chooseMicrophone = vi.fn(async () => {})),
      cancel: vi.fn(async () => {}),
    });
    const modelsSnap = [{ ...MODEL_CATALOG[0], installed: true }];
    const models = modelsOf({ snapshot: () => modelsSnap });
    const downloads = downloadsOf();

    setRuntime({
      ctx: host.ctx,
      controller,
      downloads,
      models,
      bindings: createBindingsStore(host.ctx),
      recordingLatch: createRecordingLatch(),
    });
  });

  afterEach(() => {
    act(() => root.unmount());
    view.dispose();
    clearRuntime();
    vi.useRealTimers();
  });

  const render = () => act(() => root.render(createElement(view.Component)));
  const entries = () =>
    elementsOf(stage, ".voice__entry", HTMLElement);

  it("restores the exact row among simultaneous info entries after a hidden arrival and closes help", async () => {
    snap = { ...snap, history: [
      { at: 1, tone: "info", text: "first" },
      { at: 1, tone: "info", text: "second" },
    ] };
    const geometry = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      const parent = this.parentElement;
      if (!parent || !this.classList.contains("voice__entry")) return DOMRect.fromRect({});
      const index = Array.from(parent.children).indexOf(this);
      return DOMRect.fromRect({ y: index * 30 - parent.scrollTop, height: 30 });
    });
    try {
      await act(async () => { render(); });
      const log = () => elementOf(stage, ".voice__log", HTMLElement);
      log().scrollTop = 34;
      log().dispatchEvent(new Event("scroll"));
      act(() => elementOf(stage, ".voice__info", HTMLElement).click());
      expect(document.querySelector(".voice__help")).not.toBeNull();
      act(() => view.update({ place: "hidden" }));
      expect(document.querySelector(".voice__help")).toBeNull();
      expect(stage.querySelector(".voice__log")).toBeNull();
      act(() => root.render(null));
      snap = { ...snap, history: [{ at: 3, text: "new", tone: "info" }, ...snap.history] };
      view.update(panel);
      await act(async () => { render(); });
      expect(log().scrollTop).toBe(64);
      expect(document.querySelector(".voice__help")).toBeNull();
    } finally {
      geometry.mockRestore();
    }
  });

  it("ignores a clipboard result that arrives after hiding", async () => {
    vi.useFakeTimers();
    let finish = () => {};
    writeText.mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; }));
    await act(async () => { render(); });
    act(() => entries()[0].click());
    act(() => view.update({ place: "hidden" }));
    const before = vi.getTimerCount();
    await act(async () => { finish(); });
    expect(vi.getTimerCount()).toBe(before);
    await act(async () => view.update(panel));
    expect(stage.querySelector(".voice__entry--copied")).toBeNull();
  });

  it("asks to replug a microphone adding an offset", async () => {
    snap = {
      ...snap,
      device: "BY-PM700",
      lastHold: speechTranscript({ text: "привет", dcOffset: 0.3 }),
    };
    await act(async () => { render(); });
    const warning = stage.querySelector(".voice-micblock__warning--offset");
    expect(warning?.textContent).toContain("replug");
  });

  it("offers the connected microphones in the tab, and a choice goes to the controller", async () => {
    await act(async () => {
      render();
      await flush();
    });
    const trigger = elementOf(stage, ".voice-micblock button", HTMLElement);
    expect(trigger.textContent).toContain("System default (Test Microphone)");
    await act(async () => trigger.click());
    const option = present(
      [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
        (o) => o.textContent === "Test Microphone",
      ),
      "the Test Microphone option",
    );
    await act(async () => option.click());
    expect(chooseMicrophone).toHaveBeenCalledWith({ id: "fake:mic", name: "Test Microphone" });
  });

  it("says which device stood in when the pick was not connected", async () => {
    snap = { ...snap, device: "MacBook Pro Microphone", micPick: { id: "usb", name: "BY-PM700" } };
    await act(async () => { render(); });
    expect(stage.querySelector(".voice-micblock__standin")?.textContent).toBe(
      "Recording from MacBook Pro Microphone — BY-PM700 is not connected",
    );
  });

  it("opts the transcript back into selection — it exists to be copied out", async () => {
    await act(async () => { render(); });
    // Clicking a row copies it, but a user often wants half a sentence, and
    // the document baseline withholds selection unless the log asks by name.
    expect(
      present(stage.querySelector(".voice__log"), "the .voice__log element").classList.contains("kd-selectable"),
    ).toBe(true);
  });

  it("clicking a row copies its text and flashes the copied state", async () => {
    render();
    const [first] = entries();
    expect(first.querySelector(".voice__text")?.textContent).toBe("привет");

    await act(async () => {
      first.dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true }),
      );
      await flush();
    });

    expect(writeText).toHaveBeenCalledTimes(1);
    expect(writeText.mock.calls[0][0]).toBe("привет");
    // The row's text is briefly replaced by "Copied"; the tone glyph stays put.
    expect(first.querySelector(".voice__text")?.textContent).toBe("Copied");
    expect(first.querySelector(".voice__tone")?.textContent).toBe("🗣");
    expect(first.className).toContain("voice__entry--copied");
  });

  it("restores the original text after the flash expires", async () => {
    vi.useFakeTimers();
    render();
    const [first] = entries();

    await act(async () => {
      first.dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true }),
      );
      // Drain the writeText microtask so the flash lands.
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(first.querySelector(".voice__text")?.textContent).toBe("Copied");

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1200);
    });

    expect(first.querySelector(".voice__text")?.textContent).toBe("привет");
    expect(first.className).not.toContain("voice__entry--copied");
  });

  it("flashes 'Copy failed' (red) when the clipboard write rejects", async () => {
    render();
    writeText.mockRejectedValueOnce(new Error("denied"));
    const [first] = entries();

    await act(async () => {
      first.dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true }),
      );
      await flush();
    });

    expect(first.querySelector(".voice__text")?.textContent).toBe("Copy failed");
    expect(first.className).toContain("voice__entry--failed");
  });

  it("Enter and Space both copy (keyboard parity)", async () => {
    render();
    const [, second] = entries();

    for (const key of ["Enter", " "]) {
      await act(async () => {
        second.dispatchEvent(
          new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
        );
        await flush();
      });
    }

    expect(writeText).toHaveBeenCalledTimes(2);
    expect(writeText.mock.calls.every((call) => call[0] === "готово")).toBe(true);
  });

  it("ignores key-repeat so holding Enter does not flood the clipboard", async () => {
    render();
    const [first] = entries();

    await act(async () => {
      first.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Enter",
          repeat: true,
          bubbles: true,
          cancelable: true,
        }),
      );
      await flush();
    });

    expect(writeText).not.toHaveBeenCalled();
  });

  it("does not copy when a drag-select ends IN this row (manual copy fallback)", async () => {
    render();
    // A selection that touches the clicked row — the user is drag-selecting.
    const selection = present(window.getSelection(), "the selection");
    selection.selectAllChildren(entries()[0]);
    // happy-dom answers containsNode wrongly, so the geometry is stated.
    const touches = vi.spyOn(selection, "containsNode").mockReturnValue(true);

    await act(async () => {
      entries()[0].dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true }),
      );
      await flush();
    });

    expect(writeText).not.toHaveBeenCalled();
    touches.mockRestore();
    selection.removeAllRanges();
  });

  it("still copies when the active selection is in ANOTHER element", async () => {
    render();
    // A selection elsewhere must NOT block the copy on this row.
    const elsewhere = document.body.appendChild(document.createElement("p"));
    elsewhere.textContent = "selected";
    const selection = present(window.getSelection(), "the selection");
    selection.selectAllChildren(elsewhere);
    // happy-dom answers containsNode wrongly, so the geometry is stated.
    const touches = vi.spyOn(selection, "containsNode").mockReturnValue(false);

    await act(async () => {
      entries()[0].dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true }),
      );
      await flush();
    });

    expect(writeText).toHaveBeenCalledTimes(1);
    touches.mockRestore();
    selection.removeAllRanges();
  });
});

describe("VoiceTab with no model yet", () => {
  holdCommandsToTheManifest();

  afterEach(() => {
    clearRuntime();
  });

  it("sends the person to Settings to choose one, through a command the manifest it ships lets it run", async () => {
    document.body.innerHTML = "";
    const stage = document.body.appendChild(document.createElement("div"));
    const root = createRoot(stage);
    const view = createVoiceView(panel);
    const host = shippedHost();
    // One snapshot, as a store holds it: a new list each read is a change.
    const none = [{ ...MODEL_CATALOG[0], installed: false }];
    setRuntime({
      ctx: host.ctx,
      controller: controllerOf(),
      downloads: downloadsOf(),
      models: modelsOf({ snapshot: () => none }),
      bindings: createBindingsStore(host.ctx),
      recordingLatch: createRecordingLatch(),
    });
    await act(async () => {
      root.render(createElement(view.Component));
      await flush();
    });
    const button = present(
      [...stage.querySelectorAll<HTMLElement>("button")].find((candidate) => candidate.textContent === TAB_TEXT.setupAction),
      "the setup screen's button",
    );
    await act(async () => button.click());
    expect(host.executedCommands).toEqual([{ id: "settings.open", args: {} }]);
    act(() => root.unmount());
    view.dispose();
  });
});
