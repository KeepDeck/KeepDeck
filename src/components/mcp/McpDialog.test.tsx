// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { mcpLogin } from "../../ipc/mcpLogin";
import type { McpLibraryRow } from "../../app/mcpLibrary";
import type { McpEditorState } from "../../app/useMcpLibrary";
import type { BundledMcpDescription } from "../../app/mcp";
import { sameMcpRef, type McpScope, type McpServerDraft } from "../../domain/mcp";
import { McpDialog } from "./McpDialog";
import { bundledMcpStateText, mcpRestartText } from "../../presentation/mcpWords";
import { button, buttonByTitle, confirmButton, input, row, textarea, type } from "../library/libraryDom.test-support";
import { present } from "@keepdeck/plugin-api/testing";

// The placeholder names the agents the catalog says take MCP servers; its
// words are agentReachView's to test, and these run without a runtime.
vi.mock("../../app/useAgents", () => ({ useAgents: () => ({ agents: [], loading: false }) }));

/** A row as the library would list it after the write landed. */
const landed = (scope: McpScope, draft: McpServerDraft): McpLibraryRow => ({
  scope,
  name: draft.name,
  verdict: { kind: "ok", body: draft.body },
});

// ANNOTATED, like the skills dialog's double: an added field on the state
// must fail to compile HERE rather than reach the component as undefined.
const lib = vi.hoisted(
  () =>
    ({
      servers: [] as McpLibraryRow[] | null,
      error: null as string | null,
      listTrusted: true as boolean,
      clearError: vi.fn(),
      // The writes LAND IN THE LIST, the way the real hook's re-read makes them.
      save: vi.fn(async (scope: McpScope, draft: McpServerDraft, mode: "create" | "update") => {
        lib.servers =
          mode === "create"
            ? [...(lib.servers ?? []), landed(scope, draft)]
            : (lib.servers ?? []).map((s) =>
                sameMcpRef(s, { scope, name: draft.name }) ? landed(scope, draft) : s,
              );
        return true;
      }),
      rename: vi.fn(async (scope: McpScope, from: string, to: string) => {
        lib.servers = (lib.servers ?? []).map((s) =>
          sameMcpRef(s, { scope, name: from }) ? { ...s, name: to } : s,
        );
        return true;
      }),
      remove: vi.fn(async (scope: McpScope, name: string) => {
        lib.servers = (lib.servers ?? []).filter((s) => !sameMcpRef(s, { scope, name }));
        return true;
      }),
    }) satisfies McpEditorState,
);
vi.mock("../../app/useMcpLibrary", () => ({ useMcpLibrary: () => lib }));

/** The bundled tier as the service describes it — up, handed to each pane. */
const tierState = vi.hoisted(() => ({
  current: [{ name: "keepdeck", state: "perPane" }] as BundledMcpDescription[],
}));
vi.mock("../../app/mcp/useBundledMcp", () => ({ useBundledMcp: () => tierState.current }));

const server = (name: string, scope: McpScope = { kind: "global" }): McpLibraryRow => ({
  scope,
  name,
  verdict: {
    kind: "ok",
    body: { transport: "stdio", command: "npx", args: ["-y", name], env: { TOKEN: "t" } },
  },
});

let root: Root;
let host: HTMLDivElement;
const onClose = vi.fn();

const render = (activeProject: { id: string; name: string } | null = { id: "ws-1", name: "KeepDeck" }) =>
  act(() => root.render(createElement(McpDialog, { activeProject, onClose })));

const click = async (label: string) => act(async () => present(button(label), label).click());
const saveByKeyboard = () => act(async () => {
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "s", code: "KeyS", metaKey: true }));
});

function delayNextSave() {
  let finish = () => {};
  lib.save.mockImplementationOnce((scope, draft) => new Promise<boolean>((resolve) => {
    finish = () => {
      lib.servers = [landed(scope, draft)];
      resolve(true);
    };
  }));
  return () => act(async () => finish());
}

beforeEach(() => {
  lib.servers = [];
  lib.error = null;
  lib.listTrusted = true;
  mcp.restart.mockReset();
  mcp.login.run.mockReset();
  mcp.login.status.mockReset();
  mcp.login.discard.mockClear();
  lib.save.mockClear();
  lib.remove.mockClear();
  onClose.mockClear();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const mcp = vi.hoisted(() => ({
  login: {
    run: vi.fn<typeof mcpLogin.run>(),
    cancel: vi.fn<typeof mcpLogin.cancel>().mockResolvedValue(undefined),
    discard: vi.fn<typeof mcpLogin.discard>().mockResolvedValue(undefined),
    status: vi.fn<typeof mcpLogin.status>(),
  },
  restart: vi.fn<(scope: McpScope, name: string) => Promise<number>>() }));
const library = { subscribe: () => () => {} };
vi.mock("../../app/runtimeContext", () => ({
  useRuntimePart: (part: string) => part === "mcpLibrary" ? library : mcp,
}));

describe("McpDialog", () => {
  it("restarts the saved server it shows and says what came of it, for that server alone", async () => {
    const mine: McpScope = { kind: "project", projectId: "ws-1" };
    lib.servers = [server("github"), server("fs", mine)];
    render();
    act(() => present(row("fs"), "row fs").click());
    const outcome = () => document.querySelector(".library__outcome")?.textContent;
    let land = (_: number) => {};
    mcp.restart.mockImplementationOnce(() => new Promise((resolve) => { land = resolve; }));
    act(() => present(button("Restart"), "Restart").click());
    expect(mcp.restart).toHaveBeenLastCalledWith(mine, "fs");
    expect(outcome()).toBe(mcpRestartText({ phase: "running" }));
    expect(button("Restart")?.disabled).toBe(true);
    await act(async () => land(1));
    expect(outcome()).toBe(mcpRestartText({ phase: "done", restarted: 1 }));

    mcp.restart.mockRejectedValueOnce("Cannot launch MCP server");
    await act(async () => present(button("Restart"), "Restart").click());
    expect(outcome()).toContain("Cannot launch MCP server");

    act(() => present(row("github"), "row github").click());
    expect(outcome()).toBe("");
    act(() => present(row("keepdeck"), "row keepdeck").click());
    expect(button("Restart")).toBeUndefined();
    act(() => present(buttonByTitle("New global server"), "new").click());
    expect(button("Restart")).toBeUndefined();
  });

  it.each(["success", "failure"])("keeps a restart and its %s across discarded edits", async (result) => {
    lib.servers = [server("fs")];
    render();
    act(() => present(row("fs"), "server").click());
    type(input("mcp-name"), "renamed");
    let finish = () => {};
    mcp.restart.mockImplementationOnce(() => new Promise((resolve, reject) => {
      finish = () => result === "success" ? resolve(2) : reject(new Error("Cannot restart"));
    }));
    act(() => {
      const restart = present(button("Restart"), "restart");
      restart.click();
      restart.click();
    });
    expect(mcp.restart).toHaveBeenCalledWith({ kind: "global" }, "fs");
    await click("Discard changes");
    expect(input("mcp-name").value).toBe("fs");
    expect(present(button("Restart"), "restart").disabled).toBe(true);
    await click("Restart");
    expect(mcp.restart).toHaveBeenCalledTimes(1);
    await act(async () => finish());
    const outcome = mcpRestartText(result === "success"
      ? { phase: "done", restarted: 2 }
      : { phase: "failed", reason: "Cannot restart" });
    expect(document.querySelector(".library__outcome")?.textContent).toBe(outcome);
    expect(present(button("Restart"), "restart").disabled).toBe(false);
    act(() => input("mcp-share-connection").click());
    await click("Discard changes");
    expect(document.querySelector(".library__outcome")?.textContent).toBe(outcome);
  });

  it("keeps late restart results separate for servers with the same name in different scopes", async () => {
    lib.servers = [server("fs"), server("fs", { kind: "project", projectId: "ws-1" })];
    render();
    const [global, project] = document.querySelectorAll<HTMLButtonElement>(".library__item");
    act(() => present(global, "global").click());
    let finish = (_: number) => {};
    mcp.restart.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    await click("Restart");
    act(() => present(project, "project").click());
    expect(document.querySelector(".library__outcome")?.textContent).toBe("");
    mcp.restart.mockResolvedValueOnce(1);
    await click("Restart");
    expect(mcp.restart).toHaveBeenLastCalledWith({ kind: "project", projectId: "ws-1" }, "fs");
    await act(async () => finish(3));
    expect(document.querySelector(".library__outcome")?.textContent).toBe(mcpRestartText({ phase: "done", restarted: 1 }));
  });

  it.each(["finished", "pending"])("forgets a deleted server's %s restart if its name is reused", async (phase) => {
    lib.servers = [server("fs")];
    render();
    act(() => present(row("fs"), "server").click());
    let fail = () => {};
    if (phase === "finished") mcp.restart.mockResolvedValueOnce(1);
    else mcp.restart.mockImplementationOnce(() => new Promise((_, reject) => {
      fail = () => reject(new Error("Deleted server"));
    }));
    await click("Restart");
    await click("Delete");
    await act(async () => present(confirmButton("Delete"), "confirm delete").click());
    act(() => present(buttonByTitle("New global server"), "new").click());
    type(input("mcp-name"), "fs");
    type(input("mcp-command"), "replacement");
    await click("Create");
    const outcome = () => document.querySelector(".library__outcome")?.textContent;
    expect(outcome()).toBe("");
    expect(present(button("Restart"), "restart").disabled).toBe(false);
    let finish = (_: number) => {};
    mcp.restart.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    await click("Restart");
    await act(async () => fail());
    expect(outcome()).toBe(mcpRestartText({ phase: "running" }));
    expect(present(button("Restart"), "restart").disabled).toBe(true);
    await act(async () => finish(2));
    expect(outcome()).toBe(mcpRestartText({ phase: "done", restarted: 2 }));
  });

  it("lists Global, the project and the Bundled tier, the tier without + New", () => {
    lib.servers = [server("github"), server("fs", { kind: "project", projectId: "ws-1" })];
    render();
    const labels = Array.from(document.querySelectorAll(".library__group-label")).map(
      (el) => el.textContent,
    );
    expect(labels).toEqual(["Global", "KeepDeck", "Bundled"]);
    expect(row("github")).toBeDefined();
    expect(row("fs")).toBeDefined();
    expect(row("keepdeck")).toBeDefined();
    expect(buttonByTitle("New global server")).not.toBeNull();
    expect(buttonByTitle("New project server")).not.toBeNull();
    expect(document.querySelectorAll(".library__new")).toHaveLength(2);
  });

  it("opens the deck's own server read-only, as handed to each pane rather than one command", () => {
    // Every pane's invocation names its own pane, and one run by hand is
    // refused: the panel says how the server is given out instead.
    render();
    act(() => present(row("keepdeck"), "row \"keepdeck\"").click());
    expect(input("mcp-command").value).toBe("");
    expect(input("mcp-command").readOnly).toBe(true);
    expect(button("Save")).toBeUndefined();
    expect(button("Delete")).toBeUndefined();
    expect(document.body.textContent).toContain("Ships with KeepDeck");
    expect(document.body.textContent).toContain(bundledMcpStateText("perPane"));
    // Nothing that names the pane's secret is typed into: no environment
    // block is offered for a read-only row.
    expect(document.querySelector("#mcp-env")).toBeNull();
    expect(document.querySelector("#mcp-share-connection")).toBeNull();
  });

  it.each<McpScope>([{ kind: "global" }, { kind: "project", projectId: "ws-1" }])(
    "keeps sharing independent of transport and the $kind scope",
    async (scope) => {
      const body: McpServerDraft["body"] = { transport: "stdio", command: "local", args: [], env: {} };
      lib.servers = [landed(scope, { name: "demo", body })];
      render();
      act(() => present(row("demo"), "demo").click());
      const toggle = () => input("mcp-share-connection");
      expect(toggle().checked).toBe(false);
      expect(toggle().closest("label")?.textContent).toContain("Share connection");
      act(() => toggle().click());
      await act(async () => present(button("Save"), "save sharing").click());
      expect(lib.save).toHaveBeenLastCalledWith(
        scope, { name: "demo", body: { ...body, shareConnection: true } }, "update",
      );
      act(() => present(row("keepdeck"), "bundled server").click());
      act(() => present(row("demo"), "demo").click());
      expect(toggle().checked).toBe(true);
      act(() => present(button("Remote endpoint"), "remote transport").click());
      expect(toggle().checked).toBe(true);
      act(() => toggle().click());
      type(input("mcp-url"), "https://example.test");
      await act(async () => present(button("Save"), "clear sharing").click());
      expect(lib.save).toHaveBeenLastCalledWith(
        scope, { name: "demo", body: { transport: "http", url: "https://example.test", headers: {} } }, "update",
      );
    },
  );

  it("creates a local server from the typed lines, through the library", async () => {
    render();
    act(() => present(buttonByTitle("New global server"), "buttonByTitle \"New global server\"").click());
    type(input("mcp-name"), "github");
    type(input("mcp-command"), "npx");
    type(textarea("mcp-args"), "-y\n@modelcontextprotocol/server-github");
    act(() => present(button("Show environment variables"), "environment").click());
    type(textarea("mcp-env"), "GITHUB_PERSONAL_ACCESS_TOKEN=ghp_x");
    expect(present(button("Create"), "button \"Create\"").disabled).toBe(false);
    await act(async () => present(button("Create"), "button \"Create\"").click());

    expect(lib.save).toHaveBeenCalledWith(
      { kind: "global" },
      {
        name: "github",
        body: {
          transport: "stdio",
          command: "npx",
          args: ["-y", "@modelcontextprotocol/server-github"],
          env: { GITHUB_PERSONAL_ACCESS_TOKEN: "ghp_x" },
          shareConnection: true,
        },
      },
      "create",
    );
    // Landed: the row is listed and the editor is anchored on it.
    expect(row("github")).toBeDefined();
    expect(document.querySelector(".library__editor-title")?.textContent).toBe("github");
  });

  it("creates a remote server once the transport is switched", async () => {
    render();
    act(() => present(buttonByTitle("New project server"), "buttonByTitle \"New project server\"").click());
    type(input("mcp-name"), "gh-remote");
    act(() => present(button("Remote endpoint"), "button \"Remote endpoint\"").click());
    expect(present(button("Create"), "button \"Create\"").disabled).toBe(true); // no url yet
    type(input("mcp-url"), "https://api.githubcopilot.com/mcp/");
    expect(document.querySelector("#mcp-token")).toBeNull();
    act(() => present(button("Bearer token"), "authentication").click());
    act(() => present(button("HTTP headers"), "headers").click());
    type(textarea("mcp-headers"), "X-Org: keepdeck");
    act(() => present(button("Done"), "headers").click());
    type(input("mcp-token"), "ghp_y");
    await act(async () => present(button("Create"), "button \"Create\"").click());

    expect(lib.save).toHaveBeenCalledWith(
      { kind: "project", projectId: "ws-1" },
      {
        name: "gh-remote",
        body: {
          transport: "http",
          url: "https://api.githubcopilot.com/mcp/",
          headers: { "X-Org": "keepdeck" },
          bearerToken: "ghp_y",
          shareConnection: true,
        },
      },
      "create",
    );
  });

  it("includes HTTP header edits when saving with the keyboard", async () => {
    render();
    act(() => present(buttonByTitle("New project server"), "buttonByTitle \"New project server\"").click());
    type(input("mcp-name"), "gh-remote");
    act(() => present(button("Remote endpoint"), "button \"Remote endpoint\"").click());
    expect(present(button("Create"), "button \"Create\"").disabled).toBe(true); // no url yet
    type(input("mcp-url"), "https://api.githubcopilot.com/mcp/");
    expect(document.querySelector("#mcp-token")).toBeNull();
    act(() => present(button("HTTP headers"), "headers").click());
    type(textarea("mcp-headers"), "X-Org: test");
    await saveByKeyboard();
    expect(lib.save.mock.calls[0]?.[1].body).toMatchObject({ headers: { "X-Org": "test" } });
    await click("Cancel");
    expect(textarea("mcp-headers").value).toBe("X-Org: test");
    expect(button("Discard changes")).toBeUndefined();
  });

  it("restores Custom headers on Cancel when the first header was saved during typing", async () => {
    lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
      transport: "http", url: "https://example.test", headers: {},
    } })];
    render();
    act(() => present(row("remote"), "server").click());
    expect(button("None")?.getAttribute("aria-checked")).toBe("true");
    act(() => input("mcp-share-connection").click());
    await click("HTTP headers");
    const finish = delayNextSave();
    type(textarea("mcp-headers"), "Org: saved");
    await saveByKeyboard();
    type(textarea("mcp-headers"), "Org: later");
    await finish();
    expect(textarea("mcp-headers").value).toBe("Org: later");
    await click("Cancel");
    expect(button("Discard changes")).toBeUndefined();
    expect(button("Custom headers")?.getAttribute("aria-checked")).toBe("true");
    expect(textarea("mcp-headers").value).toBe("Org: saved");
    expect(input("mcp-share-connection").checked).toBe(true);
    expect(present(button("Save"), "save").disabled).toBe(true);
    await saveByKeyboard();
    expect(lib.save).toHaveBeenCalledTimes(1);
  });

  it("keeps edits typed during a keyboard save and cancels back to the last saved headers", async () => {
    lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
      transport: "http", url: "https://example.test", headers: { Org: "old" }, bearerToken: "secret",
    } })];
    render();
    act(() => present(row("remote"), "server").click());
    await click("HTTP headers · Set");
    type(textarea("mcp-headers"), "Org: first");
    await saveByKeyboard();
    const finish = delayNextSave();
    type(textarea("mcp-headers"), "Org: second");
    await saveByKeyboard();
    type(textarea("mcp-headers"), "Org: third");
    await finish();
    expect(lib.save.mock.lastCall?.[1].body).toMatchObject({ headers: { Org: "second" } });
    expect(textarea("mcp-headers").value).toBe("Org: third");
    expect(document.body.textContent).not.toContain("Headers saved");
    await click("Cancel");
    await click("HTTP headers · Set");
    expect(textarea("mcp-headers").value).toBe("Org: second");
  });

  it("keeps invalid or failed header edits visible without moving the cancel point", async () => {
    lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
      transport: "http", url: "https://example.test", headers: { Org: "old" }, bearerToken: "secret",
    } })];
    render();
    act(() => present(row("remote"), "server").click());
    await click("HTTP headers · Set");
    type(textarea("mcp-headers"), "Org: saved");
    await saveByKeyboard();
    expect(document.body.textContent).toContain("Headers saved");
    type(textarea("mcp-headers"), "invalid");
    await saveByKeyboard();
    expect(lib.save).toHaveBeenCalledTimes(1);
    expect(textarea("mcp-headers").value).toBe("invalid");
    expect(document.body.textContent).not.toContain("Headers saved");
    lib.save.mockImplementationOnce(async () => {
      lib.error = "Unable to write server";
      return false;
    });
    type(textarea("mcp-headers"), "Org: retry");
    await saveByKeyboard();
    expect(textarea("mcp-headers").value).toBe("Org: retry");
    expect(document.body.textContent).toContain("Unable to write server");
    expect(document.body.textContent).not.toContain("Headers saved");
    await click("Cancel");
    await click("HTTP headers · Set");
    expect(textarea("mcp-headers").value).toBe("Org: saved");
  });

  it("keeps existing credentials visible and discards cancelled header edits", () => {
    const body = { transport: "http" as const, url: "https://example.test", headers: { Org: "x" }, bearerToken: "secret" };
    lib.servers = [landed({ kind: "global" }, { name: "original", body })];
    render();
    act(() => present(row("original"), "server").click());
    expect(input("mcp-token").value).toBe("secret");
    act(() => present(button("HTTP headers · Set"), "headers").click());
    type(textarea("mcp-headers"), "Org: changed");
    act(() => present(button("Cancel"), "cancel").click());
    expect(present(button("Save"), "save").disabled).toBe(true);
    act(() => present(button("Custom headers"), "custom").click());
    expect(textarea("mcp-headers").value).toBe("Org: x");
    expect(document.body.textContent).toContain("remove the bearer token");
    act(() => present(button("Bearer token"), "token").click());
    expect(input("mcp-token").value).toBe("secret");
  });

  it("does not save an Authorization header under None", () => {
    lib.servers = [landed({ kind: "global" }, { name: "original", body: {
      transport: "http", url: "https://example.test", headers: { AUTHORIZATION: "Basic sample" },
    } })];
    render();
    act(() => present(row("original"), "server").click());
    act(() => present(button("None"), "none").click());
    expect(present(button("Save"), "save").disabled).toBe(true);
    expect(document.body.textContent).toContain("Remove Authorization");
  });

  it("reviews a large permission set, narrows it and saves only after returning from the browser", async () => {
    const available = Array.from({ length: 100 }, (_, i) => `files:${i}`);
    const account = { kind: "account" as const, id: "reference", granted: ["files:73"], extra: [], expired: false };
    mcp.login.run.mockResolvedValueOnce({ kind: "review", available, required: [], requested: available })
      .mockResolvedValueOnce(account);
    mcp.login.status.mockResolvedValue(account);
    render();
    act(() => present(buttonByTitle("New project server"), "project").click());
    await click("Remote endpoint");
    type(input("mcp-url"), "https://example.test/mcp");
    act(() => input("mcp-url").blur());
    expect(input("mcp-name").value).toBe("example");
    type(input("mcp-name"), "files");
    await click("Browser sign-in");
    expect(mcp.login.run).not.toHaveBeenCalled();
    await click("Sign in…");
    expect(document.body.textContent).toContain("Request all 100");
    await click("Limit access");
    type(present(document.querySelector<HTMLInputElement>('[aria-label="Find permission"]'), "search"), "files:73");
    expect(document.querySelectorAll(".mcp-scopes__list button")).toHaveLength(1);
    act(() => present(document.querySelector<HTMLButtonElement>('[aria-label="Add files:73"]'), "add").click());
    await click("Done");
    await click("HTTP headers");
    type(textarea("mcp-headers"), "X-Test: discard");
    await click("Cancel");
    await click("Sign in…");
    expect(mcp.login.run.mock.calls[1]?.[0]).toMatchObject({ project: "ws-1", selection: ["files:73"], confirmed: null });
    expect(lib.save).not.toHaveBeenCalled();
    await click("Create");
    expect(lib.save.mock.calls[0]?.[1].body).toStrictEqual({
      transport: "http", url: "https://example.test/mcp", headers: {}, shareConnection: true, oauth: "reference",
    });
    await click("1 permission");
    expect(document.querySelector(".mcp-scopes__list")?.textContent).toBe("files:73");
    expect(mcp.login.run).toHaveBeenCalledTimes(2);
    await click("Back");
    mcp.login.status.mockResolvedValue({ ...account, extra: ["files:write"] });
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    mcp.login.run.mockResolvedValueOnce({ kind: "review", available, required: ["files:73", "files:write"], requested: ["files:73", "files:write"] });
    await click("Review access");
    expect(mcp.login.run.mock.lastCall?.[0]).toMatchObject({ selection: null, confirmed: null, previous: "reference" });
    type(input("mcp-url"), "https://different.test");
    expect(present(button("Save"), "save").disabled).toBe(true);
    expect(button("Sign in…")).toBeDefined();
  });

  it("discards a staged login and the edited endpoint without changing the saved account", async () => {
    lib.servers = [landed({ kind: "global" }, { name: "original", body: {
      transport: "http", url: "https://example.test", headers: {}, oauth: "original-id",
    } })];
    const account = { kind: "account" as const, granted: ["read"], extra: [], expired: false };
    mcp.login.status.mockImplementation(async (_, __, id) => ({ ...account, id }));
    mcp.login.run.mockResolvedValueOnce({ ...account, id: "replacement-id" });
    render();
    await act(async () => present(row("original"), "server").click());
    type(input("mcp-name"), "renamed");
    await click("Sign out");
    await click("Undo");
    expect(input("mcp-name").value).toBe("renamed");
    expect(button("Sign out")).toBeDefined();
    type(input("mcp-url"), "https://replacement.test");
    await click("Sign in…");
    await click("Discard changes");
    expect(mcp.login.discard).toHaveBeenCalledWith("replacement-id");
    expect(input("mcp-url").value).toBe("https://example.test");
    expect(input("mcp-name").value).toBe("original");
    expect(mcp.login.status).toHaveBeenLastCalledWith(null, "https://example.test", "original-id");
    expect(present(button("Save"), "save").disabled).toBe(true);
    expect(lib.save).not.toHaveBeenCalled();
  });

  it.each(["Undo", "Save"])("keeps the staged account tied to its URL until sign-out ends with %s", async (action) => {
    lib.servers = [landed({ kind: "global" }, { name: "original", body: {
      transport: "http", url: "https://example.test", headers: {}, oauth: "original-id",
    } })];
    const account = { kind: "account" as const, granted: ["read"], extra: [], expired: false };
    mcp.login.status.mockImplementation(async (_, __, id) => ({ ...account, id }));
    mcp.login.run.mockResolvedValueOnce({ ...account, id: "replacement-id" });
    render();
    await act(async () => present(row("original"), "server").click());
    type(input("mcp-url"), "https://replacement.test");
    await click("Sign in…");
    await click("Sign out");
    act(() => input("mcp-share-connection").click());
    expect(mcp.login.discard).not.toHaveBeenCalled();
    await click(action);
    if (action === "Save") {
      expect(mcp.login.discard).toHaveBeenCalledWith("replacement-id");
      expect(lib.save.mock.calls[0]?.[1].body).toMatchObject({
        url: "https://replacement.test", oauth: "signed-out", shareConnection: true,
      });
      return;
    }
    expect(mcp.login.status).toHaveBeenLastCalledWith(null, "https://replacement.test", "replacement-id");
    expect(mcp.login.discard).not.toHaveBeenCalled();
    await click("Save");
    expect(lib.save.mock.calls[0]?.[1].body).toMatchObject({
      url: "https://replacement.test", oauth: "replacement-id", shareConnection: true,
    });
    expect(mcp.login.discard).not.toHaveBeenCalled();
  });

  it("uses the last saved account even when newer input survives the save", async () => {
    lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
      transport: "http", url: "https://example.test", headers: {}, oauth: "original-id",
    } })];
    const account = { kind: "account" as const, granted: ["read"], extra: [], expired: false };
    mcp.login.status.mockImplementation(async (_, __, id) => ({ ...account, id }));
    mcp.login.run.mockResolvedValueOnce({ ...account, id: "replacement-id" });
    render();
    await act(async () => present(row("remote"), "server").click());
    type(input("mcp-url"), "https://replacement.test");
    await click("Sign in…");
    const hint = "Save this server, then relaunch";
    expect(document.body.textContent).toContain(hint);
    lib.save.mockResolvedValueOnce(false);
    await saveByKeyboard();
    expect(document.body.textContent).toContain(hint);
    const finish = delayNextSave();
    await saveByKeyboard();
    type(input("mcp-name"), "later");
    await finish();
    expect(input("mcp-name").value).toBe("later");
    expect(button("Discard changes")).toBeDefined();
    expect(document.body.textContent).not.toContain(hint);
    type(input("mcp-name"), "remote");
    expect(button("Discard changes")).toBeUndefined();
    await click("Sign out");
    await click("Undo");
    expect(mcp.login.status).toHaveBeenLastCalledWith(null, "https://replacement.test", "replacement-id");
    expect(present(button("Save"), "save").disabled).toBe(true);
    type(input("mcp-url"), "https://next.test");
    mcp.login.run.mockResolvedValueOnce({ ...account, id: "next-id" });
    await click("Sign in…");
    expect(mcp.login.run.mock.lastCall?.[0].previous).toBe("replacement-id");
    expect(document.body.textContent).toContain(hint);
    await click("Discard changes");
    expect(mcp.login.discard).toHaveBeenCalledWith("next-id");
    expect(mcp.login.discard).not.toHaveBeenCalledWith("replacement-id");
  });

  it("guards permission-only edits until sign-in or an explicit discard", async () => {
    lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
      transport: "http", url: "https://example.test", headers: {}, oauth: "signed-out",
    } })];
    const scopes = ["read", "write"];
    mcp.login.run.mockResolvedValue({ kind: "review", available: scopes, required: ["read"], requested: scopes });
    render();
    const chooseRead = async () => {
      await click("Permissions");
      act(() => present(document.querySelector<HTMLButtonElement>('[aria-label="Remove write"]'), "remove").click());
      await click("Done");
    };
    act(() => present(row("remote"), "server").click());
    await chooseRead();
    act(() => present(row("remote"), "server").click());
    expect(button("1 permission requested")).toBeDefined();
    expect(present(button("Save"), "save").disabled).toBe(true);
    act(() => present(buttonByTitle("New global server"), "new").click());
    await click("Keep editing");
    await click("Discard changes");
    expect(button("Discard changes")).toBeUndefined();
    await chooseRead();
    act(() => present(buttonByTitle("New global server"), "new").click());
    await click("Discard");
    expect(input("mcp-name").value).toBe("");
    act(() => present(row("remote"), "server").click());
    await chooseRead();
    mcp.login.run.mockImplementationOnce(() => new Promise(() => {}));
    await click("Sign in…");
    await click("Cancel");
    expect(button("1 permission requested")).toBeDefined();
    const account = { kind: "account" as const, id: "read-only", granted: ["read"], extra: [], expired: false };
    mcp.login.run.mockResolvedValueOnce(account);
    mcp.login.status.mockResolvedValue(account);
    await click("Sign in…");
    expect(mcp.login.run.mock.lastCall?.[0]).toMatchObject({ inspect: false, selection: ["read"] });
    expect(lib.save).not.toHaveBeenCalled();
    await click("Save");
    expect(lib.save.mock.calls[0]?.[1].body).toMatchObject({ oauth: "read-only" });
    expect(button("Discard changes")).toBeUndefined();
  });

  it.each(["Show permissions", "2 permissions requested"])(
    "releases the additional permission selection after opening %s and cancelling review",
    async (link) => {
      lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
        transport: "http", url: "https://example.test", headers: {}, oauth: "original-id",
      } })];
      mcp.login.status.mockResolvedValue({
        kind: "account", id: "original-id", granted: ["read"], extra: ["write"], expired: false,
      });
      const required = ["read", "write"];
      mcp.login.run.mockResolvedValue({
        kind: "review", available: [...required, "list"], required, requested: required,
      });
      render();
      await act(async () => present(row("remote"), "server").click());
      await click("Review access");
      await click(link);
      if (link === "2 permissions requested") {
        act(() => present(document.querySelector<HTMLButtonElement>('[aria-label="Add list"]'), "add").click());
      }
      await click("Done");
      await click("Cancel");
      expect(button("1 permission")).toBeDefined();
      expect(button("Discard changes")).toBeUndefined();
      act(() => input("mcp-share-connection").click());
      expect(present(button("Save"), "save").disabled).toBe(false);
      if (link === "Show permissions") await saveByKeyboard();
      else await click("Save");
      expect(lib.save.mock.calls[0]?.[1].body).toMatchObject({ oauth: "original-id", shareConnection: true });
      await click("Review access");
      expect(mcp.login.run.mock.lastCall?.[0]).toMatchObject({ selection: null, confirmed: null });
    },
  );

  it.each(["before", "after"])("drops cancelled extra permissions if sign-in expires %s Done", async (when) => {
    lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
      transport: "http", url: "https://example.test", headers: {}, oauth: "original-id",
    } })];
    const account = { kind: "account" as const, id: "original-id", granted: ["read"], extra: ["write"], expired: false };
    const required = ["read", "write"];
    mcp.login.status.mockResolvedValue(account);
    mcp.login.run.mockResolvedValueOnce({ kind: "review", available: required, required, requested: required });
    render();
    await act(async () => present(row("remote"), "server").click());
    act(() => input("mcp-share-connection").click());
    await click("Review access");
    await click("Show permissions");
    if (when === "after") await click("Done");
    mcp.login.status.mockResolvedValue({ ...account, expired: true, extra: [] });
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    if (when === "before") await click("Done");
    expect(button("Show permissions")).toBeDefined();
    await click("Cancel");
    expect(present(button("Save"), "save").disabled).toBe(false);
    expect(button("2 permissions requested")).toBeUndefined();
    mcp.login.run.mockResolvedValueOnce({
      kind: "review", available: ["profile"], required: ["profile"], requested: ["profile"],
    });
    await click("Permissions");
    expect(mcp.login.run.mock.lastCall?.[0]).toMatchObject({ inspect: true, selection: null, confirmed: null });
    expect(document.querySelector(".mcp-scopes")?.textContent).toContain("profile");
    expect(document.querySelector(".mcp-scopes")?.textContent).not.toContain("write");
    await click("Cancel");
    mcp.login.run.mockResolvedValueOnce({ kind: "cancelled" });
    await click("Sign in again…");
    expect(mcp.login.run.mock.lastCall?.[0]).toMatchObject({ selection: null, confirmed: null });
    await click("Save");
    expect(lib.save.mock.calls[0]?.[1].body).toMatchObject({ oauth: "original-id", shareConnection: true });
  });

  it.each(["focus", "no focus", "stale status", "cancel"])("handles a broader sign-in request with %s", async (refresh) => {
    lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
      transport: "http", url: "https://example.test", headers: {}, oauth: "original-id",
    } })];
    const account = { kind: "account" as const, id: "original-id", granted: ["read"], extra: ["write"], expired: false };
    const required = ["read", "write"];
    const available = [...required, "delete"];
    mcp.login.status.mockResolvedValue(account);
    mcp.login.run.mockResolvedValueOnce({ kind: "review", available, required, requested: required })
      .mockResolvedValueOnce({ kind: "review", available, required: [], requested: available })
      .mockResolvedValueOnce({ kind: "cancelled" });
    render();
    await act(async () => present(row("remote"), "server").click());
    await click("Review access");
    if (refresh !== "stale status") mcp.login.status.mockResolvedValue({ ...account, expired: true, extra: [] });
    if (refresh === "focus") await act(async () => { window.dispatchEvent(new Event("focus")); });
    await click("Continue in browser");
    expect(mcp.login.run.mock.lastCall?.[0]).toMatchObject({ selection: null, confirmed: required });
    expect(document.querySelector('[role="alert"]')?.textContent).toContain("Request all 3 permissions?");
    if (refresh === "cancel") {
      await click("Cancel");
      expect(button("Permissions")).toBeDefined();
      expect(button("Review access")).toBeUndefined();
      await click("Sign in again…");
      expect(mcp.login.run.mock.lastCall?.[0]).toMatchObject({ selection: null, confirmed: null });
      return;
    }
    await click("Limit access");
    act(() => present(document.querySelector<HTMLButtonElement>('[aria-label="Add delete"]'), "add").click());
    await click("Done");
    expect(button("Review access")).toBeUndefined();
    await click("1 permission requested");
    expect(document.querySelector('[aria-label="Remove delete"]')).not.toBeNull();
    await click("Cancel");
    await click("Sign in again…");
    expect(mcp.login.run.mock.lastCall?.[0]).toMatchObject({ selection: ["delete"], confirmed: null });
    expect(button("1 permission requested")).toBeDefined();
    expect(button("Review access")).toBeUndefined();
  });

  it.each(["pending", "review"])("blocks keyboard save while additional access is in %s", async (phase) => {
    lib.servers = [landed({ kind: "global" }, { name: "remote", body: {
      transport: "http", url: "https://example.test", headers: {}, oauth: "original-id",
    } })];
    mcp.login.status.mockResolvedValue({ kind: "account", id: "original-id", granted: ["read"], extra: ["write"], expired: false });
    const scopes = ["read", "write"];
    if (phase === "pending") mcp.login.run.mockImplementationOnce(() => new Promise(() => {}));
    else mcp.login.run.mockResolvedValueOnce({ kind: "review", available: scopes, required: scopes, requested: scopes });
    render();
    await act(async () => present(row("remote"), "server").click());
    await act(async () => present(button("Review access"), "review").click());
    act(() => input("mcp-share-connection").click());
    expect(present(button("Save"), "save").disabled).toBe(true);
    await saveByKeyboard();
    expect(lib.save).not.toHaveBeenCalled();
    act(() => present(button("Cancel"), "cancel").click());
    await saveByKeyboard();
    expect(lib.save).toHaveBeenCalledTimes(1);
  });

  it("cancels the browser attempt when the endpoint changes and discards a late result", async () => {
    let resolve = (_: Awaited<ReturnType<typeof mcpLogin.run>>) => {};
    mcp.login.run.mockImplementationOnce(() => new Promise((land) => { resolve = land; }));
    render();
    act(() => present(buttonByTitle("New project server"), "project").click());
    act(() => present(button("Remote endpoint"), "remote").click());
    type(input("mcp-name"), "server");
    type(input("mcp-url"), "https://example.test");
    act(() => present(button("Browser sign-in"), "browser").click());
    act(() => present(button("Sign in…"), "sign in").click());
    type(input("mcp-url"), "https://other.test");
    expect(mcp.login.cancel).toHaveBeenCalledWith(mcp.login.run.mock.calls[0]?.[0].attempt);
    await act(async () => resolve({ kind: "account", id: "late", granted: [], extra: [], expired: false }));
    expect(mcp.login.discard).toHaveBeenCalledWith("late");
    expect(button("Sign in…")).toBeDefined();
  });

  it.each([true, false])("clears consent and disconnects on save even when expired=%s", async (expired) => {
    lib.servers = [landed({ kind: "global" }, { name: "original", body: {
      transport: "http", url: "https://example.test", headers: {}, oauth: "original-id",
    } })];
    mcp.login.status.mockResolvedValue({ kind: "account", id: "original-id", granted: ["read"], extra: expired ? [] : ["write"], expired });
    render();
    await act(async () => present(row("original"), "server").click());
    if (!expired) {
      mcp.login.run.mockResolvedValueOnce({ kind: "review", available: ["read", "write"], required: ["read", "write"], requested: ["read", "write"] });
      await act(async () => present(button("Review access"), "review").click());
      expect(button("Continue in browser")).toBeDefined();
    }
    act(() => present(button("Sign out"), "sign out").click());
    expect(lib.save).not.toHaveBeenCalled();
    await act(async () => present(button("Save"), "save").click());
    expect(lib.save.mock.calls[0]?.[1].body).toMatchObject({ oauth: "signed-out" });
    expect(button("Sign in…")).toBeDefined();
  });

  it("creates a private server once sharing is turned off", async () => {
    render();
    act(() => present(buttonByTitle("New global server"), "buttonByTitle \"New global server\"").click());
    type(input("mcp-name"), "local");
    type(input("mcp-command"), "npx");
    const sharing = input("mcp-share-connection");
    expect(sharing.checked).toBe(true);
    act(() => sharing.click());
    await act(async () => present(button("Create"), "button \"Create\"").click());
    expect(lib.save).toHaveBeenCalledWith(
      { kind: "global" },
      { name: "local", body: { transport: "stdio", command: "npx", args: [], env: {} } },
      "create",
    );
  });

  it("refuses a line that is not a pair, and names it", () => {
    render();
    act(() => present(buttonByTitle("New global server"), "buttonByTitle \"New global server\"").click());
    type(input("mcp-name"), "x");
    type(input("mcp-command"), "npx");
    act(() => present(button("Show environment variables"), "environment").click());
    type(textarea("mcp-env"), "TOKEN=1\nnot a pair");
    expect(present(button("Create"), "button \"Create\"").disabled).toBe(true);
    expect(document.body.textContent).toContain("This line is not a pair: not a pair");
  });

  it("blocks a colliding or invalid name, in the domain's words", () => {
    lib.servers = [server("github")];
    render();
    act(() => present(buttonByTitle("New global server"), "buttonByTitle \"New global server\"").click());
    type(input("mcp-command"), "npx");
    type(input("mcp-name"), "github");
    expect(document.body.textContent).toContain("already exists in this scope");
    expect(present(button("Create"), "button \"Create\"").disabled).toBe(true);
    type(input("mcp-name"), "my.server");
    expect(document.body.textContent).toContain("letters, digits, hyphens and underscores");
  });

  it("lists a file the codec could not read with its reason, and opens it for repair", async () => {
    lib.servers = [
      { scope: { kind: "global" }, name: "broken", verdict: { kind: "malformed", reason: 'unknown field "x"' } },
    ];
    render();
    expect(row("broken")?.textContent).toContain('Cannot be read — unknown field "x"');
    act(() => present(row("broken"), "row \"broken\"").click());
    expect(document.body.textContent).toContain("could not be read");
    expect(input("mcp-name").value).toBe("broken");
    type(input("mcp-command"), "npx");
    await act(async () => present(button("Save"), "button \"Save\"").click());
    expect(lib.save).toHaveBeenCalledWith(
      { kind: "global" },
      // Its file says nothing anyone can read, so it is saved as a new server.
      { name: "broken", body: { transport: "stdio", command: "npx", args: [], env: {}, shareConnection: true } },
      "update",
    );
  });

  it("deleting asks first and routes through the library", async () => {
    lib.servers = [server("github")];
    render();
    act(() => present(row("github"), "row \"github\"").click());
    act(() => present(button("Delete"), "button \"Delete\"").click());
    // In-app confirm, not a system dialog.
    expect(document.body.textContent).toContain('Delete "github"?');
    const confirmDelete = present(confirmButton("Delete"), "confirmButton \"Delete\"");
    await act(async () => confirmDelete.click());
    expect(lib.remove).toHaveBeenCalledWith({ kind: "global" }, "github");
    expect(row("github")).toBeUndefined();
  });

  it("guards unsaved edits behind a discard confirm on close", () => {
    lib.servers = [server("github")];
    render();
    act(() => present(row("github"), "row \"github\"").click());
    type(input("mcp-command"), "bunx");
    act(() => present(document.querySelector<HTMLButtonElement>('[aria-label="Close MCP servers"]'), "element '[aria-label=\"Close MCP servers\"]'").click());
    expect(document.body.textContent).toContain("unsaved changes");
    expect(onClose).not.toHaveBeenCalled();
    act(() => present(button("Discard"), "button \"Discard\"").click());
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("says the deck's server is not up yet until its socket is — and moves on LIVE", () => {
    // The panel reads the row on every render: the state moves once the
    // socket is confirmed, and a hint captured at click time would keep
    // saying "not up yet" until the user clicked again.
    const up = tierState.current;
    tierState.current = [{ name: "keepdeck", state: "pending" }];
    try {
      render();
      act(() => present(row("keepdeck"), "row \"keepdeck\"").click());
      expect(document.body.textContent).toContain("not up yet");

      tierState.current = up;
      render();
      expect(document.body.textContent).not.toContain("not up yet");
      expect(document.body.textContent).toContain(bundledMcpStateText("perPane"));
    } finally {
      tierState.current = up;
    }
  });
});
