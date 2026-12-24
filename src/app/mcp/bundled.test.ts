import { beforeEach, describe, expect, it, vi } from "vitest";
import { isDeckServer } from "@keepdeck/plugin-api";
import type { McpConnection } from "../../ipc/mcp";
import {
  KEEPDECK_MCP_SERVER,
  keepdeckServer,
  type KeepdeckServerDeps,
  type McpContributionTarget,
} from "./bundled";

const invocation: McpConnection = {
  command: "/Applications/KeepDeck.app/Contents/MacOS/keepdeck",
  args: ["--mcp-shim", "/home/.config/keepdeck/mcp/mcp.sock"],
};

const target: McpContributionTarget = {
  agentType: "claude",
  cwd: "/repo",
  workspaceId: "ws-1",
  client: "pane-secret",
};

let socket: string | null;

beforeEach(() => {
  socket = "/home/.config/keepdeck/mcp/mcp.sock";
});

/** The server over the status as the tests move it. */
const server = (connection: KeepdeckServerDeps["connection"] = async () => invocation) =>
  keepdeckServer({ socket: () => socket, connection });

describe("KeepDeck's own server as a bundled contributor", () => {
  it("renders the backend's invocation verbatim — it never rebuilds one", async () => {
    // The shim flag and the socket path have one home, on the Rust side. A
    // second derivation here would drift the day either changes.
    const contributor = server();

    expect(await contributor.contribute(target)).toEqual({
      name: KEEPDECK_MCP_SERVER,
      transport: "stdio",
      command: invocation.command,
      args: invocation.args,
      envPassthrough: ["KEEPDECK_BRIDGE"],
      deckSocket: { path: "/home/.config/keepdeck/mcp/mcp.sock", client: "pane-secret" },
    });
    expect(contributor.name).toBe(KEEPDECK_MCP_SERVER);
  });

  it("names the confirmed socket and the pane's secret for a plugin that dials it itself", async () => {
    // The direct way in must name the same pane as the shim's: the socket the
    // transport confirmed, and the secret this pane was asked for.
    socket = "/tmp/kd-other/mcp.sock";
    const spec = await server().contribute({ ...target, client: "pane-7-secret" });

    expect(spec?.transport === "stdio" && spec.deckSocket).toEqual({
      path: "/tmp/kd-other/mcp.sock",
      client: "pane-7-secret",
    });
  });

  it("contributes NOTHING to a pane without a bridge", async () => {
    // Nothing in such a pane could say whose it is: the deck would refuse its
    // every call, and the CLI would show a broken server.
    const connection = vi.fn(async () => invocation);

    expect(await server(connection).contribute({ ...target, client: null })).toBeNull();
    expect(connection).not.toHaveBeenCalled();
  });

  it("contributes NOTHING while the transport is not confirmed up", async () => {
    // The gate is the confirmed socket: a pane handed a def for a socket that
    // is down spends its startup failing to connect and shows a broken server
    // instead of no server.
    socket = null;
    const connection = vi.fn(async () => invocation);
    const contributor = server(connection);

    expect(await contributor.contribute(target)).toBeNull();
    // And it does not even ask the backend how to connect.
    expect(connection).not.toHaveBeenCalled();
  });

  it("writes no secret where a process list or another pane's config could show it", async () => {
    // The command is one for every pane: a CLI that reads its servers from a
    // file in its folder has one file for all the panes there. Which pane a
    // shim serves it reads from the variable the spec asks to be passed on.
    const [one, two] = await Promise.all(
      ["pane-3-secret", "pane-4-secret"].map((client) => server().contribute({ ...target, client })),
    );
    if (!one || !two || !isDeckServer(one) || !isDeckServer(two)) throw new Error("no server");
    const { deckSocket: _one, ...first } = one;
    const { deckSocket: _two, ...second } = two;

    expect(first).toEqual(second);
    expect(JSON.stringify(first)).not.toContain("secret");
  });

  it("does not remember a failure — the next pane may still get served", async () => {
    // Refusing forever because one call failed would need an app restart to
    // recover, for a transport that is otherwise perfectly up.
    const connection = vi
      .fn<() => Promise<McpConnection>>()
      .mockRejectedValueOnce(new Error("no home directory"))
      .mockResolvedValue(invocation);
    const contributor = server(connection);

    expect(await contributor.contribute(target)).toBeNull();
    expect((await contributor.contribute(target))?.name).toBe(KEEPDECK_MCP_SERVER);
  });

  it("describes itself from the same fact it contributes from", () => {
    // The panel's row and a pane's def must never disagree: one contributor
    // answers both, from the confirmed socket. Up, it is handed to each pane
    // with that pane's own secret, so there is no one command to show.
    expect(server().describe()).toBe("perPane");
    socket = null;
    expect(server().describe()).toBe("pending");
  });
});
