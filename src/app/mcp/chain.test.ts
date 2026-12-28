import { createCommandRegistry } from "../commands/registry";
import { describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/log", () => ({
  log: { warn: vi.fn() },
}));

import { CALLER_REFUSED } from "../../domain/mcp";
import type { McpRequest } from "../../ipc/mcpBridge";
import { mcpRefusalText } from "../../presentation/mcpWords";
import { createMcpService } from ".";

/**
 * The webview chain assembled through its one front door — createMcpService,
 * exactly what runtime.ts holds — against fake bridge ports. Each unit is
 * tested on its own; this pins that the seams actually compose: transport
 * ids and JSON-RPC ids travel independently, and notifications cross under
 * the transport's id-0 sentinel without a reply.
 */
describe("mcp webview chain", () => {
  /** The deck holds pane-1; any other pane has left it. */
  const identify = ({ pane }: { pane: string }) =>
    pane === "pane-1" ? { id: pane, workspaceId: "ws-1", label: "Claude 1" } : null;

  function chain() {
    const registry = createCommandRegistry();
    const run = vi.fn((args: Record<string, unknown>) => ({ switched: args.workspace }));
    registry.register({
      id: "workspace.switch",
      title: "Switch to a workspace",
      args: [
        { name: "workspace", type: "string", required: true, description: "Name" },
      ],
      run,
    });
    let deliver: ((request: McpRequest) => void) | null = null;
    const respond = vi.fn((_id: number, _reply: string) => Promise.resolve());
    createMcpService(
      {
        registry,
        transport: {
          enable: vi.fn(() => Promise.resolve("/sock")),
          disable: vi.fn(() => Promise.resolve()),
        },
        pumpPorts: {
          subscribe(handler) {
            deliver = handler;
            return Promise.resolve(() => {});
          },
          respond,
        },
        library: { serversFor: async () => [] },
        identitySource: () =>
          Promise.resolve({ name: "KeepDeck", version: "1.0.0" }),
        identify,
      },
    );
    return {
      registry,
      run,
      respond,
      request: (id: number, line: string, pane = "pane-1") => deliver?.({ id, line, pane }),
    };
  }

  const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

  it("keeps request bodies and diagnostics out of the audit trail and listeners", async () => {
    const c = chain();
    const marker = "private-draft-8b107";
    const seen: unknown[] = [];
    c.registry.onDidExecute((entry) => seen.push(entry));
    const call = (id: number, args: Record<string, unknown>) => c.request(id, JSON.stringify({
      jsonrpc: "2.0", id, method: "tools/call",
      params: { name: "workspace_switch", arguments: args },
    }));
    await flush();
    call(1, { workspace: marker });
    call(2, { [marker]: marker });
    c.run.mockImplementationOnce(() => { throw new Error(marker); });
    call(3, { workspace: marker });
    await flush();
    expect(c.respond).toHaveBeenCalledTimes(3);
    expect(seen).toEqual(c.registry.journal());
    expect(seen).toEqual(expect.arrayContaining([
      expect.objectContaining({ outcome: "ok" }),
      expect.objectContaining({ errorCode: "invalid-args" }),
      expect.objectContaining({ errorCode: "failed" }),
    ]));
    expect(JSON.stringify(seen)).not.toContain(marker);
    for (const [id, reply] of c.respond.mock.calls) {
      if (id !== 1) expect(reply).not.toContain(marker);
    }
  });

  it("serves a full session: initialize, initialized, list, call", async () => {
    const c = chain();
    await flush();

    c.request(1, '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}');
    // Transport id 0 = the bridge's "no reply expected" sentinel — the Rust
    // side sends notifications exactly this way and parks nothing for them.
    c.request(0, '{"jsonrpc":"2.0","method":"notifications/initialized"}');
    c.request(3, '{"jsonrpc":"2.0","id":2,"method":"tools/list"}');
    c.request(
      4,
      '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"workspace_switch","arguments":{"workspace":"api"}}}',
    );
    await flush();

    // Three replies for four lines: the notification crossed silently.
    expect(c.respond).toHaveBeenCalledTimes(3);
    const byTransport = new Map(
      c.respond.mock.calls.map(([id, reply]) => [id, JSON.parse(reply)]),
    );
    // The fetched identity, by its distinguishing field — the fallback is
    // {version: "unknown"}, so this fails if the fetch never landed.
    expect(byTransport.get(1)?.result.serverInfo.version).toBe("1.0.0");
    expect(byTransport.get(3)?.result.tools[0].name).toBe("workspace_switch");
    const call = byTransport.get(4);
    expect(call?.id).toBe(3); // JSON-RPC id, not the transport's 4
    expect(JSON.parse(call?.result.content[0].text)).toEqual({ switched: "api" });

    // And the registry journaled the pane the door admitted.
    const journal = c.registry.journal();
    expect(journal[journal.length - 1]?.source).toEqual({
      kind: "external",
      client: "mcp",
      pane: { id: "pane-1", workspaceId: "ws-1" },
    });
  });

  it("a pane that left the deck while its call crossed is refused, and nothing runs", async () => {
    const c = chain();
    await flush();
    c.request(
      5,
      '{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"workspace_switch","arguments":{"workspace":"api"}}}',
      "pane-gone-meanwhile",
    );
    await flush();

    const reply = JSON.parse(c.respond.mock.calls[0]?.[1] ?? "{}");
    expect(reply.id).toBe(9);
    expect(reply.error.code).toBe(CALLER_REFUSED);
    expect(reply.error.data).toEqual({ reason: "pane-gone" });
    expect(reply.error.message).toBe(mcpRefusalText("pane-gone"));
    expect(c.run).not.toHaveBeenCalled();
    expect(c.registry.journal()).toEqual([]);

    // Its session is gone with it: an initialize is refused the same way.
    c.request(6, '{"jsonrpc":"2.0","id":10,"method":"initialize","params":{}}', "pane-gone-meanwhile");
    await flush();
    const opened = JSON.parse(c.respond.mock.calls[1]?.[1] ?? "{}");
    expect(opened.id).toBe(10);
    expect(opened.error.data).toEqual({ reason: "pane-gone" });
    expect(opened.result).toBeUndefined();
  });

  it("a validation failure crosses as invalid-params with the right ids", async () => {
    const c = chain();
    await flush();
    c.request(
      7,
      '{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"workspace_switch","arguments":{"workspace":5}}}',
    );
    await flush();
    const [transportId, reply] = c.respond.mock.calls[0];
    expect(transportId).toBe(7);
    const parsed = JSON.parse(reply);
    expect(parsed.id).toBe(11);
    expect(parsed.error.code).toBe(-32602);
    expect(parsed.error.message).toContain("workspace");
  });
});
