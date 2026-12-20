import { describe, expect, it, vi } from "vitest";
import type { SpawnPlanInput, SpawnPlanOutput } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import manifest from "../manifest.json";
import { activateCodex } from "./index.testSupport";
import { CODEX_SERVICE, validateCodex } from "./service";

const cwd = "/fixture/project with spaces";
const deckSocket = { path: "/fixture/deck.sock", client: "fixture-private" };
const server = {
  name: "keepdeck", transport: "stdio" as const, deckSocket,
  command: "/fixture/keepdeck", args: [deckSocket.path, deckSocket.client],
};
const input: SpawnPlanInput = {
  cwd, cliVersion: "0.179.0", paneId: "pane",
  workspace: { id: "ws-1", instance: "workspace-instance-1" },
  mcp: { servers: [server] },
};
const direct: SpawnPlanOutput = {
  command: "codex", args: ["--no-daemon", "-c", "hooks.SessionStart=[]", ...server.args],
  env: [["FIXTURE", "private"]],
};

function setup(ok = true, resource: string | null = "/fixture folder/hook") {
  const stored = { sharedServer: true };
  const runOnce = vi.fn(async () => ({ ran: true, ok, said: "" }));
  const { hooks } = activateCodex(resource, undefined, stored, { runOnce });
  return { connect: present(hooks["service.connect"], "service.connect"), stored, runOnce };
}

describe("shared Codex app-server", () => {
  it("stops incompatible local launches with an actionable explanation", async () => {
    const { connect, stored, runOnce } = setup();
    const validate = validateCodex({ settings: { read: async () => stored } });
    stored.sharedServer = false;
    await expect(validate(input)).rejects.toThrow("Enable Share a local server");
    await expect(connect(input, direct)).rejects.toThrow("Enable Share a local server");
    const remote = { ...input, target: { kind: "nativeServer" as const, endpoint: "wss://server" } };
    await expect(validate(remote)).resolves.toBeUndefined();
    expect(await connect(remote, direct)).toBeNull();
    stored.sharedServer = true;
    for (const cliVersion of [undefined, "unknown", "0.179invalid", "0.156.0", "0.178.0", "1.0.0"]) {
      await expect(connect({ ...input, cliVersion }, direct)).rejects.toThrow("native Codex 0.179.0");
    }
    for (const override of [
      { mcp: undefined },
      { mcp: { servers: [{ ...server, deckSocket: { path: deckSocket.path } }] } },
      { mcp: { servers: [{ ...server, command: "keepdeck" }] } },
    ]) {
      await expect(connect({ ...input, ...override }, direct)).rejects.toThrow("tool socket");
    }
    const extra = { ...input, mcp: { servers: [server, { ...server, name: "library" }] } };
    await expect(validate(extra)).rejects.toThrow("additional MCP");
    await expect(connect(extra, direct)).rejects.toThrow("additional MCP");
    await expect(connect(input, { ...direct, command: "wrapper" })).rejects.toThrow("incompatible");
    expect(runOnce).not.toHaveBeenCalled();
    await expect(setup(false).connect(input, direct)).rejects.toThrow("native Codex executable");
    expect(await setup(true, null).connect(input, direct)).not.toBeNull();
    runOnce.mockRejectedValueOnce(new Error("worker unavailable"));
    await expect(connect(input, direct)).rejects.toThrow("worker unavailable");
  });

  it("keeps explicit YOLO on the requesting terminal and refuses unsupported remote resume", async () => {
    const { connect, runOnce } = setup();
    const requested = { ...input, yolo: true };
    const prepared = { ...direct, yolo: true };
    await expect(connect(requested, direct)).rejects.toThrow("incompatible");
    await expect(connect(input, prepared)).rejects.toThrow("incompatible");
    await expect(connect(requested, { ...prepared, args: ["resume", "old"] })).rejects.toThrow("Turn off YOLO");
    expect(runOnce).not.toHaveBeenCalled();
    const ordinary = present(await connect(input, direct), "ordinary");
    for (const args of [[], ["fork", "source"]]) {
      const plan = present(await connect(requested, { ...prepared, args }, [{ name: "tool" }]), "YOLO");
      expect(plan.service).toEqual(ordinary.service);
      expect(plan.env).toContainEqual(["KEEPDECK_CODEX_PANE", JSON.stringify({ deck: deckSocket, yolo: true })]);
    }
    expect(await connect(input, direct)).toEqual(ordinary);
  });

  it("refuses an incompatible saved tool interface before trying to start Codex", async () => {
    const { connect, runOnce } = setup(false);
    const prepared = { ...direct, args: [...direct.args, "resume", "old"] };
    await expect(connect(input, prepared)).rejects.toThrow("catalog to load");
    expect(runOnce).not.toHaveBeenCalled();
    await expect(connect(input, prepared, [{ name: "new" }])).rejects.toThrow("saved KeepDeck tool catalog");
    expect(runOnce).toHaveBeenCalledOnce();
    expect(prepared.args).toEqual([...direct.args, "resume", "old"]);
  });

  it("uses the same server recipe across directories by default", async () => {
    const { connect, stored } = setup();
    Reflect.deleteProperty(stored, "sharedServer");
    const a = present(await connect(input, direct), "plan");
    const b = present(await connect({ ...input, cwd: "/different" }, direct), "plan");
    expect(a.service).toEqual(b.service);
    expect(a.service).toEqual({ ...CODEX_SERVICE, clientFlag: "--remote", clientArgIndex: 2 });
    expect(CODEX_SERVICE).not.toHaveProperty("clientFlag");
    expect(b.args).toContain("/different");
  });

  it.each([[], ["resume", "fixture-id"], ["fork", "fixture-id"]].map((tail) => ({ tail })))(
    "keeps credentials and normal client arguments on the PTY for $tail",
    async ({ tail }) => {
      const { connect, runOnce } = setup();
      const prepared = { ...direct, args: [...direct.args, ...tail] };
      const args = ["--plugin-worker", "keepdeck.codex"];
      const tools = [{ name: "test", description: "Test", inputSchema: {} }];
      const plan = present(await connect(input, prepared, tools), "plan");
      expect(runOnce).toHaveBeenCalledWith(expect.objectContaining({
        command: server.command, args: [...args, "--check", ...tail, ...(tail.length ? [JSON.stringify(tools)] : [])],
      }));
      expect(plan).toEqual({
        service: {
          key: "codex-0.179.0", command: "codex", args: ["app-server", "--listen"],
          env: [], inheritEnv: ["CODEX_HOME"],
          ready: {
            kind: "unixSocket",
            prefix: "unix://",
            probe: {
              kind: "webSocket",
              method: "initialize",
              params: JSON.stringify({ clientInfo: { name: "keepdeck", title: "KeepDeck", version: manifest.version } }),
              resultField: "userAgent",
              then: "initialized",
            },
          },
          clientFlag: "--remote", clientArgIndex: args.length,
        },
        command: server.command,
        args: [...args, "--cd", cwd, ...tail],
        env: [...direct.env, ["KEEPDECK_CODEX_PANE", JSON.stringify({ deck: deckSocket })]],
      });
      expect(prepared.args).toEqual([...direct.args, ...tail]);
    },
  );
});
