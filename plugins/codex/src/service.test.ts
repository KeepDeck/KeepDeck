import { describe, expect, it, vi } from "vitest";
import type { SpawnPlanInput, SpawnPlanOutput } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import manifest from "../manifest.json";
import { activateCodex } from "./index.testSupport";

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
  it("keeps the normal plan on opt-out or an incompatible probe", async () => {
    const { connect, stored, runOnce } = setup();
    stored.sharedServer = false;
    expect(await connect(input, direct)).toBeNull();
    stored.sharedServer = true;
    for (const cliVersion of [undefined, "unknown", "0.179invalid", "0.156.0", "0.178.0", "1.0.0"]) {
      expect(await connect({ ...input, cliVersion }, direct)).toBeNull();
    }
    for (const override of [
      { yolo: true }, { mcp: undefined },
      { mcp: { servers: [{ ...server, deckSocket: { path: deckSocket.path } }] } },
      { mcp: { servers: [server, { ...server, name: "library" }] } },
    ]) {
      expect(await connect({ ...input, ...override }, direct)).toBeNull();
    }
    expect(runOnce).not.toHaveBeenCalled();
    expect(await setup(false).connect(input, direct)).toBeNull();
    expect(await setup(true, null).connect(input, direct)).not.toBeNull();
    runOnce.mockRejectedValueOnce(new Error("worker unavailable"));
    expect(await connect(input, direct)).toBeNull();
  });

  it("preserves the original continuation when the saved tool interface is incompatible", async () => {
    const { connect, runOnce } = setup(false);
    const prepared = { ...direct, args: [...direct.args, "resume", "old"] };
    expect(await connect(input, prepared)).toBeNull();
    expect(runOnce).not.toHaveBeenCalled();
    expect(await connect(input, prepared, [{ name: "new" }])).toBeNull();
    expect(runOnce).toHaveBeenCalledOnce();
    expect(prepared.args).toEqual([...direct.args, "resume", "old"]);
  });

  it("uses the same server recipe across directories by default", async () => {
    const { connect, stored } = setup();
    Reflect.deleteProperty(stored, "sharedServer");
    const a = present(await connect(input, direct), "plan");
    const b = present(await connect({ ...input, cwd: "/different" }, direct), "plan");
    expect(a.service).toEqual(b.service);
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
