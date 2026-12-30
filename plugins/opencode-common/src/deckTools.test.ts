import { mkdtempSync, readFileSync, rmSync, symlinkSync } from "node:fs";
import { createServer, type Server, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isJsonRecord } from "@keepdeck/plugin-api";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  decodeDeckSocket,
  DECK_SOCKET_ENV,
  encodeDeckSocket,
  greetingLine,
} from "../resources/keepdeck-plugin/deck-socket.js";
import { connectPanel, matchesCall } from "../resources/keepdeck-plugin/shared-client.js";
import { deckCatalog, selectedServers } from "../resources/keepdeck-plugin/library-tools.js";
import { channelPath } from "../resources/keepdeck-plugin/shared-channel.js";
import { resumedSession, setupV2 } from "../resources/keepdeck-plugin/opencode-v2.js";
import tui from "../resources/keepdeck-plugin/tui.js";
import { NAMESPACE, startDeckTools } from "../resources/keepdeck-plugin/deck-tools.js";

/**
 * KeepDeck's commands as opencode 2.x tools, against a stand-in of the deck's
 * MCP socket on a real unix socket and a stand-in of the 2.x `tool` and
 * `permission` domains (packages/plugin/src/promise at v2.4.1).
 */

type Rpc = Record<string, unknown>;
/** What the stand-in answers a request with: a JSON-RPC body, or nothing,
 * for a deck that never answers. */
type Answer = { result?: unknown; error?: unknown } | undefined;

interface Connection {
  lines: string[];
  closed: boolean;
  socket: Socket;
}

/** The deck's socket: every connection, every line it got, and an answer per
 * request chosen by the test. */
async function standInDeck(path: string) {
  const connections: Connection[] = [];
  let answer: (request: Rpc, greeting: Rpc) => Answer | Promise<Answer> = () => undefined;
  const server: Server = createServer((socket) => {
    const connection: Connection = { lines: [], closed: false, socket };
    let greeting: Rpc = {};
    connections.push(connection);
    let buffer = "";
    socket.setEncoding("utf8");
    socket.on("data", (chunk: string) => {
      buffer += chunk;
      for (let end = buffer.indexOf("\n"); end >= 0; end = buffer.indexOf("\n")) {
        const line = buffer.slice(0, end);
        buffer = buffer.slice(end + 1);
        connection.lines.push(line);
        const request: unknown = JSON.parse(line);
        if (!isJsonRecord(request)) continue;
        if (request.method === "deck/client" && isJsonRecord(request.params)) greeting = request.params;
        if (!("id" in request)) continue;
        void Promise.resolve(answer(request, greeting)).then((body) => {
          if (body !== undefined && !socket.destroyed) socket.write(`${JSON.stringify({ jsonrpc: "2.0", id: request.id, ...body })}\n`);
        });
      }
    });
    socket.on("close", () => (connection.closed = true));
    socket.on("error", () => {});
  });
  await new Promise<void>((resolve) => server.listen(path, resolve));
  return {
    connections,
    /** The connection opened last. */
    latest(): Connection | undefined {
      return connections[connections.length - 1];
    },
    answer(next: typeof answer) {
      answer = next;
    },
    /** Requests by method, across every connection. */
    requests(method: string): Rpc[] {
      return connections.flatMap((connection) =>
        connection.lines.flatMap((line) => {
          const request: unknown = JSON.parse(line);
          return isJsonRecord(request) && request.method === method ? [request] : [];
        }),
      );
    },
    async close() {
      for (const connection of connections) connection.socket.destroy();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    },
  };
}

/** A tool as the component hands it to the registry's editor. */
interface Registered {
  name: string;
  description: string;
  input: unknown;
  output: unknown;
  options: unknown;
  execute: (input: unknown, call: Record<string, unknown>) => Promise<unknown>;
}
type Edited = { namespaces: { name: string; description: string }[]; tools: Registered[] };
type Editor = { namespace: (namespace: Edited["namespaces"][number]) => void; add: (tool: Registered) => void };

/** The 2.x domains this component touches. `registered()` replays the
 * transform the way the registry does on a read after a reload. */
function standInHost() {
  let edit: ((editor: Editor) => void) | undefined;
  const reload = vi.fn(async () => {});
  const assert = vi.fn(async (_input: Record<string, unknown>) => {});
  return {
    context: {
      tool: {
        transform: async (next: typeof edit) => {
          edit = next;
        },
        reload,
      },
      permission: { assert },
    },
    reload,
    assert,
    registered(): Edited {
      const edited: Edited = { namespaces: [], tools: [] };
      edit?.({ namespace: (n) => edited.namespaces.push(n), add: (t) => edited.tools.push(t) });
      return edited;
    },
    tool(name: string) {
      const tool = this.registered().tools.find((candidate) => candidate.name === name);
      if (!tool) throw new Error(`no tool ${name}`);
      return tool.execute;
    },
  };
}

const MAIL_SEND = {
  name: "mail_send",
  description: "Send a message to another agent",
  inputSchema: {
    type: "object",
    properties: { to: { type: "string" }, kind: { type: "string", enum: ["task", "note"] } },
    required: ["to"],
  },
};
const TASK_LIST = { name: "task_list", description: "List tasks", inputSchema: { type: "object", properties: {} } };

const listing = (...tools: unknown[]): Answer => ({ result: { tools } });
const text = (value: string, isError = false): Answer => ({ result: { content: [{ type: "text", text: value }], isError } });

/** Time for what is in flight on the socket to land: a connection accepted,
 * a request read. Used where a test asserts that something did NOT happen. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 30));

/** Wait for `check` to hold. What it waits for crosses a local socket in a
 * millisecond or two; Vitest's own pace would look again only 50 ms later. */
const until = (check: () => void) => vi.waitFor(check, { interval: 2 });

const call = (overrides: Record<string, unknown> = {}) => ({
  sessionID: "ses_1",
  agent: "build",
  messageID: "msg_1",
  id: "call_1",
  ...overrides,
});

let dir: string;
let path: string;
let deck: Awaited<ReturnType<typeof standInDeck>>;
let stops: (() => void)[];

beforeEach(async () => {
  dir = mkdtempSync(join(tmpdir(), "kd-deck-"));
  path = join(dir, "mcp.sock");
  deck = await standInDeck(path);
  stops = [];
  vi.stubEnv(DECK_SOCKET_ENV, encodeDeckSocket({ path, client: "pane-secret" }));
  vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", undefined);
  vi.stubEnv("KEEPDECK_BRIDGE", "");
  vi.spyOn(console, "error").mockImplementation(() => {});
});

afterEach(async () => {
  for (const stop of stops) stop();
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
  await deck.close();
  rmSync(dir, { recursive: true, force: true });
});

/** Start the component; its stop runs after the test. */
async function start(host: ReturnType<typeof standInHost>) {
  const started = (await startDeckTools({ context: host.context })) as { stop?: () => void; onEvent?: (event: unknown) => void };
  if (started.stop) stops.push(started.stop);
  return started;
}

/** Start, and wait until the first listing has landed. */
async function listed(host: ReturnType<typeof standInHost>) {
  const started = await start(host);
  await until(() => expect(host.reload).toHaveBeenCalled());
  return started;
}

describe("the deck's commands as opencode 2.x tools", () => {
  it("does nothing in a pane the launch did not hand the socket", async () => {
    vi.stubEnv(DECK_SOCKET_ENV, "");
    const host = standInHost();

    expect(await startDeckTools({ context: host.context })).toEqual({});
    expect(host.registered().tools).toEqual([]);
    expect(deck.connections).toEqual([]);
  });

  it("does nothing on a host without the tool and permission domains", async () => {
    expect(await startDeckTools({ context: { tool: {} } })).toEqual({});
    expect(deck.connections).toEqual([]);
  });

  it("returns at once while the deck stays silent", async () => {
    // A pending setup leaves the TUI taking prompts on opencode's default
    // model (measured on 2.4.1): the component must never hold setup up.
    deck.answer(() => undefined);
    const host = standInHost();

    await start(host);

    await until(() => expect(deck.requests("tools/list")).toHaveLength(1));
    expect(host.registered().tools).toEqual([]);
    expect(host.reload).not.toHaveBeenCalled();
  });

  it("greets with the pane's secret before it asks anything", async () => {
    deck.answer(() => listing(MAIL_SEND));
    await listed(standInHost());

    const [first] = deck.connections;
    expect(first?.lines[0]).toBe(greetingLine("pane-secret"));
    expect(JSON.parse(first?.lines[1] ?? "{}")).toMatchObject({ method: "tools/list" });
  });

  it("greets with the bridge's secret when the launch named none, as the shim does", async () => {
    vi.stubEnv(DECK_SOCKET_ENV, encodeDeckSocket({ path }));
    vi.stubEnv("KEEPDECK_BRIDGE", JSON.stringify({ dir, pane: "pane-1", token: "bridge-secret", socket: "/nonexistent/s" }));
    deck.answer(() => listing(MAIL_SEND));
    await listed(standInHost());

    expect(deck.connections[0]?.lines[0]).toBe(greetingLine("bridge-secret"));
  });

  it("offers every listed command under the keepdeck namespace, its schema whole", async () => {
    deck.answer(() => listing(MAIL_SEND, TASK_LIST, { name: "", inputSchema: {} }, { name: "no_schema" }));
    const host = standInHost();
    await listed(host);

    const { namespaces, tools } = host.registered();
    expect(namespaces.map((n) => n.name)).toEqual([NAMESPACE]);
    expect(tools.map(({ name, description, input, output, options }) => ({ name, description, input, output, options }))).toEqual([
      { name: "mail_send", description: MAIL_SEND.description, input: MAIL_SEND.inputSchema, output: {}, options: { namespace: NAMESPACE } },
      { name: "task_list", description: TASK_LIST.description, input: TASK_LIST.inputSchema, output: {}, options: { namespace: NAMESPACE } },
    ]);
  });

  it("asks permission as opencode does for an MCP tool, before any connection for the call", async () => {
    deck.answer((request) => (request.method === "tools/list" ? listing(MAIL_SEND) : text('{"id":"mail-1"}')));
    const host = standInHost();
    await listed(host);
    const before = deck.connections.length;
    let grant: (() => void) | undefined;
    host.assert.mockImplementation(() => new Promise<void>((resolve) => (grant = resolve)));

    const pending = host.tool("mail_send")({ to: "lead" }, call());
    await until(() => expect(host.assert).toHaveBeenCalled());
    // Long enough for a connection opened before the answer to be accepted.
    await settle();
    expect(deck.connections).toHaveLength(before);
    grant?.();
    await pending;
    expect(deck.connections).toHaveLength(before + 1);

    expect(host.assert).toHaveBeenCalledWith({
      sessionID: "ses_1",
      agent: "build",
      action: "keepdeck_mail_send",
      resources: ["*"],
      save: ["*"],
      metadata: { input: { to: "lead" } },
      source: { type: "tool", messageID: "msg_1", id: "call_1" },
    });
  });

  it("opens no connection when the permission is refused, and fails the call", async () => {
    deck.answer(() => listing(MAIL_SEND));
    const host = standInHost();
    await listed(host);
    const before = deck.connections.length;
    host.assert.mockRejectedValue(new Error("rejected by the user"));

    await expect(host.tool("mail_send")({ to: "lead" }, call())).rejects.toThrow("rejected by the user");
    await settle();
    expect(deck.connections).toHaveLength(before);
  });

  it("sends the call on a connection of its own and reads its result as opencode reads an MCP one", async () => {
    deck.answer((request) => (request.method === "tools/list" ? listing(MAIL_SEND) : text('{\n  "id": "mail-1"\n}')));
    const host = standInHost();
    await listed(host);

    const result = await host.tool("mail_send")({ to: "lead", kind: "note" }, call());

    const callConnection = deck.latest();
    expect(callConnection?.lines[0]).toBe(greetingLine("pane-secret"));
    expect(JSON.parse(callConnection?.lines[1] ?? "{}")).toMatchObject({
      method: "tools/call",
      params: { name: "mail_send", arguments: { to: "lead", kind: "note" } },
    });
    expect(result).toEqual({ output: { id: "mail-1" }, content: [{ type: "text", text: '{\n  "id": "mail-1"\n}' }] });
    await until(() => expect(callConnection?.closed).toBe(true));
  });

  it("fails a call the deck answered with isError, or with a JSON-RPC error", async () => {
    let next: Answer = text("the pane is gone", true);
    deck.answer((request) => (request.method === "tools/list" ? listing(MAIL_SEND) : next));
    const host = standInHost();
    await listed(host);

    await expect(host.tool("mail_send")({}, call())).rejects.toThrow("the pane is gone");
    next = { error: { code: -32602, message: 'unknown tool "mail_send"' } };
    await expect(host.tool("mail_send")({}, call())).rejects.toThrow('unknown tool "mail_send"');
  });

  it("runs two calls at once on two connections", async () => {
    const waiting: (() => void)[] = [];
    deck.answer((request) =>
      request.method === "tools/list"
        ? listing(MAIL_SEND)
        : new Promise<Answer>((resolve) => waiting.push(() => resolve(text("ok")))),
    );
    const host = standInHost();
    await listed(host);

    const both = Promise.all([
      host.tool("mail_send")({ to: "a" }, call({ id: "call_1" })),
      host.tool("mail_send")({ to: "b" }, call({ id: "call_2" })),
    ]);
    // Both reached the deck before either was answered.
    await until(() => expect(deck.requests("tools/call")).toHaveLength(2));
    for (const answer of waiting) answer();
    await both;
  });

  it("closes the call's connection when the call is interrupted", async () => {
    deck.answer((request) => (request.method === "tools/list" ? listing(MAIL_SEND) : undefined));
    const host = standInHost();
    await listed(host);
    const abort = new AbortController();

    const pending = host.tool("mail_send")({}, call({ signal: abort.signal }));
    await until(() => expect(deck.requests("tools/call")).toHaveLength(1));
    abort.abort();

    await expect(pending).rejects.toThrow("interrupted");
    await until(() => expect(deck.latest()?.closed).toBe(true));
  });

  it("fails a call while the deck is gone, and reaches it again once it is back", async () => {
    deck.answer((request) => (request.method === "tools/list" ? listing(MAIL_SEND) : text("ok")));
    const host = standInHost();
    await listed(host);

    await deck.close();
    await expect(host.tool("mail_send")({}, call())).rejects.toThrow("the deck cannot be reached");

    deck = await standInDeck(path);
    deck.answer(() => text("ok"));
    await expect(host.tool("mail_send")({}, call())).resolves.toMatchObject({ output: "ok" });
  });

  it("lists again as a turn starts, and reloads only when the list changed", async () => {
    let offered: unknown[] = [MAIL_SEND];
    deck.answer(() => listing(...offered));
    const host = standInHost();
    const started = await listed(host);
    expect(host.reload).toHaveBeenCalledTimes(1);

    started.onEvent?.({ type: "session.execution.started", data: { sessionID: "ses_1" } });
    await until(() => expect(deck.requests("tools/list")).toHaveLength(2));
    // Nothing new: the tools stand as they were.
    await settle();
    expect(host.reload).toHaveBeenCalledTimes(1);

    offered = [MAIL_SEND, TASK_LIST];
    started.onEvent?.({ type: "session.execution.started", data: { sessionID: "ses_1" } });
    await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
    expect(host.registered().tools.map((tool) => tool.name)).toEqual(["mail_send", "task_list"]);

    // Any other event is not a turn.
    started.onEvent?.({ type: "session.step.started", data: {} });
    await settle();
    expect(deck.requests("tools/list")).toHaveLength(3);
  });

  it("keeps a turn that starts while a listing is on its way, and lists again after it", async () => {
    let offered: unknown[] = [MAIL_SEND];
    let held: (() => void) | undefined;
    let hold = false;
    deck.answer(() => {
      // The answer is what the deck held when it was asked.
      const body = listing(...offered);
      return hold ? new Promise<Answer>((resolve) => (held = () => resolve(body))) : body;
    });
    const host = standInHost();
    const started = await listed(host);

    hold = true;
    started.onEvent?.({ type: "session.execution.started", data: {} });
    await until(() => expect(held).toBeDefined());
    // A command lands, and the next turn starts, while that listing waits.
    offered = [MAIL_SEND, TASK_LIST];
    hold = false;
    started.onEvent?.({ type: "session.execution.started", data: {} });
    held?.();

    await until(() => expect(host.registered().tools.map((tool) => tool.name)).toEqual(["mail_send", "task_list"]));
    await settle();
    expect(deck.requests("tools/list")).toHaveLength(3);
  });

  it("sends nothing once the plugin stopped, a call whose permission was still pending included", async () => {
    deck.answer((request) => (request.method === "tools/list" ? listing(MAIL_SEND) : text("ok")));
    const host = standInHost();
    const started = await listed(host);
    const before = deck.connections.length;
    let grant: (() => void) | undefined;
    host.assert.mockImplementation(() => new Promise<void>((resolve) => (grant = resolve)));

    const pending = host.tool("mail_send")({}, call());
    await until(() => expect(host.assert).toHaveBeenCalled());
    started.stop?.();
    grant?.();

    await expect(pending).rejects.toThrow("stopped");
    await settle();
    expect(deck.connections).toHaveLength(before);
    // Nor does a turn list again.
    started.onEvent?.({ type: "session.execution.started", data: {} });
    await settle();
    expect(deck.requests("tools/list")).toHaveLength(1);
  });

  it("says once when the listing changes state, and not on every turn", async () => {
    let up = false;
    deck.answer(() => (up ? listing(MAIL_SEND) : { error: { code: -32603, message: "the deck did not answer" } }));
    const host = standInHost();
    const started = await start(host);
    await until(() => expect(console.error).toHaveBeenCalledTimes(1));
    expect(console.error).toHaveBeenLastCalledWith("keepdeck: the deck's commands could not be listed: the deck did not answer");

    started.onEvent?.({ type: "session.execution.started", data: {} });
    await until(() => expect(deck.requests("tools/list")).toHaveLength(2));
    await settle();
    expect(console.error).toHaveBeenCalledTimes(1);

    up = true;
    started.onEvent?.({ type: "session.execution.started", data: {} });
    await until(() => expect(console.error).toHaveBeenCalledTimes(2));
    expect(console.error).toHaveBeenLastCalledWith("keepdeck: 1 commands offered as tools");
  });

  it("closes what is open when the plugin stops", async () => {
    deck.answer((request) => (request.method === "tools/list" ? listing(MAIL_SEND) : undefined));
    const host = standInHost();
    const started = await listed(host);
    const pending = host.tool("mail_send")({}, call());
    await until(() => expect(deck.requests("tools/call")).toHaveLength(1));

    started.stop?.();

    await expect(pending).rejects.toThrow();
    await until(() => expect(deck.latest()?.closed).toBe(true));
  });
});

describe("the variable a 2.x launch writes", () => {
  it("reads back what the launch wrote", () => {
    for (const socket of [{ path: "/k/mcp.sock", client: "s" }, { path: "/k/mcp.sock" }]) {
      expect(decodeDeckSocket(encodeDeckSocket(socket))).toEqual(socket);
    }
  });

  it("says nothing for a value no launch wrote", () => {
    for (const raw of [undefined, "", "not json", "[]", "null", '{"client":"s"}', '{"path":""}', '{"path":"/k","client":7}', '{"path":"/k","client":""}']) {
      expect(decodeDeckSocket(raw)).toBeUndefined();
    }
  });

  it("greets with the line the shim writes, byte for byte", () => {
    // The Rust shim and the socket's reader are held to the same file
    // (shim.rs, bridge.rs).
    const shared: unknown = JSON.parse(
      readFileSync(new URL("../../../src-tauri/src/mcp/client-greeting.json", import.meta.url), "utf8"),
    );
    if (!isJsonRecord(shared) || typeof shared.token !== "string") throw new Error("the shared greeting has no token");
    expect(greetingLine(shared.token)).toBe(shared.line);
  });
});

describe("tools in terminals of a shared server", () => {
  const part = {
    type: "tool", id: "call_1", name: "keepdeck_mail_send", executed: false,
    state: { status: "running", input: { to: "lead" } },
  };
  const message = { type: "assistant", id: "msg_1", content: [part] };

  it("accepts only a unique, running, direct call with the original input", () => {
    const proposed = { ...call(), name: "mail_send", args: { to: "lead" } };
    expect(matchesCall(message, proposed)).toBe(true);
    for (const content of [
      [part, part], [{ ...part, name: "execute" }], [{ ...part, executed: true }],
      [{ ...part, state: { ...part.state, status: "completed" } }],
    ]) expect(matchesCall({ ...message, content }, proposed)).toBe(false);
    expect(matchesCall(message, { ...proposed, args: { to: "other" } })).toBe(false);
    expect(matchesCall(message, { ...proposed, messageID: "different" })).toBe(false);
  });

  async function setup(directory?: string, clientDirectory = directory) {
    const host = standInHost();
    deck.answer((req) => req.method === "tools/list" ? listing(MAIL_SEND) : text("sent"));
    vi.stubEnv("OPENCODE_KEEPDECK_CHANNEL", dir);
    const channel = channelPath(clientDirectory);
    if (!channel) throw new Error("Missing shared channel");
    const hooks = new Map<string, (event: Record<string, unknown>) => Promise<void>>();
    const hook = async (name: string, handler: (event: Record<string, unknown>) => Promise<void>) => {
      hooks.set(name, handler);
    };
    const get = async ({ sessionID }: { sessionID: string }) => ({
      id: sessionID, ...(sessionID === "ses_child" && { parentID: "ses_a" }),
    });
    const stop = await setupV2({
      ...host.context, location: { directory }, event: { subscribe: vi.fn() }, session: { get, hook },
      tool: { ...host.context.tool, hook },
    });
    if (!stop) throw new Error("Shared plugin did not start");
    stops.push(stop);
    const attach = (sessionID: string) => {
      const current = { type: "session", sessionID };
      const get = vi.fn(async (): Promise<unknown> => message);
      const boundary = vi.fn(async (id: string, after: boolean) => after ? "post-" + id : "role-" + id);
      stops.push(connectPanel(channel, { current: () => current }, { get }, { on: () => () => {} }, boundary));
      return { current, get, boundary };
    };
    const first = attach("ses_1");
    await until(() => expect(host.registered().tools.some((tool) => tool.name === "mail_send")).toBe(true));
    async function fire(name: string, event: Record<string, unknown>) {
      const handler = hooks.get(name);
      if (!handler) throw new Error("Unregistered hook " + name);
      await handler(event);
    }
    /** The system prompt a request goes out with. */
    async function system(sessionID: string, name = "context", tools: Rpc = { keepdeck_library_call: {} }) {
      const given = [{ type: "text", text: "opencode's own" }];
      const event: Record<string, unknown> = { sessionID, system: given, tools };
      await fire(name, event);
      expect(given).toHaveLength(1);
      expect(event.system).toEqual([given[0], ...(event.system === given ? [] : [{ type: "text", text: expect.any(String) }])]);
      const added: unknown = Array.isArray(event.system) ? event.system[1] : undefined;
      return isJsonRecord(added) ? added.text : "";
    }
    return { host, attach, first, fire, system, channel, run: host.tool("mail_send") };
  }

  /** Who the connections were greeted as: the deck's own, or a library server's. */
  const greetings = (of: "deck" | "library" = "deck") => deck.requests("deck/client")
    .flatMap(({ params }) => isJsonRecord(params) && ("library" in params) === (of === "library") ? [params] : []);

  function running(name: string, id: string, input: Rpc) {
    return { ...message, content: [{ ...part, id, name: "keepdeck_" + name, state: { status: "running", input } }] };
  }

  it("fails closed on a malformed selection and reserves both normalized command names", () => {
    for (const raw of [undefined, "", "null", "{}", '["docs",null]', '["keepdeck"]', '[""]']) {
      expect(selectedServers(raw).size).toBe(0);
    }
    const aliases = ["library_call", "library.call", "library_list", "library/list", "builtin_call", "builtin.list"];
    expect(deckCatalog(listing(MAIL_SEND, ...aliases.map((name) => ({ ...TASK_LIST, name }))))).toEqual([MAIL_SEND]);
  });

  it.each([false, true])("keeps personal schemas on their verified TUI in both call orders (reverse %s)", async reverse => {
    const [a, b] = reverse ? ["other-token", "pane-secret"] : ["pane-secret", "other-token"];
    vi.stubEnv(DECK_SOCKET_ENV, encodeDeckSocket({ path, client: a }));
    const { host, first, attach } = await setup(dir);
    expect(JSON.stringify(host.registered())).not.toMatch(/private_a|private_b/);
    vi.stubEnv(DECK_SOCKET_ENV, encodeDeckSocket({ path, client: b }));
    const second = attach("ses_2");
    await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
    deck.answer((req, greeting) => {
      const marker = greeting.token === "pane-secret" ? "private_a" : "private_b";
      if (req.method === "deck/builtin_list") return listing({ ...MAIL_SEND, name: marker, description: marker });
      if (req.method === "deck/builtin_call") return text(marker);
      return listing(MAIL_SEND);
    });
    const panes = [
      { pane: first, sessionID: "ses_1", tool: reverse ? "private_b" : "private_a", other: reverse ? "private_a" : "private_b" },
      { pane: second, sessionID: "ses_2", tool: reverse ? "private_a" : "private_b", other: reverse ? "private_b" : "private_a" },
    ];
    for (const { pane, sessionID, tool, other } of panes) {
      pane.get.mockResolvedValue(running("builtin_list", "list", {}));
      const answer = await host.tool("builtin_list")({}, call({ sessionID, id: "list" }));
      expect(answer).toMatchObject({ output: { tools: [{ name: tool, description: tool }] } });
      expect(JSON.stringify(answer)).not.toContain(other);
      const args = { tool, arguments: { index: 1 } };
      pane.get.mockResolvedValue(running("builtin_call", "call", args));
      expect(await host.tool("builtin_call")(args, call({ sessionID, id: "call" }))).toMatchObject({ output: tool });
      expect(host.assert).toHaveBeenCalledWith(expect.objectContaining({ sessionID, resources: [tool] }));
      await expect(host.tool("builtin_call")(args, call({ sessionID, id: "call" }))).rejects.toThrow("verify");
      pane.get.mockResolvedValue(running("builtin_call", "other", { tool: other }));
      await expect(host.tool("builtin_call")({ tool: other }, call({ sessionID, id: "other" }))).rejects.toThrow("verify");
      expect(JSON.stringify(host.registered())).not.toMatch(/private_a|private_b/);
    }
    expect(deck.requests("deck/builtin_call")).toHaveLength(2);
  });

  it("disconnects a pending private call when a second terminal opens the same conversation", async () => {
    const { host, first, attach } = await setup();
    const args = { tool: "private" };
    first.get.mockResolvedValue(running("builtin_call", "call", args));
    deck.answer(req => req.method === "deck/builtin_call" ? undefined
      : req.method === "deck/builtin_list" ? listing({ ...MAIL_SEND, name: "private" }) : listing(MAIL_SEND));
    const failed = expect(host.tool("builtin_call")(args, call({ id: "call" }))).rejects.toThrow("verify");
    await until(() => expect(deck.requests("deck/builtin_call")).toHaveLength(1));
    const pending = deck.latest();
    attach("ses_1");
    await failed;
    await until(() => expect(pending?.closed).toBe(true));
  });

  it("rejects a late built-in list before sending an effect after navigation", async () => {
    const { host, first } = await setup();
    const args = { tool: "private" };
    first.get.mockResolvedValue(running("builtin_call", "call", args));
    deck.answer(() => {
      first.current.sessionID = "ses_other";
      return listing({ ...MAIL_SEND, name: "private" });
    });
    await expect(host.tool("builtin_call")(args, call({ id: "call" }))).rejects.toThrow("verify");
    expect(deck.requests("deck/builtin_call")).toHaveLength(0);
  });

  it("shares only static tools and selects the calling TUI's own library and role on every connection", async () => {
    vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["alpha"]');
    const { host, first, attach } = await setup();
    const seen: Array<{ greeting: Rpc; request: Rpc }> = [];
    deck.answer((request, greeting) => {
      if (!greeting.library) return listing(MAIL_SEND);
      if (request.method === "initialize") return { result: { instructions: "about " + greeting.library } };
      seen.push({ greeting, request });
      if (request.method === "tools/list") return listing({
        name: greeting.library + ".read", description: "private schema", inputSchema: { type: "object" },
      });
      return text("result from " + greeting.library);
    });
    vi.stubEnv(DECK_SOCKET_ENV, undefined);
    vi.stubEnv("OPENCODE_KEEPDECK_DECK", encodeDeckSocket({ path, client: "native-role" }));
    vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["bravo"]');
    const second = attach("ses_2");
    await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
    expect(greetings()).toEqual([{ token: "pane-secret" }, { token: "native-role" }]);
    await until(() => expect(greetings("library")).toEqual([
      { token: "pane-secret", library: "alpha" }, { token: "native-role", library: "bravo" },
    ]));
    expect(host.registered().tools.map((t) => t.name)).toEqual(["mail_send", "builtin_list", "builtin_call", "library_list", "library_call"]);
    for (const [pane, sessionID, server, token] of [
      [first, "ses_1", "alpha", "pane-secret"], [second, "ses_2", "bravo", "native-role"],
    ] as const) {
      pane.get.mockResolvedValueOnce(running("library_list", "list", {}));
      const result = await host.tool("library_list")({}, call({ sessionID, id: "list" }));
      expect(result).toMatchObject({ output: { servers: [{ server, instructions: "about " + server, tools: [{
        name: server + ".read", description: "private schema", inputSchema: { type: "object" },
      }] }] } });
      const args = { server, tool: server + ".read", arguments: { key: "test" } };
      pane.get.mockResolvedValue(running("library_call", "read", args));
      expect(await host.tool("library_call")(args, call({ sessionID, id: "read" })))
        .toMatchObject({ output: "result from " + server });
      expect(seen.splice(0)).toEqual([
        { greeting: { token, library: server }, request: { jsonrpc: "2.0", id: 1, method: "tools/list", params: {} } },
        { greeting: { token, library: server }, request: { jsonrpc: "2.0", id: 1, method: "tools/list", params: {} } },
        { greeting: { token, library: server }, request: {
          jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: server + ".read", arguments: { key: "test" } },
        } },
      ]);
      expect(host.assert).toHaveBeenCalledWith(expect.objectContaining({
        sessionID, action: "keepdeck_library_call", metadata: { input: args },
        resources: [server + "/" + args.tool], save: [server + "/" + args.tool],
      }));
      await expect(host.tool("library_call")(args, call({ sessionID, id: "read" }))).rejects.toThrow("verify");
      expect(seen).toEqual([]);
    }
    expect(JSON.stringify(host.registered())).not.toMatch(/alpha|bravo|private schema/);
  });

  it("offers every session the newest list the deck gave, and has a terminal holding another fetch it again", async () => {
    const { host, first, attach } = await setup();
    const offered = () => host.registered().tools.map((tool) => tool.name);
    const listed = () => deck.requests("tools/list").length;
    expect(listed()).toBe(1);
    // The board goes on after the first terminal listed the deck's commands.
    // The first terminal's fetch again is held: until it lands, the newer
    // list is offered all the same.
    let land = () => {};
    const held = new Promise<void>((resolve) => (land = resolve));
    let lists = 0;
    deck.answer((req) => req.method !== "tools/list" ? text("listed")
      : ++lists === 1 ? listing(MAIL_SEND, TASK_LIST) : held.then(() => listing(MAIL_SEND, TASK_LIST)));
    attach("ses_2");
    await until(() => expect(listed()).toBe(3));
    await until(() => expect(offered()).toEqual(["mail_send", "task_list", "builtin_list", "builtin_call"]));
    land();
    // Once its terminal has the board too, the first session's call is taken.
    await until(() => expect(host.reload).toHaveBeenCalledTimes(3));
    first.get.mockResolvedValueOnce(running("task_list", "list", {}));
    expect(await host.tool("task_list")({}, call({ id: "list" }))).toMatchObject({ output: "listed" });
    // The board goes off: a later terminal's shorter list is the one offered,
    // and the two before it fetch again.
    deck.answer((req) => req.method === "tools/list" ? listing(MAIL_SEND) : text("sent"));
    attach("ses_3");
    await until(() => expect(listed()).toBe(6));
    await until(() => expect(offered()).toEqual(["mail_send", "builtin_list", "builtin_call"]));
    // Their fetches ask no terminal to fetch again: nothing more follows.
    await settle();
    expect(listed()).toBe(6);
  });

  it("takes an empty list for no word on the deck: never the one offered, and never asked to fetch again", async () => {
    const { host, attach } = await setup();
    const offered = () => host.registered().tools.map((tool) => tool.name);
    const listed = () => deck.requests("tools/list").length;
    deck.answer((req) => req.method === "tools/list" ? listing() : undefined);
    attach("ses_2");
    await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
    expect(offered()).toEqual(["mail_send", "builtin_list", "builtin_call"]);
    // A newer list asks the first terminal to fetch again, and not the one
    // that listed nothing.
    deck.answer((req) => req.method === "tools/list" ? listing(MAIL_SEND, TASK_LIST) : undefined);
    attach("ses_3");
    await until(() => expect(listed()).toBe(4));
    await until(() => expect(offered()).toEqual(["mail_send", "task_list", "builtin_list", "builtin_call"]));
    await settle();
    expect(listed()).toBe(4);
  });

  it("has a terminal fetch one list at a time, and the one asked for meanwhile after it", async () => {
    const { host, attach } = await setup();
    const offered = () => host.registered().tools.map((tool) => tool.name);
    const listed = () => deck.requests("tools/list").length;
    const NOTE = { ...TASK_LIST, name: "note" };
    let land = () => {};
    const held = new Promise<void>((resolve) => (land = resolve));
    let lists = 0;
    // The second terminal lists the board; the first one's fetch again, the
    // listing after it, is held; the third terminal's lists more.
    deck.answer((req) => {
      if (req.method !== "tools/list") return undefined;
      lists += 1;
      if (lists === 2) return held.then(() => listing(MAIL_SEND, TASK_LIST));
      return lists === 1 ? listing(MAIL_SEND, TASK_LIST) : listing(MAIL_SEND, TASK_LIST, NOTE);
    });
    attach("ses_2");
    await until(() => expect(listed()).toBe(3));
    // A newer list asks both earlier terminals again: the first, its fetch on
    // its way, asks nothing more until that one lands.
    attach("ses_3");
    await until(() => expect(listed()).toBe(5));
    await settle();
    expect(listed()).toBe(5);
    land();
    await until(() => expect(listed()).toBe(6));
    await until(() => expect(offered()).toEqual(["mail_send", "task_list", "note", "builtin_list", "builtin_call"]));
  });

  it("keeps terminals with a list of their own from setting each other fetching", async () => {
    const { attach } = await setup();
    let lists = 0;
    // Each fetch answered with another list, as a caller-bound list would be.
    deck.answer((req) => req.method === "tools/list" ? listing({ ...TASK_LIST, description: "List " + ++lists }) : undefined);
    attach("ses_2");
    await until(() => expect(deck.requests("tools/list")).toHaveLength(3));
    await settle();
    expect(deck.requests("tools/list")).toHaveLength(3);
  });

  async function libraryResult() {
    vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["docs"]');
    const { host, first } = await setup();
    const args = { server: "docs", tool: "read" };
    let next = 0;
    return (result: Rpc) => {
      const id = "result-" + next++;
      first.get.mockResolvedValue(running("library_call", id, args));
      deck.answer((req) => req.method === "tools/list"
        ? listing({ name: "read", inputSchema: { type: "object" } }) : { result });
      return host.tool("library_call")(args, call({ id }));
    };
  }

  it("keeps structured library output with or without display text and preserves errors", async () => {
    const run = await libraryResult();
    const structuredContent = { count: 3 };
    const content = [{ type: "text", text: "Three records" }];
    expect(await run({ structuredContent, content: [] })).toEqual({ output: structuredContent });
    expect(await run({ structuredContent, content })).toEqual({ output: structuredContent, content });
    await expect(run({ structuredContent, content: [], isError: true })).rejects.toThrow('{"count":3}');
    await expect(run({ structuredContent, content, isError: true })).rejects.toThrow("Three records");
  });

  it("delivers an image-only library result as an OpenCode file and keeps mixed content in order", async () => {
    const run = await libraryResult();
    const image = {
      type: "image", mimeType: "image/png",
      data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
    };
    const file = { type: "file", mime: "image/png", uri: "data:image/png;base64," + image.data };
    expect(await run({ content: [image] })).toEqual({ output: null, content: [file] });
    const caption = { type: "text", text: "Diagram" };
    expect(await run({ content: [caption, image] })).toEqual({ output: "Diagram", content: [caption, file] });
    await expect(run({ content: [{ ...image, mimeType: "image/svg+xml" }] }))
      .rejects.toThrow("Unsupported MCP content block (image)");
  });

  it("reports unsupported library blocks without leaking bytes or dropping usable data", async () => {
    const run = await libraryResult();
    const audio = { type: "audio", mimeType: "audio/wav", data: "private-bytes" };
    await expect(run({ content: [audio] })).rejects.toThrow("Unsupported MCP content block (audio)");
    const mixed = await run({ structuredContent: { count: 3 }, content: [audio] });
    expect(mixed).toMatchObject({ output: { count: 3 }, content: [{ type: "text", text: expect.stringContaining("audio") }] });
    expect(JSON.stringify(mixed)).not.toContain("private-bytes");
  });

  it("checks a fresh listing and the running part before every call, without retrying a failed action", async () => {
    vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["docs"]');
    const { host, first } = await setup();
    const tool = { name: "read/*", inputSchema: { type: "object" } };
    const args = { server: "docs", tool: tool.name };
    const run = (id: string) => {
      first.get.mockResolvedValue(running("library_call", id, args));
      return host.tool("library_call")(args, call({ id }));
    };
    deck.answer((req) => req.method === "tools/list" ? listing(tool) : text("failed once", true));
    await expect(run("failed")).rejects.toThrow("failed once");
    expect(host.assert).toHaveBeenCalledWith(expect.objectContaining({
      resources: ["docs/read%2F%2A"], save: ["docs/read%2F%2A"],
    }));
    deck.answer(() => listing(TASK_LIST));
    await expect(run("removed")).rejects.toThrow("Invalid library request");
    deck.answer(() => {
      first.get.mockResolvedValue(message);
      return listing(tool);
    });
    await expect(run("no-longer-running")).rejects.toThrow("verify");
    expect(deck.requests("tools/call")).toHaveLength(1);
    deck.answer((req) => req.method === "tools/list" ? listing(tool) : text("available again"));
    expect(await run("fresh")).toMatchObject({ output: "available again" });
    expect(deck.requests("tools/call")).toHaveLength(2);
  });

  it("refuses a foreign selection, a forged running part or a denied permission before any library request", async () => {
    const { host, attach } = await setup();
    vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["allowed"]');
    const pane = attach("ses_2");
    await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
    const invoke = host.tool("library_call");
    const args = { server: "allowed", tool: "read", arguments: {} };
    await expect(invoke(args, call())).rejects.toThrow("active conversation");
    expect(host.assert).not.toHaveBeenCalled();
    const sessionID = "ses_2";
    host.assert.mockRejectedValueOnce(new Error("denied"));
    await expect(invoke(args, call({ sessionID }))).rejects.toThrow("denied");
    expect(pane.get).not.toHaveBeenCalled();
    pane.get.mockResolvedValueOnce(running("library_call", "forged", { ...args, tool: "other" }));
    await expect(invoke(args, call({ sessionID, id: "forged" }))).rejects.toThrow("verify");
    for (const [id, input] of Object.entries({
      foreign: { ...args, server: "elsewhere" }, deck: { ...args, server: "keepdeck" },
      role: { ...args, token: "different" }, invalid: { ...args, arguments: [] },
    })) {
      pane.get.mockResolvedValueOnce(running("library_call", id, input));
      await expect(invoke(input, call({ sessionID, id }))).rejects.toThrow("Invalid library request");
    }
    pane.get.mockResolvedValueOnce(running("library_list", "list", { server: "other" }));
    await expect(host.tool("library_list")({ server: "other" }, call({ sessionID, id: "list" })))
      .rejects.toThrow("Invalid library request");
    expect(greetings()).toHaveLength(2);
    // The one its terminal asked at the start, and none of these calls.
    expect(greetings("library")).toEqual([{ token: "pane-secret", library: "allowed" }]);
  });

  it("isolates locations even for identical session and call ids, resolving aliases on both ends", async () => {
    const a = mkdtempSync(join(dir, "project-"));
    const b = mkdtempSync(join(dir, "project-"));
    const alias = join(dir, "alias");
    symlinkSync(a, alias);
    const left = await setup(a, alias);
    const right = await setup(b);
    expect(channelPath()).toBe(channelPath(process.cwd()));
    expect(channelPath(a)).toBe(left.channel);
    expect(left.channel).not.toBe(right.channel);
    await left.run({ to: "lead" }, call());
    expect(left.first.get).toHaveBeenCalledOnce();
    expect(right.first.get).not.toHaveBeenCalled();
    await right.run({ to: "lead" }, call());
    expect(right.first.get).toHaveBeenCalledOnce();
    await right.fire("prompt", { sessionID: "ses_1", prompt: { text: "hello" } });
    expect(left.first.boundary).not.toHaveBeenCalled();
    expect(right.first.boundary).toHaveBeenCalledOnce();
  });

  it("uses the Native worker's project location and resumed session independently of its cwd", async () => {
    const directory = mkdtempSync(join(dir, "project-"));
    const { host, run, first } = await setup(directory);
    const sessionID = "ses_native";
    vi.stubEnv("OPENCODE_KEEPDECK_SCREEN_DIR", join(dir, "screen"));
    vi.stubEnv("OPENCODE_KEEPDECK_BRIDGE", JSON.stringify({
      v: 3, dir, pane: "native", token: "native-token", socket: join(dir, "bridge.sock"),
    }));
    vi.stubEnv(DECK_SOCKET_ENV, undefined);
    vi.stubEnv("OPENCODE_KEEPDECK_DECK", encodeDeckSocket({ path }));
    vi.stubEnv("OPENCODE_KEEPDECK_SESSION", sessionID);
    expect(resumedSession()).toBe(sessionID);
    const get = vi.fn(async () => message);
    const context = {
      location: { directory },
      client: { session: { message: { get }, get: async () => ({ id: sessionID }) } },
      data: { on: () => () => {} },
      ui: { router: { current: () => ({ type: "session", sessionID }) } },
    };
    const stop = tui.setup(context);
    if (!stop) throw new Error("Native TUI did not start");
    stops.push(stop);
    await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
    await run({ to: "lead" }, call({ sessionID }));
    expect(get).toHaveBeenCalledOnce();
    expect(first.get).not.toHaveBeenCalled();
  });

  it("waits for Native navigation at the first step, then asks only that terminal for mail", async () => {
    const { fire, first, attach } = await setup();
    const sessionID = "ses_2";
    const prompt = { text: "hello" };
    await fire("prompt", { sessionID, prompt });
    expect(prompt.text).toBe("hello");
    const step = { sessionID, first: true, messages: [] };
    const pending = fire("experimental.step", step);
    const second = attach(sessionID);
    await pending;
    await fire("experimental.step", step);
    expect(step.messages).toEqual([{ text: "role-ses_2", metadata: { keepdeck: "mail" } }]);
    const completed = { sessionID, status: "completed", result: { content: "output" } };
    await fire("execute.after", completed);
    expect(completed.result.content).toEqual([
      { type: "text", text: "output" }, { type: "text", text: "post-ses_2" },
    ]);
    await fire("prompt", { sessionID, prompt, metadata: { keepdeck: "mail" } });
    expect(second.boundary.mock.calls).toEqual([[sessionID, false, false], [sessionID, true, false]]);
    expect(first.boundary).not.toHaveBeenCalled();
  });

  it("keeps mail taken during navigation for the original session only", async () => {
    const { fire, first } = await setup();
    const prompt = { text: "hello" };
    first.boundary.mockImplementationOnce(async () => {
      first.current.sessionID = "ses_2";
      return "alpha-only";
    });
    await fire("prompt", { sessionID: "ses_1", prompt });
    expect(prompt.text).toBe("hello");
    const other = { text: "other" };
    await fire("prompt", { sessionID: "ses_2", prompt: other });
    expect(other.text).toBe("other\n\nrole-ses_2");
    first.current.sessionID = "ses_1";
    await new Promise((resolve) => setTimeout(resolve, 160));
    await fire("prompt", { sessionID: "ses_1", prompt });
    expect(prompt.text).toBe("hello\n\nalpha-only");
    await fire("prompt", { sessionID: "ses_1", prompt });
    expect(prompt.text).toBe("hello\n\nalpha-only\n\nrole-ses_1");
  });

  it("separates identical call ids and refuses replay or ambiguous viewers", async () => {
    const { attach, first, run, host } = await setup();
    const second = attach("ses_2");
    await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
    await Promise.all(["ses_1", "ses_2"].map((sessionID) => run({ to: "lead" }, call({ sessionID }))));
    expect(first.get).toHaveBeenCalledOnce();
    expect(second.get).toHaveBeenCalledOnce();
    await expect(run({ to: "lead" }, call())).rejects.toThrow("verify");
    attach("ses_1");
    await until(() => expect(host.reload).toHaveBeenCalledTimes(3));
    await expect(run({ to: "lead" }, call())).rejects.toThrow("one active terminal");
    expect(deck.requests("tools/call")).toHaveLength(2);
  });

  it("does not transfer a pending approval when the conversation changes terminal", async () => {
    const { host, attach, first, run } = await setup();
    host.assert.mockImplementationOnce(async () => {
      first.current.sessionID = "elsewhere";
      attach("ses_1");
      await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
    });
    await expect(run({ to: "lead" }, call())).rejects.toThrow("changed during approval");
    expect(deck.requests("tools/call")).toHaveLength(0);
  });

  it("checks the route again after reading the assistant message", async () => {
    const { first, run } = await setup();
    first.get.mockImplementationOnce(async () => {
      first.current.sessionID = "other";
      return message;
    });
    await expect(run({ to: "lead" }, call())).rejects.toThrow("verify");
    expect(deck.requests("tools/call")).toHaveLength(0);
  });

  describe("the role of a pane", () => {
    /** Two terminals with roles of their own beside `ses_1`, which has none. */
    async function two() {
      const plugin = await setup();
      const attach = (sessionID: string, role?: string) => {
        vi.stubEnv("OPENCODE_KEEPDECK_ROLE", role);
        return plugin.attach(sessionID);
      };
      const a = attach("ses_a", "role A");
      const b = attach("ses_b", "role B");
      await until(() => expect(plugin.host.reload).toHaveBeenCalledTimes(3));
      return { ...plugin, attach, a, b };
    }

    it("goes with every request of its own conversation only, alternating on one server", async () => {
      const { system } = await two();
      for (const request of ["context", "compaction", "generate", "context"]) {
        expect(await system("ses_a", request, {})).toBe("role A");
        expect(await system("ses_b", request, {})).toBe("role B");
        expect(await system("ses_1", request, {})).toBe("");
      }
    });

    it("follows the terminal to a new conversation and stays with the one left mid-turn", async () => {
      const { system, a } = await two();
      expect(await system("ses_a")).toBe("role A");
      a.current.sessionID = "ses_new";
      await vi.waitFor(async () => expect(await system("ses_new")).toBe("role A"), { interval: 2 });
      expect(await system("ses_a")).toBe("role A");
    });

    it("is not a subagent's, even on that subagent's own screen", async () => {
      const { system, a, host } = await two();
      expect(await system("ses_child")).toBe("");
      a.current.sessionID = "ses_child";
      // The server knows of the move once it refuses the session left behind.
      await vi.waitFor(() => expect(host.tool("mail_send")({}, call({ sessionID: "ses_a" }))).rejects.toThrow("one active"));
      expect(await system("ses_child")).toBe("");
    });

    it("is given by two terminals on one conversation only while they agree", async () => {
      const { system, attach } = await two();
      expect(await system("ses_b")).toBe("role B");
      attach("ses_b", "role C");
      await vi.waitFor(async () => expect(await system("ses_b")).toBe(""), { interval: 2 });
      stops.pop()?.();
      await vi.waitFor(async () => expect(await system("ses_b")).toBe("role B"), { interval: 2 });
      attach("ses_b", "role B");
      await until(() => expect(deck.requests("tools/list")).toHaveLength(5));
      expect(await system("ses_b")).toBe("role B");
    });

    it("is reported missing only to a terminal with a role whose requests pass no system hook", async () => {
      const { system, fire, first, a, b, attach } = await two();
      const missing = async (sessionID: string, boundary: typeof a.boundary) => {
        await fire("execute.after", { sessionID, status: "completed", result: { content: "ok" } });
        return boundary.mock.calls.pop();
      };
      await fire("model.request", { sessionID: "ses_a", kind: "title" });
      expect(await missing("ses_a", a.boundary)).toEqual(["ses_a", true, false]);
      for (const sessionID of ["ses_1", "ses_a"]) await fire("model.request", { sessionID, kind: "primary" });
      expect(await missing("ses_a", a.boundary)).toEqual(["ses_a", true, true]);
      expect(await missing("ses_1", first.boundary)).toEqual(["ses_1", true, false]);
      await system("ses_a");
      expect(await missing("ses_a", a.boundary)).toEqual(["ses_a", true, false]);
      // The hook ran, and the terminals disagree: left out on purpose.
      attach("ses_b", "role C");
      await vi.waitFor(async () => expect(await system("ses_b")).toBe(""), { interval: 2 });
      await fire("model.request", { sessionID: "ses_b", kind: "primary" });
      stops.pop()?.();
      await vi.waitFor(async () => expect(await missing("ses_b", b.boundary)).toEqual(["ses_b", true, false]), { interval: 2 });
    });

    it("changes with the terminal that takes a conversation over", async () => {
      const { system, attach } = await two();
      expect(await system("ses_b")).toBe("role B");
      stops.pop()?.();
      attach("ses_b", "role C");
      await vi.waitFor(async () => expect(await system("ses_b")).toBe("role C"), { interval: 2 });
      stops.pop()?.();
      attach("ses_b");
      await vi.waitFor(async () => expect(await system("ses_b")).toBe(""), { interval: 2 });
    });
  });

  describe("what a pane's library servers say about themselves", () => {
    /** Answers `initialize` per server: its instructions, or as `answers` says. */
    const says = (answers: Record<string, () => Answer | Promise<Answer>> = {}) =>
      deck.answer((request, greeting) => {
        if (request.method !== "initialize") return listing(MAIL_SEND);
        const name = String(greeting.library);
        return answers[name] ? answers[name]() : { result: { instructions: `Use ${name} first.\n- then rest` } };
      });
    const block = (...servers: [name: string, ...lines: string[]][]) => [
      "<mcp_instructions>",
      ...servers.flatMap(([name, ...lines]) => [
        `  <server name="${name}">`,
        "    Use tools from this server through `keepdeck_library_call`.",
        ...lines.map((line) => "    " + line),
        "  </server>",
      ]),
      "</mcp_instructions>",
    ].join("\n");
    const told = (name: string) => block([name, `Use ${name} first.`, "- then rest"]);
    const hello = (sessionID: string) => ({ sessionID, prompt: { text: "hello" } });
    /** Two terminals on one server, each with a library server of its own. */
    async function two() {
      const plugin = await setup();
      says();
      vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["alpha"]');
      const alpha = plugin.attach("ses_a");
      vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["bravo"]');
      const bravo = plugin.attach("ses_b");
      await until(() => expect(plugin.host.reload).toHaveBeenCalledTimes(3));
      await plugin.fire("prompt", hello("ses_a"));
      await plugin.fire("prompt", hello("ses_b"));
      return { ...plugin, alpha, bravo };
    }

    it("goes with every kind of request of that pane's conversation, the same each time", async () => {
      const { system } = await two();
      for (const request of ["context", "compaction", "generate", "context"]) {
        expect(await system("ses_a", request)).toBe(told("alpha"));
        expect(await system("ses_b", request)).toBe(told("bravo"));
      }
    });

    it("is left out where the tools cannot be used: not offered, no servers, or a subagent's own session", async () => {
      const { system } = await two();
      expect(await system("ses_a", "context", { keepdeck_mail_send: {} })).toBe("");
      expect(await system("ses_1")).toBe("");
      expect(await system("ses_child")).toBe("");
    });

    it("stays with a conversation the user left mid-turn, and does not follow them into the next", async () => {
      const { system, alpha, host } = await two();
      const text = await system("ses_a");
      alpha.current.sessionID = "ses_other";
      // The route reaches the server before a call is refused over it.
      await vi.waitFor(() => expect(host.tool("mail_send")({}, call({ sessionID: "ses_a" }))).rejects.toThrow("one active"));
      expect(await system("ses_a")).toBe(text);
      expect(await system("ses_b")).toBe(told("bravo"));
    });

    it("is not taken back by a terminal that returns and is still asking", async () => {
      const { system, attach, host } = await two();
      const text = await system("ses_b");
      stops.pop()?.();
      await until(() => expect(host.reload).toHaveBeenCalledTimes(4));
      expect(await system("ses_b")).toBe(text);
      let answer = (_: Answer) => {};
      says({ bravo: () => new Promise((resolve) => { answer = resolve; }) });
      attach("ses_b");
      await until(() => expect(host.reload).toHaveBeenCalledTimes(5));
      expect(await system("ses_b")).toBe(text);
      answer({ result: { instructions: "New words" } });
      await vi.waitFor(async () => expect(await system("ses_b")).toBe(block(["bravo", "New words"])), { interval: 2 });
    });

    it("names a server that fails or says nothing, and keeps what the others say", async () => {
      const { system, attach, fire } = await setup();
      says({ broken: () => ({ error: { message: "MCP server did not initialize" } }), silent: () => ({ result: {} }) });
      vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["broken","docs","silent"]');
      attach("ses_a");
      await vi.waitFor(() => expect(deck.requests("initialize")).toHaveLength(3));
      await fire("prompt", hello("ses_a"));
      expect(await system("ses_a")).toBe(block(["broken"], ["docs", "Use docs first.", "- then rest"], ["silent"]));
    });

    it("holds a terminal's first prompt for a slow server, but only so long and only once", async () => {
      const { system, attach, fire, host } = await setup();
      let answer = (_: Answer) => {};
      says({ slow: () => new Promise((resolve) => { answer = resolve; }) });
      vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["docs","slow"]');
      attach("ses_a");
      await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
      const waited = async () => {
        const from = performance.now();
        await fire("prompt", hello("ses_a"));
        return performance.now() - from;
      };
      expect(await waited()).toBeGreaterThan(1500);
      const docs: [string, ...string[]] = ["docs", "Use docs first.", "- then rest"];
      expect(await system("ses_a")).toBe(block(docs, ["slow"]));
      expect(await waited()).toBeLessThan(1000);
      answer({ result: { instructions: "At last" } });
      await vi.waitFor(async () => expect(await system("ses_a")).toBe(block(docs, ["slow", "At last"])), { interval: 2 });
    });

    it("reaches a conversation Native opens only after its prompt, from the first step on", async () => {
      const { system, attach, fire } = await setup();
      says({ docs: async () => { await settle(); return { result: { instructions: "Read me" } }; } });
      vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["docs"]');
      await fire("prompt", hello("ses_new"));
      const step = fire("experimental.step", { sessionID: "ses_new", first: true, messages: [] });
      attach("ses_new");
      await step;
      expect(await system("ses_new")).toBe(block(["docs", "Read me"]));
    });

    it("comes before the tools in library_list, and a server that fails keeps its error", async () => {
      const { host, attach } = await setup();
      deck.answer((request, greeting) => {
        if (!greeting.library) return listing(MAIL_SEND);
        if (greeting.library === "broken") return { error: { message: "gone" } };
        return request.method === "initialize" ? { result: { instructions: "Read me" } } : listing(TASK_LIST);
      });
      vi.stubEnv("OPENCODE_KEEPDECK_LIBRARY", '["broken","docs"]');
      const pane = attach("ses_a");
      await until(() => expect(host.reload).toHaveBeenCalledTimes(2));
      pane.get.mockResolvedValueOnce(running("library_list", "list", {}));
      const result = await host.tool("library_list")({}, call({ sessionID: "ses_a", id: "list" }));
      expect(isJsonRecord(result) && JSON.stringify(result.output)).toBe(JSON.stringify({ servers: [
        { server: "broken", error: "Cannot list tools for this server" },
        { server: "docs", instructions: "Read me", tools: [TASK_LIST] },
      ] }));
    });
  });
});
