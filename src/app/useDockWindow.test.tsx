// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { createContributionRegistries } from "../plugins/registries/contributions";
import { createPluginViews } from "./pluginViews";
import { DockRegion } from "../components/dock/DockRegion";
import { DockPanel } from "../components/dock/DockPanel";
import { commands } from "./commandRegistry";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { DownloadManager, tauriDownloadBackend } from "./downloadManager";
import { followPluginNotification } from "./notificationNavigation";
import { createPluginManager } from "./pluginManager";
import { useDockRequest, useDockWindow } from "./useDockWindow";
import { closeDockWindow, type DockWindowEvent, focusDockPreview } from "../ipc/dockWindow";

vi.mock("./runtimeContext", async (original) => ({
  ...await original<typeof import("./runtimeContext")>(),
  ...(await import("./runtimeContext.test-support")).runtimePartsModule({
    windowPointer: {
      pointerInWindow: async () => true,
      pointerOnWindow: async () => null,
    },
  }),
}));

let receive: (event: DockWindowEvent, id: string) => void;
let current: string;
const refused = vi.fn();
let popup: ReturnType<typeof useDockWindow>;
vi.mock("../ipc/dockWindow", () => ({
  onDockWindowEvent: async (callback: typeof receive) => {
    receive = callback;
    return () => {};
  },
  focusDockPreview: vi.fn(async () => true),
  closeDockWindow: vi.fn(async () => {}),
}));

function Tool() {
  const [count, set] = useState(0);
  return <button data-tool onClick={() => set(count + 1)}>{count}</button>;
}

function Tools({ workspace, preview = false }: { workspace?: string; preview?: boolean }) {
  popup = useDockWindow(workspace, preview, refused);
  return <DockPanel
    activeTab="files"
    tabs={[{ id: "files", label: "Files", detachable: true, element: <><Tool /><button data-preview onClick={popup.requestPreview} /></> }]}
    visible={!popup.target} pinned expanded={false}
    onSelectTab={vi.fn()} onPin={vi.fn()} onClose={vi.fn()} onExpand={vi.fn()} onEditing={vi.fn()}
    popup={popup} onReturn={popup.close}
  />;
}

let root: ReturnType<typeof createRoot>;
let child: Window;
const tool = (doc: Document) => present(doc.querySelector<HTMLButtonElement>("[data-tool]"), "plugin");
const open = () => act(async () => {
  const buttons = Array.from(document.querySelectorAll("button"));
  present(buttons.find((b) => b.textContent === "Window"), "Window").click();
});
function requestId(url: string | URL | undefined) {
  expect(String(url)).toMatch(/^about:blank[?]kd=[0-9a-f-]{36}$/);
  return "dock-" + new URL(String(url)).searchParams.get("kd");
}
beforeEach(async () => {
  document.body.innerHTML = "<main></main>";
  child = present(window.open("about:blank", "_blank", "popup=yes"), "popup");
  vi.spyOn(window, "open").mockImplementation((url) => {
    current = requestId(url);
    receive("ready", current);
    return child;
  });
  root = createRoot(present(document.querySelector("main"), "app"));
  await act(async () => root.render(<Tools workspace="one" />));
});
afterEach(() => {
  act(() => root.unmount());
  child.close();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

it("carries the same interactive tool into the child and back", async () => {
  const original = tool(document);
  act(() => original.click());
  await open();
  expect(document.querySelector("[data-tool]")).toBeNull();
  const moved = tool(child.document);
  expect(moved === original).toBe(true);
  expect(moved.textContent).toBe("1");
  act(() => moved.click());
  act(() => receive("closed", "previous"));
  expect(tool(child.document).textContent).toBe("2");
  act(() => present(child.document.querySelector<HTMLButtonElement>(".dock__actions button"), "Panel").click());
  expect(tool(child.document).textContent).toBe("2");
  act(() => receive("closed", current));
  expect(tool(document).textContent).toBe("2");
  expect(closeDockWindow).toHaveBeenCalledWith(current);
});

it("keeps the panel when native closure arrives before the proxy", async () => {
  vi.mocked(window.open).mockImplementationOnce((url) => {
    receive("closed", requestId(url));
    return child;
  });
  const original = tool(document);
  await open();
  expect(tool(document) === original).toBe(true);
  expect(child.document.querySelector("[data-tool]")).toBeNull();
});

it("returns the tool on native close and closes the popup on workspace change", async () => {
  await open();
  act(() => receive("closed", current));
  expect(tool(document).textContent).toBe("0");
  expect(closeDockWindow).not.toHaveBeenCalled();
  const old = current;
  await open();
  expect(old).not.toBe(current);
  act(() => receive("closed", old));
  expect(tool(child.document).textContent).toBe("0");
  await act(async () => root.render(<Tools workspace="two" />));
  expect(closeDockWindow).toHaveBeenCalledWith(current);
  expect(tool(document).textContent).toBe("0");
});

const previewFile = () => act(async () => {
  present(child.document.querySelector<HTMLButtonElement>("[data-preview]"), "open preview").click();
});

it("brings resident file previews forward and returns to the originating window", async () => {
  await open();
  await previewFile();
  await act(async () => root.render(<Tools workspace="one" preview />));
  expect(focusDockPreview).toHaveBeenLastCalledWith(current, true);
  // Another file while the preview is still open.
  await previewFile();
  expect(focusDockPreview).toHaveBeenCalledTimes(2);
  expect(focusDockPreview).toHaveBeenLastCalledWith(current, true);
  await act(async () => root.render(<Tools workspace="one" />));
  expect(focusDockPreview).toHaveBeenLastCalledWith(current, false);
  await act(async () => root.render(<Tools />));
  expect(closeDockWindow).toHaveBeenCalledWith(current);
});

it("leaves focus with the main window for previews opened there", async () => {
  vi.mocked(focusDockPreview).mockResolvedValueOnce(false);
  await open();
  await previewFile();
  await act(async () => root.render(<Tools workspace="one" preview />));
  await act(async () => root.render(<Tools workspace="one" />));
  expect(focusDockPreview).toHaveBeenCalledTimes(1);
});

it.each(["pending", "open", "select"])("keeps a temporary tool when the remembered tab arrives (%s)", async phase => {
  const { views } = createContributionRegistries();
  const create = () => ({ Component: Tool, update: vi.fn(), dispose: vi.fn() });
  views.add("p", { id: "files", label: "Files", detachable: true, create });
  const owner = createPluginViews(views, () => true, vi.fn(), () => undefined);
  const select = vi.fn();
  const display = vi.fn();
  function Region() {
    const popup = useDockWindow("one", false);
    return <DockRegion
      tabs={{
        owner, contributions: views.list(), crashes: [], instance: "one", selectedPaneId: null, openTeamId: null,
        snapshot: () => ({ id: "one", instance: "one", name: "One", cwd: "/", panes: [], teams: [] }),
        onOpenPreview: popup.requestPreview,
      }}
      activeTab="p:git" control={{ pinned: true, togglePin: vi.fn() }}
      onSelectTab={select} onDisplay={display} blocked={false} popup={popup}
    />;
  }
  if (phase !== "open") vi.mocked(window.open).mockImplementationOnce(url => {
    current = requestId(url);
    return child;
  });
  await act(async () => root.render(<Region />));
  const original = tool(document);
  await open();
  act(() => {
    views.add("p", { id: "git", label: "Git", detachable: true, create });
    root.render(<Region />);
  });
  const selected = () => document.querySelector('[role=tab][aria-selected="true"]')?.textContent;
  expect(selected()).toBe("Files");
  expect(closeDockWindow).not.toHaveBeenCalled();
  expect(select).not.toHaveBeenCalled();
  if (phase === "select") {
    act(() => present(document.querySelector<HTMLButtonElement>('[role=tab][aria-selected="false"]'), "Git").click());
    expect(closeDockWindow).toHaveBeenCalledWith(current);
    expect(select).toHaveBeenCalledWith("p:git");
    expect(selected()).toBe("Git");
    return;
  }
  if (phase === "pending") act(() => receive("ready", current));
  expect(tool(child.document) === original).toBe(true);
  expect(closeDockWindow).not.toHaveBeenCalled();
  act(() => receive("closed", current));
  expect(selected()).toBe("Git");
});

it("never delivers the previous window to a closed dock in the next workspace", async () => {
  const { views } = createContributionRegistries();
  const update = vi.fn();
  const create = vi.fn(() => ({ Component: Tool, update, dispose: vi.fn() }));
  views.add("p", { id: "files", label: "Files", detachable: true, create });
  const owner = createPluginViews(views, () => true, vi.fn(), () => undefined);
  const display = vi.fn();
  function Region({ instance }: { instance: string }) {
    const popup = useDockWindow(instance, false);
    return (
      <DockRegion
        key={instance}
        tabs={{
          owner, contributions: views.list(), crashes: [], instance, selectedPaneId: null, openTeamId: null,
          snapshot: () => ({ id: instance, instance, name: instance, cwd: "/", panes: [], teams: [] }),
          onOpenPreview: popup.requestPreview,
        }}
        activeTab="p:files"
        control={{ pinned: instance === "one", togglePin: vi.fn() }}
        onSelectTab={vi.fn()} onDisplay={display} blocked={false} popup={popup}
      />
    );
  }
  await act(async () => root.render(<Region instance="one" />));
  await open();
  expect(tool(child.document).textContent).toBe("0");
  await act(async () => root.render(<Region instance="two" />));
  expect(create).toHaveBeenCalledOnce();
  expect(update.mock.calls.map(([facts]) => facts.place)).toEqual(["window", "hidden"]);
  expect(display).toHaveBeenLastCalledWith("hidden");
  expect(closeDockWindow).toHaveBeenCalledWith(current);
});

it("cancels a null proxy and ignores late ready without consuming a second window", async () => {
  vi.mocked(window.open).mockImplementationOnce((url) => {
    current = requestId(url);
    return null;
  });
  const original = tool(document);
  await open();
  expect(tool(document) === original).toBe(true);
  expect(closeDockWindow).toHaveBeenCalledExactlyOnceWith(current);
  expect(popup.open).toBeNull();
  act(() => receive("ready", current));
  expect(tool(document) === original).toBe(true);
  act(() => receive("closed", current));
  await open();
  expect(tool(child.document) === original).toBe(true);
});

it("cancels a pending native opening and ignores its late events", async () => {
  vi.mocked(window.open).mockImplementationOnce((url) => {
    current = requestId(url);
    return child;
  });
  await open();
  const old = current;
  expect(tool(document).textContent).toBe("0");
  const show = vi.fn();
  act(() => popup.route("one", {}, show));
  act(() => receive("ready", old));
  expect(closeDockWindow).toHaveBeenCalledExactlyOnceWith(old);
  expect(show).not.toHaveBeenCalled();
  expect(popup.target).toBeNull();
  act(() => receive("closed", old));
  expect(show).toHaveBeenCalledOnce();
  await open();
  act(() => { receive("ready", old); receive("closed", old); });
  expect(popup.target?.id).toBe(current);
});

it("keeps the tool on refusal and honors only the latest destination on retry", async () => {
  await open();
  const previous = tool(child.document);
  const first = vi.fn();
  const last = vi.fn();
  act(() => popup.route("one", {}, first));
  act(() => receive("refused", current));
  expect(refused).toHaveBeenCalledOnce();
  expect(tool(child.document) === previous).toBe(true);
  expect(first).not.toHaveBeenCalled();
  act(() => {
    popup.route("one", {}, first);
    popup.route("one", {}, last);
    popup.returnToPanel(current, first);
  });
  expect(closeDockWindow).toHaveBeenCalledTimes(2);
  expect(last).not.toHaveBeenCalled();
  act(() => receive("closed", current));
  expect(first).not.toHaveBeenCalled();
  expect(last).toHaveBeenCalledOnce();
  expect(tool(document) === previous).toBe(true);
});

it("moves Files and Git by notification only after confirmed close, keeping one instance of each", async () => {
  const ref = { id: "ws", instance: createWorkspaceInstance() };
  const state = {
    activeId: ref.id, workspaces: [{ ...ref, folders: [], name: "Workspace", worktreeBaseDir: null, panes: [] }],
  };
  const manager = createPluginManager(
    new DownloadManager(tauriDownloadBackend),
    { lease: vi.fn(), workspace: () => null, claimed: vi.fn() }, commands, async () => [],
  );
  manager.wireDeckAccess({ workspaces: () => state.workspaces, roots: () => new Map(), setPluginSlot: vi.fn() });
  const { views } = manager.pluginRegistries;
  const toolOf = (label: string) => {
    const update = vi.fn();
    const create = vi.fn(() => ({ Component: () => <button data-tool>{label}</button>, update, dispose: vi.fn() }));
    views.add(label, { id: "main", label, detachable: true, create });
    return { create, places: () => update.mock.calls.map(([facts]) => facts.place) };
  };
  const files = toolOf("Files");
  const git = toolOf("Git");
  const display = vi.fn();
  const select = vi.fn();
  const pin = vi.fn();
  function Region() {
    const [active, pick] = useState<string | null>(null);
    const window = useDockWindow(ref.instance, false, refused);
    const request = useDockRequest(manager, window, ref.instance, select);
    return (
      <DockRegion
        request={request}
        tabs={{
          owner: manager.pluginViews, contributions: views.list(), crashes: [],
          instance: ref.instance, selectedPaneId: null, openTeamId: null,
          snapshot: () => ({ ...ref, name: "Workspace", cwd: "/", panes: [], teams: [] }),
          onOpenPreview: window.requestPreview,
        }}
        activeTab={active} control={{ pinned: false, togglePin: pin }}
        onSelectTab={pick} onDisplay={display} blocked={false} popup={window}
      />
    );
  }
  await act(async () => root.render(<Region />));
  const notify = (pluginId: string, accepted = true) => act(() => {
    expect(followPluginNotification(
      { type: "plugin", pluginId, viewId: "main", workspace: ref },
      state, manager.revealPluginView, select,
    )).toBe(accepted);
  });
  notify("Files");
  await open();
  notify("Missing", false);
  expect(closeDockWindow).not.toHaveBeenCalled();
  notify("Git");
  expect(git.create).not.toHaveBeenCalled();
  expect(tool(child.document).textContent).toBe("Files");
  act(() => receive("refused", current));
  expect(files.places()).toEqual(["window"]);
  expect(tool(child.document).textContent).toBe("Files");
  notify("Git");
  act(() => receive("closed", current));
  expect(files.places()).toEqual(["window", "hidden"]);
  expect(getSelected()).toBe("Git");
  await open();
  expect(tool(child.document).textContent).toBe("Git");
  notify("Files");
  act(() => receive("closed", current));
  expect(getSelected()).toBe("Files");
  expect(git.places()).toEqual(["window", "hidden"]);
  expect(files.places()).toEqual(["window", "hidden", "panel"]);
  expect(git.create).toHaveBeenCalledOnce();
  expect(files.create).toHaveBeenCalledOnce();
  expect(pin).not.toHaveBeenCalled();
  expect(select).not.toHaveBeenCalled();

  function getSelected() {
    return document.querySelector('[role=tab][aria-selected="true"]')?.textContent;
  }
});

it.each(["null", "throw"])("allows a retry after window.open %s and rejected cancellation", async (failure) => {
  vi.mocked(window.open).mockImplementationOnce(() => {
    if (failure === "throw") throw new Error("unavailable");
    return null;
  });
  vi.mocked(closeDockWindow).mockRejectedValueOnce(new Error("not connected"));
  const original = tool(document);
  await open();
  expect(popup.pending).toBeNull();
  expect(tool(document) === original).toBe(true);
  await open();
  expect(tool(child.document) === original).toBe(true);
});

it("allows retrying close of a refused empty child without revisiting its old workspace", async () => {
  await open();
  const old = current;
  await act(async () => root.render(<Tools workspace="two" />));
  act(() => receive("refused", old));
  expect(refused).toHaveBeenCalledWith(true);
  expect(popup.target).toBeNull();
  expect(tool(document).textContent).toBe("0");
  const retry = Array.from(document.querySelectorAll("button")).find((b) => b.textContent === "Close previous window");
  act(() => present(retry, "retry close").click());
  expect(closeDockWindow).toHaveBeenLastCalledWith(old);
  expect(closeDockWindow).toHaveBeenCalledTimes(2);
  expect(popup.open).toBeNull();
  act(() => receive("closed", old));
  await open();
  expect(popup.target?.workspace).toBe("two");
  expect(current).not.toBe(old);
});

it("waits for the blank DOM after an early ready event", async () => {
  const original = tool(document);
  const body = child.document.body;
  body.remove();
  await open();
  expect(popup.target).toBeNull();
  expect(tool(document) === original).toBe(true);
  child.document.documentElement.append(body);
  act(() => { child.dispatchEvent(new Event("load")); });
  expect(tool(child.document) === original).toBe(true);
});
