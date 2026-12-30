import { statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it, vi } from "vitest";
import type { AgentContribution, SpawnPlanInput, SpawnPlanOutput } from "@keepdeck/plugin-api";
import {
  fakeOpencode,
  fakeOpencodeSettings,
  v1Session,
  v2Session,
  type FakeOpencodeOptions,
} from "./fakeOpencode.test-support";
import { decodeDeckSocket, DECK_SOCKET_ENV } from "../resources/keepdeck-plugin/deck-socket.js";
import { registerOpencode, type OpencodePorts } from "./register";
import { OPENCODE_SESSION_ENV } from "./opening";
import { present } from "@keepdeck/plugin-api/testing";

/** This plugin's real resources, which the fake below answers from. */
const RESOURCES = join(__dirname, "..", "resources");

/** Register against typed fake ports; returns the registered agent. A
 * service a test does not fake rejects, the way a missing capability does.
 *
 * `resourcesRoot` is where the bundle's resources appear to live. The fake
 * answers the way the host does (src-tauri plugins_fs.rs
 * plugin_resource_path): a path only for a FILE that really ships, null for a
 * directory or anything missing — a fake answering every name hid a plugin
 * that asked for a directory. Null means nothing resolves, as on a broken
 * install. */
type Services = OpencodePorts["services"];
function activate(
  resourcesRoot: string | null,
  services: { [K in keyof Services]?: Partial<Services[K]> } = {},
  stored: Record<string, unknown> = {},
  client: "opencode" | "opencode-native" = "opencode",
): AgentContribution {
  let agent: AgentContribution | undefined;
  const absent = (what: string) => async (): Promise<never> => {
    throw new Error(`${what} is not available here`);
  };
  const ports: OpencodePorts = {
    settings: fakeOpencodeSettings(stored),
    agents: { register: (a: AgentContribution) => ((agent = a), { dispose() {} }) },
    resources: {
      path: async (name: string) => {
        if (resourcesRoot === null) return null;
        const shipped = statSync(join(RESOURCES, name), { throwIfNoEntry: false });
        return shipped?.isFile() ? `${resourcesRoot}/${name}` : null;
      },
    },
    log: { info() {}, warn() {}, error() {} },
    // The plugin's own directory per workspace — a path, nothing on disk:
    // what is built there goes through fsWrite, which a test fakes.
    workspaces: { dir: async (workspace) => `/pw/keepdeck.opencode/${workspace.id}` },
    services: {
      sessions: { spawn: absent("sessions"), ...services.sessions },
      fs: { readFile: absent("fs"), readDir: absent("fs"), ...services.fs },
      fsWrite: {
        writeFile: absent("fsWrite"),
        copyDir: absent("fsWrite"),
        remove: absent("fsWrite"),
        move: absent("fsWrite"),
        ...services.fsWrite,
      },
      sqlite: { query: absent("sqlite"), ...services.sqlite },
      exec: { runOnce: absent("exec"), ...services.exec },
      env: { get: absent("env"), ...services.env },
    },
  };
  registerOpencode(ports, { client, label: "OpenCode" });
  if (!agent) throw new Error("plugin registered no agent");
  return agent;
}

/** A source session with a real opencode id shape: the fork remints it. */
const SRC = "ses_0db9e24cbffej1WlbsRKynAHf3";

/** The host's services over a fake opencode holding SRC — of 1.x unless
 * told otherwise (fakeOpencode.test-support.ts). */
const opencodeServices = (options: Partial<FakeOpencodeOptions> = {}) => {
  const generation = options.generation ?? 1;
  const session = generation === 1 ? v1Session(SRC, "/src") : v2Session(SRC, "/src");
  return fakeOpencode({ generation, sessions: { [SRC]: session }, ...options }).ports.services;
};

const output = (): SpawnPlanOutput => ({
  command: "opencode",
  args: [],
  env: [],
});

const input = {
  paneId: "pane-3",
  workspace: { id: "ws-1", instance: "workspace-instance-1" },
  cwd: "/repo",
};

const connected = {
  ...input,
  mcp: { servers: [{
    name: "keepdeck", transport: "stdio" as const, command: "/bin/keepdeck", args: [],
    deckSocket: { path: "/fixture/socket", client: "client-secret" },
  }] },
};

describe("shared OpenCode server", () => {
  const direct = {
    command: "opencode",
    args: [],
    env: [
      ["OPENCODE_CONFIG_CONTENT", '{"plugin":["/fixture/keepdeck-plugin"],"experimental":{"location_idle_timeout":false}}'],
      [DECK_SOCKET_ENV, '{"path":"/fixture/socket","client":"client-secret"}'],
    ] as [string, string][],
  };
  const shared = (agent: AgentContribution) => (launch: { cwd: string; cliVersion?: string }) =>
    present(agent.hooks["service.connect"], "service.connect")({ ...connected, ...launch }, direct);
  const service = {
    key: "opencode-2.6.4",
    command: "opencode",
    args: ["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"],
    env: [direct.env[0]],
    channelEnv: "OPENCODE_KEEPDECK_CHANNEL",
    inheritEnv: ["OPENCODE_CONFIG_DIR", "OPENCODE_CONFIG", "OPENCODE_DB", "OPENCODE_DISABLE_CHANNEL_DB"],
    ready: { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
    clientFlag: "--server",
  };

  it("requires a supported terminal and preserves the direct plan's conversation and credentials", async () => {
    const stored: Record<string, unknown> = {};
    const agent = activate(null, {}, stored);
    const plan = shared(agent);
    const launch = { cwd: "/repo", cliVersion: "opencode v2.6.4" };
    expect(await plan(launch)).toEqual({ service, args: [] });
    stored.sharedServer = false;
    await expect(plan(launch)).rejects.toThrow("Enable Share");
    stored.sharedServer = true;
    for (const cliVersion of [undefined, "unknown", "2.6.3", "3.0.0"]) {
      await expect(plan({ ...launch, cliVersion })).rejects.toThrow("OpenCode");
    }
    expect(await plan(launch)).toEqual({ service, args: [] });
    const connect = present(agent.hooks["service.connect"], "service.connect");
    await expect(connect({ ...connected, ...launch }, { ...direct, env: [] })).rejects.toThrow("plugin");
    await expect(connect({ ...connected, ...launch, mcp: { servers: [
      ...connected.mcp.servers,
      { name: "extra", transport: "stdio", command: "external", args: [] },
    ] } }, direct)).rejects.toThrow("additional MCP");
    const resumed = await connect({ ...connected, ...launch }, { ...direct, args: ["-s", SRC] });
    expect(resumed).toEqual({ service, args: ["-s", SRC] });
    expect(JSON.stringify(resumed)).not.toContain("client-secret");
    expect((await plan({ ...launch, cliVersion: "2.6.5" }))?.service.key).not.toBe(service.key);
  });

  it("keeps 1.x off the shared server and its settings, and 2.x's floor off 1.x", async () => {
    const agent = activate(null, {}, { sharedServer: false });
    const validate = present(agent.hooks["service.validate"], "service.validate");
    const extra = { name: "fs", transport: "stdio" as const, command: "fs", args: [] };
    const launch = { ...connected, mcp: { servers: [...connected.mcp.servers, extra] }, cliVersion: "1.19.6" };
    await expect(validate(launch)).resolves.toBeUndefined();
    expect(await present(agent.hooks["service.connect"], "service.connect")(launch, direct)).toBeNull();
    // Native numbers itself apart: its 0.x and 1.x are no OpenCode 1.x.
    const native = activate(null, {}, { sharedServer: false }, "opencode-native");
    await expect(present(native.hooks["service.validate"], "service.validate")(launch)).rejects.toThrow("Enable Share");
  });

  it.each(["opencode", "opencode-native"] as const)("hands only selected library names to the %s TUI", async (client) => {
    const services = opencodeServices({ generation: 2, answer: () => ({ text: "opencode v2.6.4", code: 0 }) });
    const agent = activate("/App/resources", services, {}, client);
    const spawn = present(agent.hooks["spawn.plan"], "spawn.plan");
    const connect = present(agent.hooks["service.connect"], "service.connect");
    const ref = {
      name: "memory", transport: "stdio" as const, libraryToolServer: true as const,
      command: "/fixture/private-shim", args: ["secret-value"], envPassthrough: ["SECRET_NAME"],
    };
    const local = {
      ...connected, cliVersion: client === "opencode" ? "2.6.4" : "0.1.0",
      mcp: { servers: [...connected.mcp.servers, ref, { ...ref, name: "docs" }] },
    };
    const out = output();
    await spawn(local, out);
    const plan = present(await connect(local, out), "shared service");
    const env = Object.fromEntries(plan.env ?? out.env);
    expect(JSON.parse(env.OPENCODE_KEEPDECK_LIBRARY)).toEqual(["memory", "docs"]);
    expect(JSON.parse(env.OPENCODE_CONFIG_CONTENT)).not.toHaveProperty("mcp");
    expect(JSON.stringify(plan.service)).not.toMatch(/memory|docs|KEEPDECK_LIBRARY|client-secret/);
    expect(JSON.stringify([out, plan])).not.toMatch(/private-shim|secret-value|SECRET_NAME/);
    for (const extra of [
      { ...ref, name: "keepdeck" }, { ...ref, name: "memory" },
      { ...ref, name: "plain", libraryToolServer: undefined },
      { name: "http", transport: "http" as const, url: "https://example.test" },
    ]) {
      const mcp = { servers: [...local.mcp.servers, extra] };
      await expect(connect({ ...local, mcp }, out)).rejects.toThrow("additional MCP");
    }
  });

  it.each(["opencode", "opencode-native"] as const)("keeps %s skills in the location's client plan", async (client) => {
    const services = opencodeServices({ generation: 2, answer: () => ({ text: "opencode v2.6.4", code: 0 }) });
    const agent = activate("/App/resources", services, {}, client);
    const spawn = present(agent.hooks["spawn.plan"], "spawn.plan");
    const connect = present(agent.hooks["service.connect"], "service.connect");
    const config = async (id: string, cwd: string, skills?: string) => {
      const local = {
        ...input, cwd, cliVersion: client === "opencode" ? "2.6.4" : "0.1.0", workspace: { id, instance: id + "-instance" },
        ...(skills && { skills: { dir: skills, skills: [] } }),
        mcp: { servers: [{
          name: "keepdeck", transport: "stdio" as const, command: "/bin/keepdeck", args: [],
          deckSocket: { path: "/fixture/socket", client: id },
        }] },
      };
      const out = output();
      await spawn(local, out);
      const plan = present(await connect(local, out), "shared service");
      const env = Object.fromEntries(plan.env ?? out.env);
      if (skills) {
        expect(JSON.parse(env.OPENCODE_KEEPDECK_SKILLS)).toEqual({ cwd, dir: skills });
        expect(JSON.parse(Object.fromEntries(out.env).OPENCODE_CONFIG_CONTENT).skills).toEqual([skills]);
      } else {
        expect(env.OPENCODE_KEEPDECK_SKILLS).toBeUndefined();
      }
      return plan.service;
    };
    const bare = await config("ws-1", "/a");
    const a = await config("ws-1", "/a", "/staging/ws-1/skills");
    const b = await config("ws-2", "/b", "/staging/ws-2/skills");
    expect(a).toEqual(bare);
    expect(b).toEqual(bare);
  });

  it.each(["opencode", "opencode-native"] as const)("keeps %s automatic approval local to its terminal", async (client) => {
    const native = client === "opencode-native";
    const services = opencodeServices({ generation: 2, answer: () => ({ text: "opencode v2.6.4", code: 0 }) });
    const agent = activate("/App/resources", services, {}, client);
    const launch = async (yolo: boolean) => {
      const input = { ...connected, yolo, cliVersion: native ? "0.1.0-preview.6" : "2.6.4" };
      await present(agent.hooks["service.validate"], "validate")(input);
      const direct = output();
      await present(agent.hooks["spawn.plan"], "spawn")(input, direct);
      const plan = present(await present(agent.hooks["service.connect"], "connect")(input, direct), "plan");
      return { ...plan, env: Object.fromEntries(plan.env ?? direct.env) };
    };
    const manual = await launch(false);
    const auto = await launch(true);
    expect(auto.service).toEqual(manual.service);
    expect(auto.args).toEqual([native ? "--auto" : "--dangerously-skip-permissions"]);
    expect(manual.args).toEqual([]);
    const key = native ? "OPENCODE_KEEPDECK_SKIPS_APPROVALS" : "KEEPDECK_OPENCODE_SKIPS_APPROVALS";
    expect(auto.env[key]).toBe("1");
    expect(manual.env[key]).toBeUndefined();
  });

  it.each(["opencode", "opencode-native"] as const)("gives the %s terminal its role, and the shared server none", async (client) => {
    const services = opencodeServices({ generation: 2, answer: () => ({ text: "opencode v2.6.4", code: 0 }) });
    const agent = activate("/App/resources", services, {}, client);
    const launch = async (role?: string) => {
      const input = { ...connected, role, cliVersion: client === "opencode" ? "2.6.4" : "0.1.0" };
      const direct = output();
      await present(agent.hooks["spawn.plan"], "spawn")(input, direct);
      const plan = present(await present(agent.hooks["service.connect"], "connect")(input, direct), "plan");
      return { ...plan, role: Object.fromEntries(plan.env ?? direct.env).OPENCODE_KEEPDECK_ROLE };
    };
    const bare = await launch();
    const lead = await launch("<keepdeck_role>\nLead\n</keepdeck_role>");
    expect([lead.role, lead.roleCoverage]).toEqual(["<keepdeck_role>\nLead\n</keepdeck_role>", "process"]);
    expect([bare.role, bare.roleCoverage]).toEqual([undefined, undefined]);
    expect(lead.service).toEqual(bare.service);
  });

  describe.each(["opencode", "opencode-native"] as const)("the models of %s", (client) => {
    const native = client === "opencode-native";
    const launch = { ...connected, cliVersion: native ? "0.1.0" : "2.6.4" };
    const modelChoice = { id: "stub/one", effort: "careful" };
    /** The client over a server that offers one model, and each command it
     * was asked to run with the server it was to run on. */
    const setup = () => {
      const says = (data: unknown) => ({ text: JSON.stringify({ data }), code: 0 });
      const model = { providerID: "stub", id: "one", variants: [{ id: "careful" }] };
      const services = opencodeServices({
        generation: 2,
        answer: ({ args: [command, method] }) =>
          command !== "api"
            ? { text: "opencode v2.6.4", code: 0 }
            : method === "GET"
              ? says([model])
              : says({ id: "ses_made", location: { directory: "/repo" }, model: { ...modelChoice, providerID: "stub", id: "one", variant: "careful" } }),
      });
      const spawn = vi.spyOn(services.sessions, "spawn");
      const agent = activate("/App/resources", services, {}, client);
      const asked = () => spawn.mock.calls.map(([{ args, service }]) => ({ args, service })).filter(({ args }) => args?.[0] === "api");
      const plan = async (input: SpawnPlanInput) => {
        const direct = output();
        await present(agent.hooks["spawn.plan"], "spawn.plan")(input, direct);
        const shared = present(await present(agent.hooks["service.connect"], "service.connect")(input, direct), "shared");
        return { ...shared, env: Object.fromEntries(shared.env ?? direct.env) };
      };
      return { agent, asked, plan };
    };

    it("are read on a pane's own server, kept through the read", async () => {
      const { agent, asked, plan } = setup();
      const list = present(agent.hooks["models.list"], "models.list");
      const { service: pane } = await plan({ ...launch, yolo: true, skills: { dir: "/staging/skills", skills: [] } });
      expect(asked()).toEqual([]);
      const { cwd, workspace, cliVersion } = launch;
      expect((await list({ cwd, workspace, cliVersion })).models).toHaveLength(1);
      await list({ cwd, workspace, cliVersion });
      const servers = asked().map(({ service }) => present(service, "a server"));
      expect(servers).toHaveLength(4);
      for (const { handoff, ...recipe } of servers) {
        expect(recipe).toEqual(pane);
        expect(handoff).toBeTruthy();
      }
      // One for each read, for all of its commands.
      expect(servers[0].handoff).toBe(servers[1].handoff);
      expect(servers[2].handoff).not.toBe(servers[0].handoff);
    });

    it("start the terminal on a session made on the chosen one, on the server that made it", async () => {
      const { asked, plan } = setup();
      const started = await plan({ ...launch, modelChoice });
      expect(started.args).toEqual(["-s", "ses_made"]);
      expect(started.env[OPENCODE_SESSION_ENV]).toBe("ses_made");
      expect(started.env.OPENCODE_KEEPDECK_SESSION).toBe(native ? "ses_made" : undefined);
      expect(started.modelDelivery).toEqual({ choice: modelChoice, via: "process" });
      expect(asked().map(({ args }) => args?.[1])).toEqual(["GET", "POST"]);
      for (const { service } of asked()) expect(service).toEqual(started.service);
      expect(started.service.handoff).toBeTruthy();
      expect(JSON.stringify(started.service)).not.toContain("ses_made");
    });

    it("leave a start without a choice as it was", async () => {
      const { asked, plan } = setup();
      const started = await plan(launch);
      expect(started.args).toEqual([]);
      expect(started.service.handoff).toBeUndefined();
      expect(started.modelDelivery).toBeUndefined();
      expect(asked()).toEqual([]);
    });
  });

  it.each(["1.19.6", undefined])("has no models and no start on one for OpenCode %s, and starts no server", async (cliVersion) => {
    // `activate` without services: a command would reject.
    const agent = activate("/App/resources");
    const { cwd, workspace } = input;
    expect(await present(agent.hooks["models.list"], "models.list")({ cwd, workspace, cliVersion })).toEqual({ models: [] });
    const spawn = present(agent.hooks["spawn.plan"], "spawn.plan");
    await expect(spawn({ ...input, cliVersion, modelChoice: { id: "stub/one" } }, output())).rejects.toThrow("cannot start on a chosen model");
  });

  it("shares by default on Native and skips the opencode probe when disabled", async () => {
    const stored: Record<string, unknown> = { sharedServer: false };
    const fake = fakeOpencode({ generation: 2, answer: () => ({ text: "opencode v2.6.4\r\n", code: 0 }) });
    const spawn = vi.spyOn(fake.ports.services.sessions, "spawn");
    const agent = activate(null, fake.ports.services, stored, "opencode-native");
    const plan = shared(agent);
    const launch = { cwd: "/repo", cliVersion: "0.1.0-preview.6" };
    await expect(plan(launch)).rejects.toThrow("Enable Share");
    expect(spawn).not.toHaveBeenCalled();
    delete stored.sharedServer;
    expect(await plan(launch)).toEqual({
      service: { ...service, key: "opencode-native-0.1.0-2.6.4" },
      clientBridgeEnv: "OPENCODE_KEEPDECK_BRIDGE",
      env: [...direct.env, ["OPENCODE_KEEPDECK_DECK", direct.env[1][1]]],
      args: [],
    });
    expect(spawn.mock.calls[0][0]).toMatchObject({ command: "opencode", args: ["--version"] });
    const resume = await present(agent.hooks["service.connect"], "service.connect")({ ...connected, ...launch }, {
      ...direct, args: ["-s", SRC], env: [...direct.env, ["KEEPDECK_OPENCODE_SESSION", SRC]],
    });
    expect(resume?.env).toContainEqual(["OPENCODE_KEEPDECK_SESSION", SRC]);
    expect(JSON.stringify(resume?.service)).not.toContain(SRC);
  });

  it("blocks the Native launch if opencode is missing, old or exits unsuccessfully", async () => {
    for (const ports of [
      {},
      opencodeServices({ answer: () => ({ text: "1.18.1", code: 0 }) }),
      opencodeServices({ answer: () => ({ text: "2.1.3", code: 1 }) }),
    ]) {
      const agent = activate(null, ports, { sharedServer: true }, "opencode-native");
      const plan = shared(agent);
      await expect(plan({ cwd: "/repo", cliVersion: "0.12.0" })).rejects.toThrow("2.6.4");
    }
  });

  it("stops a stalled version probe and blocks the Native launch", async () => {
    vi.useFakeTimers();
    try {
      const fake = fakeOpencode({ generation: 2, hang: () => true });
      const agent = activate(null, fake.ports.services, { sharedServer: true }, "opencode-native");
      const plan = shared(agent);
      const pending = plan({ cwd: "/repo", cliVersion: "0.12.0" });
      const error = expect(pending).rejects.toThrow("2.6.4");
      await vi.advanceTimersByTimeAsync(3_000);
      await error;
      expect(fake.kills.count).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("opencode plugin hooks", () => {
  it.each([
    ["opencode", "2.6.4"],
    ["opencode-native", "0.1.0-preview.6"],
  ] as const)("keeps %s local services loaded alongside the plugin, skills and MCP", async (client, cliVersion) => {
    const agent = activate("/App/resources", opencodeServices({ generation: 2 }), {}, client);
    const local = {
      ...input,
      cliVersion,
      skills: { dir: "/fixture/skills", skills: [] },
      mcp: { servers: [{ name: "fixture", transport: "stdio" as const, command: "/fixture/server", args: [] }] },
    };
    for (const hook of ["spawn.plan", "resume.plan"] as const) {
      const out = output();
      await present(agent.hooks[hook], hook)({ ...local, sessionId: SRC }, out);
      const configs = out.env.filter(([name]) => name === "OPENCODE_CONFIG_CONTENT");
      expect(configs).toHaveLength(1);
      expect(JSON.parse(configs[0][1])).toEqual({
        plugin: ["/App/resources/keepdeck-plugin"],
        mcp: { fixture: { type: "local", command: ["/fixture/server"], enabled: true } },
        skills: ["/fixture/skills"],
        experimental: { location_idle_timeout: false },
      });
    }

    const remote = output();
    await present(agent.hooks["spawn.plan"], "spawn.plan")(
      { ...local, target: { kind: "nativeServer", endpoint: "https://example.test" } },
      remote,
    );
    expect(JSON.parse(Object.fromEntries(remote.env).OPENCODE_CONFIG_CONTENT))
      .not.toHaveProperty("experimental.location_idle_timeout");
  });

  it("leaves the 1.x config alone when the CLI is old or unidentified", async () => {
    const agent = activate("/App/resources");
    for (const cliVersion of ["1.19.3", undefined]) {
      const out = output();
      await present(agent.hooks["spawn.plan"], "spawn.plan")({ ...input, cliVersion }, out);
      expect(JSON.parse(Object.fromEntries(out.env).OPENCODE_CONFIG_CONTENT))
        .not.toHaveProperty("experimental.location_idle_timeout");
    }
  });

  it("installs the role on 1.x only where the plugin can place it, and says so in the plan", async () => {
    const agent = activate("/App/resources", opencodeServices());
    const role = "<keepdeck_role>\nLead\n</keepdeck_role>";
    const planned = async (hook: "spawn.plan" | "resume.plan" | "fork.plan", more: object) => {
      const out = output();
      await present(agent.hooks[hook], hook)({ ...input, role, sessionId: SRC, sourceCwd: "/repo", ...more }, out);
      return [Object.fromEntries(out.env).OPENCODE_KEEPDECK_ROLE, out.roleCoverage];
    };
    for (const hook of ["spawn.plan", "resume.plan", "fork.plan"] as const) {
      expect(await planned(hook, { cliVersion: "1.19.6" })).toEqual([role, "process"]);
    }
    const target = { kind: "nativeServer", endpoint: "https://example.test" };
    for (const more of [{ cliVersion: "1.1.19" }, {}, { cliVersion: "1.19.6", target }, { cliVersion: "1.19.6", role: undefined }]) {
      expect(await planned("spawn.plan", more)).toEqual([undefined, undefined]);
    }
  });

  it("injects KeepDeck's plugin DIRECTORY via a MERGING per-invocation config", async () => {
    // One directory, under the legacy `plugin` key: the one shape both
    // opencode generations load. It rides an additive array — the user's own
    // plugins are not replaced.
    const agent = activate("/App/resources");
    const out = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(input, out);

    expect(out.args).toEqual([]);
    const env = Object.fromEntries(out.env);
    expect(JSON.parse(env.OPENCODE_CONFIG_CONTENT)).toEqual({
      plugin: ["/App/resources/keepdeck-plugin"],
    });
  });

  it("injected MCP servers share the reporter's config var, not a second one", async () => {
    // opencode reads OPENCODE_CONFIG_CONTENT once: a second assignment would
    // silently drop whichever came first.
    const agent = activate("/App/resources");
    const mcp = {
      servers: [
        {
          name: "keepdeck",
          transport: "stdio" as const,
          command: "/bin/keepdeck",
          args: ["--mcp-shim", "/home/mcp.sock"],
        },
      ],
    };
    const out = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, mcp }, out);

    const assignments = out.env.filter(
      ([key]) => key === "OPENCODE_CONFIG_CONTENT",
    );
    expect(assignments).toHaveLength(1);
    expect(JSON.parse(present(assignments[0], "the first assignments")[1])).toEqual({
      plugin: ["/App/resources/keepdeck-plugin"],
      mcp: {
        keepdeck: {
          type: "local",
          command: ["/bin/keepdeck", "--mcp-shim", "/home/mcp.sock"],
          enabled: true,
        },
      },
    });
  });

  it("carries them on resume and fork too, not only on a fresh spawn", async () => {
    // All three hooks call the same helper, but only spawn was covered —
    // reverting either of the other two to the reporter-only call would have
    // passed every existing test.
    const agent = activate("/App/resources", opencodeServices());
    const mcp = {
      servers: [
        {
          name: "keepdeck",
          transport: "stdio" as const,
          command: "/bin/keepdeck",
          args: ["--mcp-shim", "/home/mcp.sock"],
        },
      ],
    };
    const carries = (out: SpawnPlanOutput) => {
      const assignments = out.env.filter(
        ([key]) => key === "OPENCODE_CONFIG_CONTENT",
      );
      expect(assignments).toHaveLength(1);
      return JSON.parse(present(assignments[0], "the first assignments")[1]).mcp?.keepdeck?.command;
    };

    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, mcp, sessionId: "s" }, resume);
    expect(carries(resume)).toEqual([
      "/bin/keepdeck",
      "--mcp-shim",
      "/home/mcp.sock",
    ]);

    const fork = output();
    await present(agent.hooks["fork.plan"], "the fork.plan hook")(
      { ...input, mcp, sessionId: SRC, sourceCwd: "/old" },
      fork,
    );
    expect(carries(fork)).toEqual([
      "/bin/keepdeck",
      "--mcp-shim",
      "/home/mcp.sock",
    ]);
  });

  it("hands a 2.x pane KeepDeck's server through the plugin, never through opencode as well", async () => {
    // On 2.x opencode's MCP children run outside the pane's terminal, where
    // the deck places no shim, so the plugin's deck tools call the socket
    // instead (resources/keepdeck-plugin/deck-tools.js). One decision: the
    // entry leaves opencode's servers exactly where the socket is handed over.
    const agent = activate("/App/resources", opencodeServices({ generation: 2 }));
    const deckSocket = { path: "/home/mcp.sock", client: "pane-secret" };
    const mcp = {
      servers: [
        {
          name: "keepdeck",
          transport: "stdio" as const,
          command: "/bin/keepdeck",
          args: ["--mcp-shim", "/home/mcp.sock", "--client", "pane-secret"],
          deckSocket,
        },
        { name: "fs", transport: "stdio" as const, command: "/usr/bin/npx", args: ["-y", "fs"] },
      ],
    };
    const servers = (out: SpawnPlanOutput) =>
      Object.keys(JSON.parse(present(Object.fromEntries(out.env).OPENCODE_CONFIG_CONTENT, "the config")).mcp ?? {});
    const handed = (out: SpawnPlanOutput) => Object.fromEntries(out.env)[DECK_SOCKET_ENV];
    const v2 = { ...input, mcp, cliVersion: "opencode v2.4.1" };

    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(v2, spawn);
    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...v2, sessionId: "ses_x" }, resume);
    await expect(present(agent.hooks["fork.plan"], "fork")(
      { ...v2, cliVersion: "2.6.4", sessionId: SRC, sourceCwd: "/repo" }, output(),
    )).rejects.toThrow("additional MCP");
    for (const plan of [spawn, resume]) {
      expect(servers(plan)).toEqual(["fs"]);
      expect(decodeDeckSocket(handed(plan))).toEqual(deckSocket);
    }

    // 1.x runs its MCP servers in the pane's terminal, and an unknown version
    // runs as 1.x: both keep the server and get no variable. So does a remote
    // pane, whose `attach` loads neither.
    const remote = { kind: "nativeServer" as const, endpoint: "http://vps:4096" };
    for (const other of [
      { ...input, mcp, cliVersion: "1.19.3" },
      { ...input, mcp },
      { ...v2, target: remote },
    ]) {
      const plan = output();
      await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(other, plan);
      expect(servers(plan)).toEqual(["keepdeck", "fs"]);
      expect(handed(plan)).toBeUndefined();
    }
  });

  it("leaves KeepDeck's server to opencode on a 2.x bundle that ships no plugin to take it", async () => {
    // Handing the socket to a plugin that was not injected would leave the
    // pane with KeepDeck's tools from neither side.
    const agent = activate(null);
    const mcp = {
      servers: [
        {
          name: "keepdeck",
          transport: "stdio" as const,
          command: "/bin/keepdeck",
          args: ["--mcp-shim", "/s"],
          deckSocket: { path: "/s", client: "pane-secret" },
        },
      ],
    };
    const plan = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, mcp, cliVersion: "opencode v2.4.1" }, plan);

    const env = Object.fromEntries(plan.env);
    const config = JSON.parse(present(env.OPENCODE_CONFIG_CONTENT, "the config"));
    expect(config.plugin).toBeUndefined();
    expect(Object.keys(config.mcp)).toEqual(["keepdeck"]);
    expect(env[DECK_SOCKET_ENV]).toBeUndefined();
  });

  it("leaves a 2.x pane's servers to opencode when none names the deck's socket", async () => {
    // A host older than the field hands a spec without it: the pane keeps
    // KeepDeck's server where it was, rather than losing it.
    const agent = activate("/App/resources");
    const mcp = {
      servers: [{ name: "keepdeck", transport: "stdio" as const, command: "/bin/keepdeck", args: ["--mcp-shim", "/s"] }],
    };
    const plan = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, mcp, cliVersion: "opencode v2.4.1" }, plan);

    const env = Object.fromEntries(plan.env);
    expect(Object.keys(JSON.parse(present(env.OPENCODE_CONFIG_CONTENT, "the config")).mcp)).toEqual(["keepdeck"]);
    expect(env[DECK_SOCKET_ENV]).toBeUndefined();
  });

  /**
   * The property, rather than one carrier at a time. Three hooks used to
   * repeat the same staging by hand, and a carrier added to one and forgotten
   * in another is invisible: the pane comes up without its reporter, or
   * without its skills, and goes on looking like the ones that have them.
   * Asserting that all three stage IDENTICALLY outlives the list — a carrier
   * added tomorrow is covered without touching this test.
   */
  it("stages every launch alike — a fresh spawn, a resume and a fork", async () => {
    const agent = activate("/App/resources", opencodeServices());
    const shared = {
      ...input,
      mcp: {
        servers: [
          {
            name: "keepdeck",
            transport: "stdio" as const,
            command: "/bin/keepdeck",
            args: [],
          },
        ],
      },
      skills: {
        dir: "/staged/skills",
        skills: [{ name: "review", content: "---\ndescription: Reviews\n---\n" }],
      },
    };

    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(shared, spawn);
    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...shared, sessionId: "s" }, resume);
    const fork = output();
    await present(agent.hooks["fork.plan"], "the fork.plan hook")(
      { ...shared, sessionId: SRC, sourceCwd: "/old" },
      fork,
    );

    // The arguments differ by design — only what a launch CARRIES is shared.
    expect(resume.env).toEqual(spawn.env);
    expect(fork.env).toEqual(spawn.env);
    expect(resume.envDefaults).toEqual(spawn.envDefaults);
    expect(fork.envDefaults).toEqual(spawn.envDefaults);
    // And it is not vacuously equal: staging really put something there.
    expect(spawn.env.length).toBeGreaterThan(0);
    expect(spawn.envDefaults?.length).toBeGreaterThan(0);
  });

  /**
   * The reporter cannot discover the mode: the TUI runs plugins in a worker
   * whose argv is the worker's own, and the effective config is identical
   * leaf for leaf whether the flag was passed or not. So the deck states its
   * own choice, per pane — a pane launched normally must go on surfacing the
   * approvals it really waits on.
   */
  it("tells the reporter when this pane's approvals are answered for it", async () => {
    const agent = activate("/App/resources");
    for (const cliVersion of [undefined, "opencode v2.1.2"]) {
      const skipped = output();
      await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, cliVersion, yolo: true }, skipped);
      expect(skipped.env).toContainEqual([
        "KEEPDECK_OPENCODE_SKIPS_APPROVALS",
        "1",
      ]);

      const normal = output();
      await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, cliVersion, yolo: false }, normal);
      expect(normal.env.map(([key]) => key)).not.toContain(
        "KEEPDECK_OPENCODE_SKIPS_APPROVALS",
      );
    }
  });

  it("carries the servers even when the reporter file is missing", async () => {
    // Identity off must not take injection down with it — they are separate
    // features sharing one variable.
    const agent = activate(null);
    const out = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(
      {
        ...input,
        mcp: {
          servers: [
            {
              name: "keepdeck",
              transport: "stdio" as const,
              command: "/bin/keepdeck",
              args: [],
            },
          ],
        },
      },
      out,
    );
    const env = Object.fromEntries(out.env);
    expect(JSON.parse(present(env.OPENCODE_CONFIG_CONTENT, "the OPENCODE_CONFIG_CONTENT of env")).mcp.keepdeck).toBeDefined();
    expect(JSON.parse(present(env.OPENCODE_CONFIG_CONTENT, "the OPENCODE_CONFIG_CONTENT of env")).plugin).toBeUndefined();
  });

  it("staged skills ride OPENCODE_CONFIG_DIR as an env DEFAULT, never an override", async () => {
    const noWrite = async () => {};
    const agent = activate("/App/resources", {
      fsWrite: { writeFile: noWrite, copyDir: noWrite, remove: noWrite, move: noWrite },
    });
    // The plugin's own config dir, built in its workspace directory around a
    // copy of the host's bare view — not the view itself.
    const config = `/pw/keepdeck.opencode/${input.workspace.id}/config`;
    const skills = {
      dir: "/kd/staging/ws-1/skills",
      skills: [{ name: "review", content: "---\ndescription: Reviews\n---\n" }],
    };
    const out = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, skills }, out);

    // A default, not plain env: the variable is opencode's whole config
    // home, and a user-set value must win over skills delivery.
    expect(Object.fromEntries(out.envDefaults ?? [])).toEqual({
      OPENCODE_CONFIG_DIR: config,
      OPENCODE_TUI_CONFIG: "/App/resources/keepdeck-plugin/tui-v1.json",
    });
    const env = Object.fromEntries(out.env);
    expect(env.OPENCODE_CONFIG_DIR).toBeUndefined();
    // The reporter's own door is untouched.
    expect(env.OPENCODE_CONFIG_CONTENT).toBeDefined();

    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, skills, sessionId: "s" }, resume);
    expect(Object.fromEntries(resume.envDefaults ?? []).OPENCODE_CONFIG_DIR).toBe(config);

    // No skills — no config dir, on spawn AND resume alike.
    const bareSpawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(input, bareSpawn);
    expect(Object.fromEntries(bareSpawn.envDefaults ?? []).OPENCODE_CONFIG_DIR).toBeUndefined();
    const bareResume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, sessionId: "s" }, bareResume);
    expect(Object.fromEntries(bareResume.envDefaults ?? []).OPENCODE_CONFIG_DIR).toBeUndefined();
    expect(Object.fromEntries(bareResume.env).OPENCODE_CONFIG_DIR).toBeUndefined();
  });

  it("gives a local 1.x pane KeepDeck's TUI plugin as an env DEFAULT, apart from the skills", async () => {
    // The TUI half tells the server half which session is on screen
    // (task-435). Its own variable, so a user who owns it loses only this —
    // and a default, so their value wins.
    const agent = activate("/App/resources");
    for (const hook of ["spawn.plan", "resume.plan"] as const) {
      const out = output();
      await present(agent.hooks[hook], "the agent.hooks at the index")({ ...input, cliVersion: "1.19.3", sessionId: "s" }, out);
      expect(out.envDefaults).toEqual([
        ["OPENCODE_TUI_CONFIG", "/App/resources/keepdeck-plugin/tui-v1.json"],
      ]);
      expect(Object.fromEntries(out.env).OPENCODE_TUI_CONFIG).toBeUndefined();
    }
    // An unknown version runs as 1.x, observer included.
    const unknown = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(input, unknown);
    expect(Object.fromEntries(unknown.envDefaults ?? []).OPENCODE_TUI_CONFIG).toBeDefined();
  });

  it("gives the TUI plugin to nobody else: not 2.x, not a remote pane, not a broken install", async () => {
    const agent = activate("/App/resources");
    const v2 = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, cliVersion: "opencode v2.1.2" }, v2);
    const remote = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(
      { ...input, target: { kind: "nativeServer", endpoint: "http://vps:4096" } },
      remote,
    );
    const broken = output();
    await present(activate(null).hooks["spawn.plan"], "the spawn.plan hook")(input, broken);
    for (const out of [v2, remote, broken]) {
      expect(Object.fromEntries(out.envDefaults ?? []).OPENCODE_TUI_CONFIG).toBeUndefined();
    }
  });

  it("reads the session tab switch for each 2.x launch, including remote clients", async () => {
    const stored = { sessionTabs: false };
    const agent = activate("/App/resources", {}, stored);
    const spawn = present(agent.hooks["spawn.plan"], "spawn.plan");
    const v2 = { ...input, cliVersion: "2.6.4" };
    const local = output();
    await spawn(v2, local);
    expect(local.envDefaults).toContainEqual(["OPENCODE_CLI_CONFIG_CONTENT", '{"tabs":{"mode":"off"}}']);
    stored.sessionTabs = true;
    const remote = output();
    await spawn({ ...v2, target: { kind: "nativeServer", endpoint: "http://vps:4096" } }, remote);
    expect(remote.envDefaults).toContainEqual(["OPENCODE_CLI_CONFIG_CONTENT", '{"tabs":{"mode":"on"}}']);
    expect(Object.fromEntries(remote.env)).not.toHaveProperty("OPENCODE_CLI_CONFIG_CONTENT");
    expect(JSON.parse(Object.fromEntries(remote.env).OPENCODE_CONFIG_CONTENT)).not.toHaveProperty("tabs");
  });

  it("hands 2.x its skills in the config, and never OPENCODE_CONFIG_DIR — there it replaces the user's", async () => {
    const agent = activate("/App/resources");
    // The generic `dir`, whatever the host's older view says.
    const skills = {
      claudePluginDir: "/kd/staging/ws-1/claude-plugin",
      opencodeConfigDir: "/kd/staging/ws-1/opencode",
      skillsDir: "/elsewhere/skills",
      dir: "/kd/staging/ws-1/skills",
      skills: [{ name: "review", content: "---\ndescription: Reviews\n---\n" }],
    };
    for (const hook of ["spawn.plan", "resume.plan"] as const) {
      const out = output();
      await present(agent.hooks[hook], "the agent.hooks at the index")({ ...input, skills, sessionId: "s", cliVersion: "2.1.2" }, out);
      expect(Object.fromEntries(out.envDefaults ?? []), hook).not.toHaveProperty("OPENCODE_CONFIG_DIR");
      const env = Object.fromEntries(out.env);
      expect(env.OPENCODE_CONFIG_DIR, hook).toBeUndefined();
      expect(JSON.parse(env.OPENCODE_CONFIG_CONTENT).skills, hook).toEqual(["/kd/staging/ws-1/skills"]);
    }

    // No skills — no key at all.
    const bare = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, cliVersion: "2.1.2" }, bare);
    expect(JSON.parse(Object.fromEntries(bare.env).OPENCODE_CONFIG_CONTENT)).not.toHaveProperty("skills");
  });

  it("resumes with -s and still arms the reporter (catches /new)", async () => {
    const agent = activate("/App/resources");
    const out = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, sessionId: "ses_x" }, out);

    expect(out.args).toEqual(["-s", "ses_x"]);
    expect(Object.fromEntries(out.env).OPENCODE_CONFIG_CONTENT).toBeDefined();
  });

  it("forks INTO the pane's directory and opens the clone by its own id — never with --fork", async () => {
    const agent = activate("/App/resources", opencodeServices());
    const out = output();
    await present(agent.hooks["fork.plan"], "the fork.plan hook")(
      { ...input, cwd: "/new/target", sessionId: SRC, sourceCwd: "/src" },
      out,
    );

    expect(out.args).not.toContain("--fork");
    expect(out.args[0]).toBe("-s");
    expect(out.args[1]).not.toBe(SRC);
    expect(Object.fromEntries(out.env).OPENCODE_CONFIG_CONTENT).toBeDefined();
  });

  it("a fork honors YOLO: the skip-permissions flag precedes the clone's id", async () => {
    const agent = activate("/App/resources", opencodeServices());
    const out = output();
    await present(agent.hooks["fork.plan"], "the fork.plan hook")(
      { ...input, yolo: true, cwd: "/new/target", sessionId: SRC, sourceCwd: "/src" },
      out,
    );
    expect(out.args[0]).toBe("--dangerously-skip-permissions");
    expect(out.args[1]).toBe("-s");
    expect(out.args[2]).not.toBe(SRC);
  });

  it("refuses a fork it cannot land in the pane's directory — it never opens one in the source's", async () => {
    // A missing target, a failed copy: the hook throws, the host's alert says
    // why, and no pane runs the agent in another team's checkout.
    const missing = activate("/App/resources", opencodeServices({ exists: () => false }));
    await expect(
      present(missing.hooks["fork.plan"], "the fork.plan hook")({ ...input, cwd: "/gone", sessionId: SRC, sourceCwd: "/src" }, output()),
    ).rejects.toThrow("The fork target /gone does not exist.");

    const broken = activate(
      "/App/resources",
      opencodeServices({
        answer: (run) => (run.args[0] === "import" ? { text: "error\r\n", code: 1 } : undefined),
      }),
    );
    await expect(
      present(broken.hooks["fork.plan"], "the fork.plan hook")({ ...input, cwd: "/new/target", sessionId: SRC, sourceCwd: "/src" }, output()),
    ).rejects.toThrow("The copy failed");
  });

  it("degrades to a bare spawn when neither of our plugins resolves", async () => {
    const agent = activate(null);
    const out = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(input, out);
    expect(out.env).toEqual([]);
    expect(out.args).toEqual([]);
  });

  it("takes mail through the courier and is never typed at", () => {
    // Both halves of the same decision. `mail` is what puts this agent on
    // the labelled channel at all; `wake: "bridge"` is what stops the deck
    // typing a nudge into the pane when nothing else would start a turn —
    // the courier is already inside the process and can start one properly.
    const agent = activate("/App/resources");
    expect(agent.status?.mail?.channels).toEqual([
      { event: "mail.ask", atTurnEnd: true },
      { event: "mail.ask.tool", atTurnEnd: false },
    ]);
    expect(agent.status?.wake).toBe("bridge");
  });

  it("shares the local service on spawn, resume and fork", async () => {
    const agent = activate("/App/resources", opencodeServices({ generation: 2 }));
    const v2 = { ...connected, cliVersion: "opencode v2.6.4" };
    const connect = present(agent.hooks["service.connect"], "service.connect");
    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(v2, spawn);
    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...v2, sessionId: "ses_x" }, resume);
    const fork = output();
    const preparation = { handoff: "operation-from-host", cancelled: () => false, onRollback: vi.fn() };
    await present(agent.hooks["fork.plan"], "the fork.plan hook")({ ...v2, sessionId: SRC, sourceCwd: "/repo", preparation }, fork);
    expect(preparation.onRollback).toHaveBeenCalledOnce();
    for (const plan of [spawn, resume, fork]) {
      expect(plan.args).not.toContain("--standalone");
      const client = present(await connect(v2, plan), "shared client");
      expect(client.service.key).toBe("opencode-2.6.4");
      expect(client.service.handoff).toBe(plan === fork ? preparation.handoff : undefined);
      expect(plan.envDefaults).toContainEqual(["OPENCODE_CLI_CONFIG_CONTENT", '{"tabs":{"mode":"off"}}']);
    }

    const v1 = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, cliVersion: "1.19.3" }, v1);
    expect(v1.args).not.toContain("--standalone");
    expect(Object.fromEntries(v1.envDefaults ?? [])).not.toHaveProperty("OPENCODE_CLI_CONFIG_CONTENT");
  });

  it("orders the client's YOLO flag before the session", async () => {
    // The order every 2.x launch has had since task-376: a reshuffle here is
    // no visible failure, so it is pinned exactly rather than by `toContain`.
    const agent = activate("/App/resources");
    const v2 = { ...input, cliVersion: "opencode v2.1.2", yolo: true };

    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(v2, spawn);
    expect(spawn.args).toEqual(["--dangerously-skip-permissions"]);
    // ...and the plan says the launch starts in YOLO.
    expect(spawn.yolo).toBe(true);

    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...v2, sessionId: "ses_x" }, resume);
    expect(resume.args).toEqual(["--dangerously-skip-permissions", "-s", "ses_x"]);
  });

  it("names a 2.x pane's resumed session in its environment too, and only there", async () => {
    // The TUI worker needs the conversation ID before the first event.
    const agent = activate("/App/resources");
    const v2 = { ...input, cliVersion: "opencode v2.1.2" };

    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...v2, sessionId: "ses_r" }, resume);
    expect(resume.args).toEqual(["-s", "ses_r"]);
    expect(Object.fromEntries(resume.env)[OPENCODE_SESSION_ENV]).toBe("ses_r");
    // The name the plugin reads (resources/keepdeck-plugin/opencode-v2.js).
    expect(OPENCODE_SESSION_ENV).toBe("KEEPDECK_OPENCODE_SESSION");

    const v1 = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, cliVersion: "1.19.3", sessionId: "ses_r" }, v1);
    expect(v1.args).toEqual(["-s", "ses_r"]);
    expect(Object.fromEntries(v1.env).KEEPDECK_OPENCODE_SESSION).toBeUndefined();

    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(v2, spawn);
    expect(Object.fromEntries(spawn.env).KEEPDECK_OPENCODE_SESSION).toBeUndefined();
  });

  it("gives a remote pane nothing local: no config dir, no skills, on either generation", async () => {
    // A thin client loads none of it, so a config dir handed to one was a
    // directory nobody opens. The plugin and servers still travel (see below).
    const agent = activate("/App/resources");
    const target = { kind: "nativeServer" as const, endpoint: "http://vps:4096" };
    const skills = {
      claudePluginDir: "/kd/staging/ws-1/claude-plugin",
      opencodeConfigDir: "/kd/staging/ws-1/opencode",
      skillsDir: "/kd/staging/ws-1/skills",
      dir: "/kd/staging/ws-1/skills",
      skills: [{ name: "review", content: "---\ndescription: Reviews\n---\n" }],
    };

    for (const cliVersion of ["1.19.3", "opencode v2.1.2", undefined]) {
      const spawn = output();
      await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, target, skills, cliVersion }, spawn);
      expect(spawn.envDefaults ?? []).toEqual(
        cliVersion === "opencode v2.1.2" ? [["OPENCODE_CLI_CONFIG_CONTENT", '{"tabs":{"mode":"off"}}']] : [],
      );
      const config = JSON.parse(Object.fromEntries(spawn.env).OPENCODE_CONFIG_CONTENT);
      expect(config).not.toHaveProperty("skills");
      expect(config.plugin).toEqual(["/App/resources/keepdeck-plugin"]);
    }
  });

  it("a launch whose plan threw still starts in YOLO when it was asked", async () => {
    const agent = activate("/App/resources");
    const floor = output();
    await present(agent.hooks["bare.plan"], "the bare.plan hook")({ ...input, yolo: true }, floor);
    expect(floor.args).toEqual(["--dangerously-skip-permissions"]);
    expect(floor.yolo).toBe(true);
  });

  it("YOLO adds the skip-permissions flag on spawn and resume alike", async () => {
    const agent = activate("/App/resources");

    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, yolo: true }, spawn);
    expect(spawn.args).toEqual(["--dangerously-skip-permissions"]);
    expect(spawn.yolo).toBe(true);
    // The reporter's env injection is independent of the mode.
    expect(Object.fromEntries(spawn.env).OPENCODE_CONFIG_CONTENT).toBeDefined();

    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")(
      { ...input, yolo: true, sessionId: "ses_x" },
      resume,
    );
    expect(resume.args).toEqual([
      "--dangerously-skip-permissions",
      "-s",
      "ses_x",
    ]);
  });

  it("on 1.x, a nativeServer target makes spawn/resume/fork `attach <ep>` (drop -s/--fork)", async () => {
    const agent = activate("/App/resources");
    const target = { kind: "nativeServer" as const, endpoint: "http://vps:4096" };

    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, target }, spawn);
    expect(spawn.args).toEqual(["attach", "http://vps:4096"]);

    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")(
      { ...input, target, sessionId: "ses_x" },
      resume,
    );
    // Remote REPLACES the local resume args: no -s, just attach (session
    // continuity is the server's job).
    expect(resume.args).toEqual(["attach", "http://vps:4096"]);
    expect(resume.args).not.toContain("-s");

    // Remote fork short-circuits before any store surgery — no services stub
    // needed, and no --fork (forking is server-side once attached).
    const fork = output();
    await present(agent.hooks["fork.plan"], "the fork.plan hook")(
      { ...input, target, cwd: "/t", sessionId: "ses_x", sourceCwd: "/src" },
      fork,
    );
    expect(fork.args).toEqual(["attach", "http://vps:4096"]);
    expect(fork.args).not.toContain("--fork");

    // The config still travels — the same staging serves every launch. What it
    // does NOT do is arrive anywhere: measured on a rig, an `attach` client
    // does not load the plugins its own `OPENCODE_CONFIG_CONTENT` names (a
    // probe placed there never initialises over a whole turn, while the same
    // probe in an ordinary TUI marks at startup). The agent runs on the
    // server, which takes plugins from its OWN environment.
    //
    // So a remote pane reports nothing to the deck: no binding, no turn edges,
    // no usage, no courier. The remote path is unfinished and this is one of
    // the ways. Said here rather than asserted — this test can only see the
    // envelope leave, and what happens to it was established elsewhere.
    expect(Object.fromEntries(spawn.env).OPENCODE_CONFIG_CONTENT).toBeDefined();
  });

  it.each([
    ["opencode", "opencode v2.5.1", "--dangerously-skip-permissions"],
    ["opencode-native", "0.1.0-preview.6", "--auto"],
  ] as const)("%s uses the supplied --server endpoint even with local sharing disabled", async (client, cliVersion, auto) => {
    const agent = activate("/App/resources", {}, { sharedServer: false }, client);
    const target = { kind: "nativeServer" as const, endpoint: "http://vps:4096" };
    const v2 = { ...input, target, cliVersion };

    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(v2, spawn);
    expect(spawn.args).toEqual(["--server", "http://vps:4096"]);

    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...v2, sessionId: "ses_x" }, resume);
    expect(resume.args).toEqual(["--server", "http://vps:4096"]);

    const fork = output();
    await present(agent.hooks["fork.plan"], "the fork.plan hook")(
      { ...v2, cwd: "/t", sessionId: "ses_x", sourceCwd: "/src" },
      fork,
    );
    expect(fork.args).toEqual(["--server", "http://vps:4096"]);

    // The TUI answers the server's asks itself, so YOLO holds remotely.
    const yolo = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...v2, yolo: true }, yolo);
    expect(yolo.args).toEqual(["--server", "http://vps:4096", auto]);
    expect(yolo.yolo).toBe(true);
  });

  it("on 1.x, a remote pane asked for YOLO attaches without the switch `attach` refuses, and says so", async () => {
    // 1.x parses strictly and `attach` knows no YOLO switch: handed one, it
    // prints its help and exits. A pane that starts beats one that does not.
    const agent = activate("/App/resources");
    const target = { kind: "nativeServer" as const, endpoint: "http://vps:4096" };
    for (const cliVersion of ["1.19.3", undefined]) {
      const spawn = output();
      await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, target, cliVersion, yolo: true }, spawn);
      expect(spawn.args).toEqual(["attach", "http://vps:4096"]);
      expect(spawn.yolo).toBeUndefined();
      expect(spawn.env.map(([key]) => key)).not.toContain("KEEPDECK_OPENCODE_SKIPS_APPROVALS");
    }
  });
});

describe("opencode plugin identity", () => {
  it("ships the official two-tone mark: block cursor under the frame", () => {
    const agent = activate(null);
    expect(agent.icon?.viewBox).toBe("0 0 240 300");
    expect(agent.icon?.paths.map((p) => p.color)).toEqual([
      "#4B4646",
      "#F1ECEC",
    ]);
  });
});

describe("opencode plugin — warming the config dir", () => {
  const CFG = `/pw/keepdeck.opencode/${input.workspace.id}/config`;

  /** A services stub that answers as a dir with a manifest and nothing
   * installed — the state a fresh workspace is in — and records runs. */
  function warmServices() {
    const runOnce = vi.fn(async (_request: { key: string; command: string }) => ({
      ran: true,
      ok: true,
      said: "",
    }));
    return {
      runOnce,
      services: {
        fs: {
          readFile: async (path: string) => {
            if (path === `${CFG}/package.json`) {
              return { path, text: "{}", isBinary: false, size: 2, truncated: false, readBytes: 2 };
            }
            throw new Error(`ENOENT: ${path}`);
          },
        },
        exec: { runOnce },
        fsWrite: {
          writeFile: async () => {},
          copyDir: async () => {},
          remove: async () => {},
          move: async () => {},
        },
      },
    };
  }

  const withSkills = {
    ...input,
    skills: {
      opencodeConfigDir: "/c/o",
      skillsDir: "/s",
      claudePluginDir: "/c",
      dir: "/s",
      skills: [{ name: "review", content: "---\ndescription: Reviews\n---\n" }],
    },
  };

  it("bootstraps a local pane's config dir before it spawns", async () => {
    const { runOnce, services } = warmServices();
    const agent = activate("/App/resources", services);

    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(withSkills, output());

    expect(runOnce).toHaveBeenCalledTimes(1);
    expect(runOnce.mock.calls[0][0]).toMatchObject({ key: CFG, command: "opencode" });
  });

  it("warms nothing for 2.x, which is given no config dir", async () => {
    const { runOnce, services } = warmServices();
    const agent = activate("/App/resources", services);

    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...withSkills, cliVersion: "2.1.2" }, output());

    expect(runOnce).not.toHaveBeenCalled();
  });

  it("warms nothing when the pane gets no staged skills", async () => {
    // No staged skills means no OPENCODE_CONFIG_DIR in the plan either, so
    // the pane lives in the CLI's global home — there is no per-workspace
    // dir to bootstrap, and asking for one would name a path nobody uses.
    const { runOnce, services } = warmServices();
    const agent = activate("/App/resources", services);

    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(input, output());

    expect(runOnce).not.toHaveBeenCalled();
  });

  it("leaves a remote pane's workspace alone — it opens no local config dir", async () => {
    // `attach` runs the agent on the server and this process is a thin
    // client: the local dir is one nothing here will read, so warming it
    // would spend a minute on a directory this pane never opens.
    const { runOnce, services } = warmServices();
    const agent = activate("/App/resources", services);
    const target = { kind: "nativeServer" as const, endpoint: "http://vps:4096" };

    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...withSkills, target }, output());

    expect(runOnce).not.toHaveBeenCalled();
  });
});
