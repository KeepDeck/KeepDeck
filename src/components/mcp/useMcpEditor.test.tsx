// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { createMcpLibrary, type McpLibrary, type LibraryMcpServer, type McpStorage } from "../../app/testing";
import { composeMcpServerFile, type McpScope, type McpServerDraft } from "../../domain/mcp";
import { useMcpEditor } from "./useMcpEditor";

const scope: McpScope = { kind: "global" };
const draft = (name: string, url: string): McpServerDraft => ({
  name, body: { transport: "http", url, headers: {} },
});
let library: McpLibrary;
const restart = vi.fn<(scope: McpScope, name: string) => Promise<number>>();
vi.mock("../../app/runtimeContext", () => ({
  useRuntimePart: (part: string) => part === "mcpLibrary" ? library : { restart },
}));
vi.mock("../../app/mcp/useBundledMcp", () => ({ useBundledMcp: () => [] }));
vi.mock("../../ipc/log", () => ({ log: { warn: vi.fn() } }));

let editor: ReturnType<typeof useMcpEditor>;
function Harness() {
  editor = useMcpEditor({ activeProject: null, canClose: true, onClose: vi.fn() });
  return null;
}

let root: Root;
let stored: LibraryMcpServer[];
const fetchRows = vi.fn<McpStorage["fetch"]>();
const open = (name: string) => act(() => editor.navigate({ mode: "edit", scope, name }));

beforeEach(async () => {
  restart.mockReset();
  stored = ["one", "two"].map((name) => ({
    scope, name, content: composeMcpServerFile(draft(name, `https://${name}.test`).body),
  }));
  fetchRows.mockReset().mockImplementation(async () => stored);
  library = createMcpLibrary({
    reserved: [],
    storage: {
      fetch: fetchRows,
      save: async (scope, name, content) => {
        stored = [...stored.filter((row) => row.name !== name), { scope, name, content }];
      },
      rename: async (_, from, to) => {
        stored = stored.map((row) => row.name === from ? { ...row, name: to } : row);
      },
      remove: async (_, name) => {
        stored = stored.filter((row) => row.name !== name);
      },
    },
  });
  root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Harness />));
  open("one");
});

afterEach(() => {
  act(() => root.unmount());
});

function delayDeletionRead() {
  // remove reads the row first. Hold only the notification's list refresh.
  let release = () => {};
  fetchRows.mockResolvedValueOnce(stored).mockImplementationOnce(() => {
    const snapshot = stored;
    return new Promise((resolve) => { release = () => resolve(snapshot); });
  });
  return () => act(async () => release());
}

it("invalidates a restart when an external replacement overtakes the deletion read", async () => {
  let finish = (_: number) => {};
  restart.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  act(() => { void present(editor.restart, "restart").restart(); });
  act(() => editor.onField("name", "editing"));
  act(() => editor.discardChanges());
  await act(async () => library.update(scope, draft("one", "https://updated.test"), null));
  act(() => { void present(editor.restart, "restart").restart(); });
  expect(restart).toHaveBeenCalledTimes(1);
  expect(editor.restart?.state.phase).toBe("running");
  open("two");

  const release = delayDeletionRead();
  await act(async () => library.remove(scope, "one", null));
  await act(async () => library.create(scope, draft("one", "https://replacement.test"), null));
  await release();
  open("one");
  expect(editor.form.url).toBe("https://replacement.test");
  expect(editor.restart?.state.phase).toBe("idle");
  await act(async () => finish(5));
  expect(editor.restart?.state.phase).toBe("idle");
});

async function renameWithFailedReload() {
  // The rename and update both read before writing. Fail the subsequent reload.
  fetchRows.mockImplementationOnce(async () => stored).mockImplementationOnce(async () => stored)
    .mockRejectedValueOnce(new Error("Cannot list"));
  act(() => editor.onField("name", "renamed"));
  await act(async () => editor.submit());
  expect(editor.listTrusted).toBe(false);
  expect(editor.selection).toMatchObject({ mode: "edit", name: "renamed" });
}

it.each(["one", "renamed"])("blocks restarting the open server %s as soon as removal lands", async (name) => {
  if (name === "renamed") await renameWithFailedReload();
  let finish = (_: number) => {};
  restart.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const original = present(editor.restart, "restart");
  act(() => { void original.restart(); });
  const release = delayDeletionRead();
  await act(async () => library.remove(scope, name, null));
  expect(editor.form.name).toBe(name);
  await act(async () => editor.restart?.restart());
  await act(async () => original.restart());
  expect(restart).toHaveBeenCalledTimes(1);
  expect(editor.restart).toBeNull();
  await act(async () => finish(1));
  expect(editor.restart).toBeNull();
  await release();
  expect(editor.selection).toBeNull();
});

it("restarts the saved new name while the list is stale and keeps the guard when it recovers", async () => {
  await renameWithFailedReload();
  let finish = (_: number) => {};
  restart.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  act(() => { void present(editor.restart, "saved server").restart(); });
  expect(restart).toHaveBeenCalledWith(scope, "renamed");
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  expect(editor.listTrusted).toBe(true);
  expect(editor.restart?.state.phase).toBe("running");
  act(() => { void present(editor.restart, "running").restart(); });
  expect(restart).toHaveBeenCalledTimes(1);
  await act(async () => finish(2));
  expect(editor.restart?.state).toEqual({ phase: "done", restarted: 2 });
  act(() => editor.onField("name", "unsaved"));
  stored = stored.filter((row) => row.name !== "renamed");
  await act(async () => { window.dispatchEvent(new Event("focus")); });
  expect(editor.verdicts.vanished).toBe(true);
  expect(editor.restart).toBeNull();
});

it.each(["failed refresh", "save under a new name"])(
  "keeps Restart unavailable for a confirmed removal during a %s",
  async (step) => {
    const original = present(editor.restart, "original server");
    act(() => editor.onField("name", "unsaved"));
    await act(async () => library.remove(scope, "one", null));
    expect(editor.verdicts.vanished).toBe(true);
    expect(editor.restart).toBeNull();

    let recover: () => Promise<void>;
    if (step === "failed refresh") {
      fetchRows.mockRejectedValueOnce(new Error("Cannot list"));
      await act(async () => { window.dispatchEvent(new Event("focus")); });
      expect(editor.listTrusted).toBe(false);
      recover = async () => {
        await act(async () => library.create(scope, draft("one", "https://replacement.test"), null));
      };
    } else {
      let release = () => {};
      fetchRows.mockImplementationOnce(() => new Promise((resolve) => { release = () => resolve(stored); }));
      let save!: Promise<void>;
      await act(async () => { save = editor.submit(); });
      expect(editor.busy).toBe(true);
      recover = async () => {
        await act(async () => { release(); await save; });
      };
    }

    await act(async () => editor.restart?.restart());
    await act(async () => original.restart());
    expect(restart).not.toHaveBeenCalled();
    expect(editor.restart).toBeNull();
    await recover();
    expect(editor.restart?.state.phase).toBe("idle");
    restart.mockResolvedValueOnce(1);
    await act(async () => present(editor.restart, "saved server").restart());
    expect(restart).toHaveBeenCalledWith(scope, step === "failed refresh" ? "one" : "unsaved");
  },
);
