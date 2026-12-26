// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { createContributionRegistries } from "../plugins/registries/contributions";
import { createPluginViews } from "./pluginViews";
import { DockRegion } from "../components/dock/DockRegion";
import { DockPanel } from "../components/dock/DockPanel";
import { useDockWindow } from "./useDockWindow";
import { closeDockWindow, dockWindowId, focusDockPreview } from "../ipc/dockWindow";

vi.mock("./runtimeContext", async () =>
  (await import("./runtimeContext.test-support")).runtimePartsModule({
    windowPointer: {
      pointerInWindow: async () => true,
      pointerOnWindow: async () => null,
    },
  }),
);

let closed: (id: string) => void;
vi.mock("../ipc/dockWindow", () => ({
  onDockWindowClosed: async (receive: typeof closed) => {
    closed = receive;
    return () => {};
  },
  dockWindowId: vi.fn(),
  focusDockPreview: vi.fn(async () => true),
  closeDockWindow: vi.fn(async () => {}),
}));

function Tool() {
  const [count, set] = useState(0);
  return <button data-tool onClick={() => set(count + 1)}>{count}</button>;
}

function Tools({ workspace, preview = false }: { workspace?: string; preview?: boolean }) {
  const popup = useDockWindow(workspace, preview);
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
beforeEach(async () => {
  document.body.innerHTML = "<main></main>";
  child = present(window.open("about:blank", "_blank", "popup=yes"), "popup");
  vi.spyOn(window, "open").mockReturnValue(child);
  vi.mocked(dockWindowId).mockResolvedValue("current");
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
  act(() => closed("previous"));
  expect(tool(child.document).textContent).toBe("2");
  act(() => present(child.document.querySelector<HTMLButtonElement>(".dock__actions button"), "Panel").click());
  expect(tool(document).textContent).toBe("2");
  expect(closeDockWindow).toHaveBeenCalledWith("current");
});

it("recovers the tool when the native close button wins the race with the label", async () => {
  vi.mocked(dockWindowId).mockImplementationOnce(async () => {
    closed("current");
    return "current";
  });
  const original = tool(document);
  await open();
  expect(tool(document) === original).toBe(true);
  expect(child.document.querySelector("[data-tool]")).toBeNull();
});

it("returns the tool on native close and closes the popup on workspace change", async () => {
  await open();
  act(() => closed("current"));
  expect(tool(document).textContent).toBe("0");
  expect(closeDockWindow).not.toHaveBeenCalled();
  vi.mocked(dockWindowId).mockResolvedValueOnce("next");
  await open();
  await act(async () => root.render(<Tools workspace="two" />));
  expect(closeDockWindow).toHaveBeenCalledWith("next");
  expect(tool(document).textContent).toBe("0");
});

const previewFile = () => act(async () => {
  present(child.document.querySelector<HTMLButtonElement>("[data-preview]"), "open preview").click();
});

it("brings resident file previews forward and returns to the originating window", async () => {
  await open();
  await previewFile();
  await act(async () => root.render(<Tools workspace="one" preview />));
  expect(focusDockPreview).toHaveBeenLastCalledWith("current", true);
  // Another file while the preview is still open.
  await previewFile();
  expect(focusDockPreview).toHaveBeenCalledTimes(2);
  expect(focusDockPreview).toHaveBeenLastCalledWith("current", true);
  await act(async () => root.render(<Tools workspace="one" />));
  expect(focusDockPreview).toHaveBeenLastCalledWith("current", false);
  await act(async () => root.render(<Tools />));
  expect(closeDockWindow).toHaveBeenCalledWith("current");
});

it("leaves focus with the main window for previews opened there", async () => {
  vi.mocked(focusDockPreview).mockResolvedValueOnce(false);
  await open();
  await previewFile();
  await act(async () => root.render(<Tools workspace="one" preview />));
  await act(async () => root.render(<Tools workspace="one" />));
  expect(focusDockPreview).toHaveBeenCalledTimes(1);
});

it("never delivers the previous window to a closed dock in the next workspace", async () => {
  const { views } = createContributionRegistries();
  const update = vi.fn();
  const create = vi.fn(() => ({ Component: Tool, update, dispose: vi.fn() }));
  views.add("p", { id: "files", label: "Files", detachable: true, create });
  const owner = createPluginViews(views, () => true, vi.fn());
  const display = vi.fn();
  function Region({ instance }: { instance: string }) {
    const popup = useDockWindow(instance, false);
    return (
      <DockRegion
        key={instance}
        tabs={{
          owner, contributions: views.list(), crashes: [], instance, selectedPaneId: null,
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
  expect(closeDockWindow).toHaveBeenCalledWith("current");
});
