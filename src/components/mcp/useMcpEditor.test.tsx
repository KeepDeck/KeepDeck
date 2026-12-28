// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import { createMcpLibrary, type McpLibrary, type LibraryMcpServer, type McpStorage } from "../../app/mcpLibrary";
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
  editor = useMcpEditor({ activeWs: null, canClose: true, onClose: vi.fn() });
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

  // remove reads the row first. Hold only the notification's list refresh.
  let release = () => {};
  fetchRows.mockResolvedValueOnce(stored).mockImplementationOnce(() => {
    const snapshot = stored;
    return new Promise((resolve) => { release = () => resolve(snapshot); });
  });
  await act(async () => library.remove(scope, "one", null));
  await act(async () => library.create(scope, draft("one", "https://replacement.test"), null));
  await act(async () => release());
  open("one");
  expect(editor.form.url).toBe("https://replacement.test");
  expect(editor.restart?.state.phase).toBe("idle");
  await act(async () => finish(5));
  expect(editor.restart?.state.phase).toBe("idle");
});
