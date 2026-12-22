// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { artifactChanges, boardRig } from "../../app/testing";
import { AppRuntimeProvider } from "../../app/runtimeContext";
import { shownAt } from "../../presentation/tasks/published.test-support";
import type { ArtifactMetaRow } from "../../app/artifacts/registryRead";
import {
  installResizeObserver,
  pinListViewport,
} from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { ArtifactsDialog } from "./ArtifactsDialog";

// Doubled at the IPC edge only: the dialog, its machine and the shared
// open-by-identity ladder all run for real, which is the seam worth
// covering — a row on screen has to reach the browser.
vi.mock("../../ipc/artifacts", () => ({
  artifactResolveUrls: vi.fn(),
  artifactDelete: vi.fn(),
}));
vi.mock("../../ipc/app", () => ({ openUrl: vi.fn() }));

import { openUrl } from "../../ipc/app";
import { artifactDelete, artifactResolveUrls } from "../../ipc/artifacts";
import type { ArtifactsRegistryReadPort } from "../../app/artifacts/registryRead";
import { present } from "@keepdeck/plugin-api/testing";

// The reads are a port the dialog is handed, doubled as one object for the
// whole file — the machine keys its list effect on it.
const listed = vi.fn<ArtifactsRegistryReadPort["list"]>();
const history = vi.fn<ArtifactsRegistryReadPort["versions"]>();
const reads: ArtifactsRegistryReadPort = { list: listed, versions: history };
const resolved = vi.mocked(artifactResolveUrls);
const removed = vi.mocked(artifactDelete);
const opened = vi.mocked(openUrl);

const row = (id: string, over: Partial<ArtifactMetaRow> = {}): ArtifactMetaRow => ({
  id,
  title: `The ${id}`,
  versionCount: 3,
  updatedAt: Date.now(),
  generation: `gen-${id}`,
  ...over,
});

/** The workspace's boards, and the way from here to one of their tasks. */
let boards: ReturnType<typeof boardRig>;
const onOpenTask = vi.fn();

let host: HTMLDivElement;
let root: Root;
// The list is windowed, and happy-dom computes no geometry: without a
// pinned viewport the virtualizer sees a zero-height container and
// draws nothing at all. This imitates the browser, not the list.
let restoreViewport: () => void;

// The dialog portals to document.body, so every query starts there.
const buttonWithText = (text: string) =>
  Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find(
    (button) => button.textContent === text,
  );
const rowsOnScreen = () =>
  Array.from(document.querySelectorAll(".artifacts__row"));

/** Mount SYNCHRONOUSLY: awaiting a sync `act` yields to the microtask
 * queue, which is where the list promise settles — its setState would
 * then land outside any act and warn. `settle` is the one await. */
const render = (
  activeWs: { id: string; name: string } | null = { id: "ws-1", name: "KeepDeck" },
) => {
  act(() =>
    root.render(createElement(AppRuntimeProvider, { runtime: { tasks: boards.access } }, createElement(ArtifactsDialog, { activeWs, reads, onOpenTask, onClose: () => {} }))),
  );
};
const settle = () => act(async () => {});

beforeEach(() => {
  boards = boardRig();
  onOpenTask.mockClear();
  installResizeObserver();
  restoreViewport = pinListViewport("artifacts__body", 600);
  document.body.innerHTML = "";
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  listed.mockReset().mockResolvedValue([row("auth-flow"), row("deck-layout")]);
  resolved.mockReset().mockResolvedValue({
    url: "http://127.0.0.1:56513/a/tok/auth-flow",
    indexUrl: "http://127.0.0.1:56513/idx/",
  });
  opened.mockReset().mockResolvedValue(undefined);
  removed.mockReset().mockResolvedValue({
    id: "auth-flow",
    deleted: true,
    versionCount: 1,
    createdAt: 1,
  });
  history.mockReset().mockResolvedValue([
    { n: 1, at: Date.now(), size: 10 },
    { n: 2, at: Date.now(), size: 20, message: "fixed the axis" },
  ]);
});

afterEach(() => {
  act(() => root.unmount());
  restoreViewport();
});

describe("ArtifactsDialog", () => {
  it("names the tasks that hold an artifact under its row, each a way to that task, and says nothing of one no task holds", async () => {
    // The last life: task-5 carries kd-tasks.
    listed.mockResolvedValue([row("kd-tasks"), row("auth-flow")]);
    render();
    act(() => boards.feed.switched(true));
    act(() => boards.publish(shownAt(4, 27)));
    await settle();
    const lines = Array.from(document.querySelectorAll(".artifacts__tasks"));
    expect(lines.map((line) => line.textContent)).toEqual(["task-5"]);
    expect(lines[0]?.closest(".artifacts__item")?.textContent).toContain("The kd-tasks");
    act(() => present(lines[0]?.querySelector("button"), "task-5's tag").click());
    expect(onOpenTask).toHaveBeenCalledExactlyOnceWith("ws-1", "task-5");
    // The artifact itself was not opened by it.
    expect(resolved).not.toHaveBeenCalled();
  });

  it("gives each row its identity, not its address", async () => {
    // A url is what dies on restart, so a row does not show one at all —
    // its id and its version count are what it says.
    render();
    await settle();
    expect(rowsOnScreen()).toHaveLength(2);
    const first = rowsOnScreen()[0]?.textContent ?? "";
    expect(first).toContain("The auth-flow");
    expect(first).toContain("auth-flow");
    expect(first).toContain("v3");
    // The title clamps to two lines — the shared class, not a copy.
    expect(rowsOnScreen()[0]?.querySelector(".artifacts__row-title")?.classList.contains("kd-two-lines")).toBe(true);
    expect(document.body.textContent).not.toContain("127.0.0.1");
  });

  it("opens through the row itself, which carries no Open button", async () => {
    render();
    await settle();
    // The row is the control; pressing a row is how a list says "this one".
    expect(buttonWithText("Open")).toBeUndefined();

    act(() =>
      rowsOnScreen()[0]
        ?.querySelector<HTMLButtonElement>(".artifacts__row-open")
        ?.click(),
    );
    await settle();

    expect(resolved).toHaveBeenCalledWith({ workspaceId: "ws-1" }, "auth-flow");
    expect(opened).toHaveBeenCalledWith("http://127.0.0.1:56513/a/tok/auth-flow");
  });

  it("follows the store on its own, with no refresh control to press", async () => {
    render();
    await settle();
    expect(rowsOnScreen()).toHaveLength(2);
    expect(buttonWithText("Refresh")).toBeUndefined();

    listed.mockResolvedValueOnce([row("auth-flow"), row("deck-layout"), row("port-map")]);
    act(() => artifactChanges.changed());
    await settle();

    expect(rowsOnScreen()).toHaveLength(3);
  });

  it("deletes from the row's ×, but only through a confirmation", async () => {
    render();
    await settle();

    act(() =>
      rowsOnScreen()[0]
        ?.querySelector<HTMLButtonElement>(".ui-remove")
        ?.click(),
    );

    // The question is asked in-app and names the artifact.
    expect(document.body.textContent).toContain("Delete artifact");
    expect(document.body.textContent).toContain("The auth-flow");
    expect(removed).not.toHaveBeenCalled();

    listed.mockResolvedValueOnce([row("deck-layout")]);
    act(() => buttonWithText("Delete")?.click());
    await settle();

    // The answer names the incarnation it was asked about, so the store
    // refuses if the id came to mean something else in between.
    expect(removed).toHaveBeenCalledWith({
      workspaceId: "ws-1",
      slug: "auth-flow",
      expectedGeneration: "gen-auth-flow",
    });
    expect(rowsOnScreen()).toHaveLength(1);
  });

  it("shows a row's history newest first, under that row", async () => {
    // Iteration history is the shape of an artifact, and until now only
    // agents could see it.
    render();
    await settle();

    act(() => buttonWithText("History")?.click());
    await settle();

    const opened = document.querySelector(".artifacts__history");
    expect(opened).not.toBeNull();
    // Directly after the row it belongs to, not at the end of the list.
    expect(opened?.previousElementSibling).toBe(rowsOnScreen()[0]);
    const lines = Array.from(
      opened?.querySelectorAll(".artifacts__version-n") ?? [],
    ).map((n) => n.textContent);
    expect(lines).toEqual(["v2", "v1"]);
    expect(opened?.textContent).toContain("fixed the axis");
  });

  it("draws a window of a long list, not the whole of it", async () => {
    // A workspace has no artifact ceiling — an agent publishes as many
    // as the work needs, and nothing prunes them.
    listed.mockResolvedValueOnce(
      Array.from({ length: 500 }, (_, i) => row(`a${i}`)),
    );
    render();
    await settle();

    const drawn = rowsOnScreen().length;
    expect(drawn).toBeGreaterThan(0);
    expect(drawn).toBeLessThan(50);
    // …and the scrollbar still describes all of them: the spacer is the
    // measured sum, so the list is as tall as 500 rows even though 500
    // rows are not in the DOM.
    const spacer = document.querySelector<HTMLElement>(".artifacts__list");
    expect(Number.parseFloat(spacer?.style.height ?? "0")).toBeGreaterThan(
      drawn * 56,
    );
  });

  it("narrows the list as the user types, and says so when nothing is left", async () => {
    render();
    await settle();
    expect(rowsOnScreen()).toHaveLength(2);

    const search = present(document.querySelector<HTMLInputElement>(".artifacts__search"), "the .artifacts__search element");
    // React tracks a controlled input's value through its own setter, so
    // a plain assignment is invisible to it — the sessions browser's
    // tests type the same way.
    const type = (text: string) =>
      act(() => {
        present(present(Object.getOwnPropertyDescriptor(
          Object.getPrototypeOf(search),
          "value",
        ), "the value setter").set, "the value setter").call(search, text);
        search.dispatchEvent(new Event("input", { bubbles: true }));
      });

    type("deck");
    expect(rowsOnScreen()).toHaveLength(1);
    expect(rowsOnScreen()[0]?.textContent).toContain("deck-layout");
    // No re-read: the rows in hand are the whole workspace, so a query
    // is a filter, not a question for the store.
    expect(listed).toHaveBeenCalledTimes(1);

    type("zzz");
    expect(rowsOnScreen()).toHaveLength(0);
    expect(document.body.textContent).toContain("Nothing matches");
    // …and the box is still there to fix what was typed.
    expect(document.querySelector(".artifacts__search")).not.toBeNull();
  });

  it("says nothing is published only when the store said so", async () => {
    listed.mockResolvedValueOnce([]);
    render();
    await settle();
    expect(document.body.textContent).toContain("Nothing published yet");
  });

  it("shows a refusal in the store's own words instead of an empty library", async () => {
    listed.mockRejectedValueOnce(
      new Error("artifact store is off — turn Fleet artifacts on first"),
    );
    render();
    await settle();
    expect(document.body.textContent).toContain(
      "artifact store is off — turn Fleet artifacts on first",
    );
    expect(document.body.textContent).not.toContain("Nothing published yet");
  });

  it("reads no store at all without a workspace", async () => {
    render(null);
    await settle();
    expect(listed).not.toHaveBeenCalled();
    expect(document.body.textContent).toContain("No workspace open");
  });
});
