import { describe, expect, it, vi } from "vitest";
import type { CommandInfo } from "../commands";
import codes from "./codes.json";
import { CALLER_REFUSED } from "./jsonrpc";
import {
  MCP_PROTOCOL_VERSION,
  handleMcpLine,
  readMcpReply,
  toolNameOf,
  type McpBound,
  type McpCommandPort,
} from "./protocol";

const IDENTITY = () => ({ name: "KeepDeck", version: "1.2.3" });

/** The pane the socket door admitted every line here for. */
const CALLER = { pane: "pane-1" };

const answer = (p: McpCommandPort, line: string) => handleMcpLine(p, IDENTITY, line, CALLER).then(readMcpReply);

const SPAWN: CommandInfo = {
  id: "agent.spawn",
  title: "Spawn an agent in a workspace",
  args: [
    { name: "workspace", type: "string", required: true, description: "Target" },
    { name: "task", type: "string", description: "Initial prompt" },
  ],
};
const CLOSE: CommandInfo = {
  id: "agent.close",
  title: "Close an agent pane",
  args: [],
};

/** A port over SPAWN and CLOSE whose every caller is bound, its commands
 * answering with a pane id — the two spies say what was asked of it. */
function port(list = [SPAWN, CLOSE]): McpCommandPort & {
  bind: ReturnType<typeof vi.fn<McpCommandPort["bind"]>>;
  execute: ReturnType<typeof vi.fn<McpBound["execute"]>>;
} {
  const execute = vi.fn<McpBound["execute"]>(
    () => Promise.resolve({ ok: true, value: { paneId: "p1" } }),
  );
  const bind = vi.fn<McpCommandPort["bind"]>(() => ({ list: () => list, execute }));
  return { bind, execute };
}

const request = (id: number, method: string, params?: unknown) =>
  JSON.stringify({ jsonrpc: "2.0", id, method, ...(params ? { params } : {}) });

const parse = async (reply: Promise<string | null>) =>
  JSON.parse((await reply) ?? "null");

describe("handleMcpLine — session plumbing", () => {
  it("initialize reports identity and echoes a supported revision", async () => {
    const reply = await parse(
      answer(port(), request(1, "initialize", {
        protocolVersion: MCP_PROTOCOL_VERSION,
      })),
    );
    expect(reply.id).toBe(1);
    expect(reply.result.protocolVersion).toBe(MCP_PROTOCOL_VERSION);
    expect(reply.result.serverInfo).toEqual({ name: "KeepDeck", version: "1.2.3" });
    expect(reply.result.capabilities.tools).toEqual({ listChanged: false });
  });

  it("initialize never claims a revision the projection does not implement", async () => {
    // Spec MUST: echo the requested version only if supported, else answer
    // with one the server supports. 2025-03-26 requires batching this
    // projection refuses, so claiming it would be a lie.
    const requested = await parse(
      answer(port(), request(1, "initialize", {
        protocolVersion: "2025-03-26",
      })),
    );
    expect(requested.result.protocolVersion).toBe(MCP_PROTOCOL_VERSION);
    const omitted = await parse(answer(port(), request(1, "initialize")));
    expect(omitted.result.protocolVersion).toBe(MCP_PROTOCOL_VERSION);
  });

  it("notifications are consumed silently, known or not", async () => {
    const initialized = JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" });
    await expect(answer(port(), initialized)).resolves.toBeNull();
    const unknown = JSON.stringify({ jsonrpc: "2.0", method: "notifications/whatever" });
    await expect(answer(port(), unknown)).resolves.toBeNull();
  });

  it("ping pongs", async () => {
    const reply = await parse(answer(port(), request(2, "ping")));
    expect(reply.result).toEqual({});
  });

  it("garbage is answered as a failed request, not silence", async () => {
    const reply = await parse(answer(port(),"not json"));
    expect(reply.id).toBeNull();
    expect(reply.error.code).toBe(-32700);
  });

  it("rejects an invalid id before binding a caller", async () => {
    const commands = port();
    const reply = await parse(answer(commands, request(1.5, "tools/list")));
    expect(reply.id).toBeNull();
    expect(reply.error.code).toBe(-32600);
    expect(commands.bind).not.toHaveBeenCalled();
  });

  it("an unknown method with an id gets method-not-found", async () => {
    const reply = await parse(answer(port(), request(3, "resources/list")));
    expect(reply.error.code).toBe(-32601);
  });
});

describe("handleMcpLine — tools", () => {
  it("tools/list projects dot ids to underscore names with schemas", async () => {
    const reply = await parse(answer(port(), request(4, "tools/list")));
    const [spawn, close] = reply.result.tools;
    expect(spawn.name).toBe("agent_spawn");
    expect(spawn.description).toBe(SPAWN.title);
    expect(spawn.inputSchema).toEqual({
      type: "object",
      additionalProperties: false,
      properties: {
        workspace: { type: "string", description: "Target" },
        task: { type: "string", description: "Initial prompt" },
      },
      required: ["workspace"],
    });
    // No required args → no required key at all (an empty array is noise).
    expect(close.inputSchema).toEqual({ type: "object", properties: {}, additionalProperties: false });
  });

  it("tools/call executes the projected command and returns its value", async () => {
    const p = port();
    const reply = await parse(
      answer(p, request(5, "tools/call", {
        name: "agent_spawn",
        arguments: { workspace: "api" },
      })),
    );
    expect(p.bind).toHaveBeenCalledWith(CALLER);
    expect(p.execute).toHaveBeenCalledWith("agent.spawn", { workspace: "api" });
    expect(reply.result.isError).toBe(false);
    expect(JSON.parse(reply.result.content[0].text)).toEqual({ paneId: "p1" });
  });

  it("a command that ran and failed is a tool result, not a protocol error", async () => {
    const p = port();
    p.execute.mockResolvedValueOnce({
      ok: false,
      error: { code: "failed", message: "no active workspace" },
    });
    const reply = await parse(
      answer(p, request(6, "tools/call", { name: "agent_spawn" })),
    );
    expect(reply.error).toBeUndefined();
    expect(reply.result.isError).toBe(true);
    expect(reply.result.content[0].text).toBe("no active workspace");
  });

  it("argument problems surface as invalid-params protocol errors", async () => {
    const p = port();
    p.execute.mockResolvedValueOnce({
      ok: false,
      error: { code: "invalid-args", message: 'missing required argument "workspace"' },
    });
    const reply = await parse(
      answer(p, request(7, "tools/call", { name: "agent_spawn" })),
    );
    expect(reply.error.code).toBe(-32602);
    expect(reply.error.message).toContain("workspace");
  });

  it("an unknown tool is refused without touching the registry", async () => {
    const p = port();
    const reply = await parse(
      answer(p, request(8, "tools/call", { name: "no_such" })),
    );
    expect(reply.error.code).toBe(-32602);
    expect(p.execute).not.toHaveBeenCalled();
  });

  it("offers no plugin's command, and refuses one called by name, saying whose it is", async () => {
    const LISTEN: CommandInfo = { id: "keepdeck.voice.listen", title: "Start listening", args: [], plugin: "keepdeck.voice" };
    const p = port([SPAWN, LISTEN, CLOSE]);
    const listed = await parse(answer(p, request(20, "tools/list")));
    expect(listed.result.tools.map((tool: { name: string }) => tool.name)).toEqual(["agent_spawn", "agent_close"]);
    const called = await parse(answer(p, request(21, "tools/call", { name: "keepdeck_voice_listen" })));
    expect(called.error.code).toBe(-32602);
    expect(called.error.message).toBe(
      '"keepdeck_voice_listen" is the keepdeck.voice plugin\'s command — a plugin\'s command acts for the person, and is not offered to agents',
    );
    expect(p.execute).not.toHaveBeenCalled();
  });

  it("a throwing port is an internal error, not silence", async () => {
    const p = port();
    p.execute.mockImplementationOnce(() => {
      throw new Error("port exploded");
    });
    const reply = await parse(
      answer(p, request(10, "tools/call", { name: "agent_spawn" })),
    );
    expect(reply.id).toBe(10);
    expect(reply.error.code).toBe(-32603);
    expect(reply.error.message).not.toContain("port exploded");
  });

  it("every wire reply is one line — the framing is newline-delimited", async () => {
    // A line break inside what a tool answers, or in why it was refused, is
    // escaped by the envelope. Guards the framing against a refactor that
    // builds the reply by concatenation.
    const p = port();
    const words = "first line\nsecond line";
    p.execute.mockResolvedValueOnce({ ok: true, value: { body: words } });
    const told = await answer(p, request(11, "tools/call", { name: "agent_spawn" }));
    p.execute.mockResolvedValueOnce({ ok: false, error: { code: "failed", message: words } });
    const refused = await answer(p, request(22, "tools/call", { name: "agent_spawn" }));
    for (const raw of [told, refused]) {
      expect(raw).toContain("second line");
      expect(raw).not.toContain("\n");
    }
  });

  it("answers in JSON without a line break of its own, which reads back as what the tool gave", async () => {
    const p = port();
    const value = { count: 1, tasks: [{ id: "task-1", labels: ["docs", "ui"], more: { comments: 2 } }] };
    p.execute.mockResolvedValueOnce({ ok: true, value });
    const { text } = (await parse(answer(p, request(23, "tools/call", { name: "agent_spawn" })))).result.content[0];
    expect(text).not.toContain("\n");
    expect(JSON.parse(text)).toEqual(value);
  });

  it("a caller the port refuses is refused every request, as the socket door refuses, with its own reason", async () => {
    // Not tool calls alone: a pane that left the deck has no session to
    // initialize, ping or list tools for either.
    const p = port();
    p.bind.mockReturnValue({ refused: "pane-gone", message: "the pane has closed" });
    const asks = [
      request(12, "initialize", {}),
      request(13, "ping"),
      request(14, "tools/list"),
      request(15, "tools/call", { name: "agent_spawn" }),
    ];
    for (const [at, ask] of asks.entries()) {
      const reply = await parse(answer(p, ask));
      expect(reply.id).toBe(12 + at);
      expect(reply.error).toEqual({ code: CALLER_REFUSED, message: "the pane has closed", data: { reason: "pane-gone" } });
      expect(reply.result).toBeUndefined();
    }
    expect(p.execute).not.toHaveBeenCalled();
    // A notification is still answered by nothing at all.
    expect(await answer(p, JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }))).toBeNull();
  });

  it("refuses with the code the socket door uses — the file Rust mirrors against too", () => {
    // src-tauri/src/mcp/bridge.rs asserts its constant against the same file.
    expect(CALLER_REFUSED).toBe(codes.CALLER_REFUSED);
  });

  it("non-object arguments are refused before execution", async () => {
    const p = port();
    const reply = await parse(
      answer(p, request(9, "tools/call", {
        name: "agent_spawn",
        arguments: [1, 2],
      })),
    );
    expect(reply.error.code).toBe(-32602);
    expect(p.execute).not.toHaveBeenCalled();
  });
});

describe("toolNameOf", () => {
  it("flattens every namespace dot", () => {
    expect(toolNameOf("keepdeck.run.launch")).toBe("keepdeck_run_launch");
  });
});
