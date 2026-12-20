// @vitest-environment happy-dom
import { cpSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { stripVTControlCharacters } from "node:util";
import { join, resolve } from "node:path";
import { API_VERSION, type KeepDeckPlugin, type SharedClientPlan } from "@keepdeck/plugin-api";
import { describe, expect, it } from "vitest";
import { CODEX_SERVICE, connectCodex, validateCodex } from "../plugins/codex/src/service";
import { servicePreparation } from "../src/ipc/session";
import { pluginRpcRequest } from "../src/ipc/rpc";
import { opencodeBinding } from "../plugins/opencode-common/src/binding";
import { OPENCODE_MAIL_CHANNELS, renderOpencodeMail } from "../plugins/opencode-common/src/mail";
import { attributeOpencodeEvent, normalizeOpencodeStatus } from "../plugins/opencode-common/src/status";
import { memoryFixture } from "./memoryFixture";
import { seedFork } from "./openCodeForkFixture";
import { openCodeModel } from "./openCodeModel";
import type { PluginInstall } from "../src/plugins/host/host";
import { startDeck } from "../src/testing/host/deck";
import { useHost } from "../src/testing/host/host";

// The launcher replaces process paths and profiles. Codex uses the shipped
// client adapter. OpenCode and Native exercise their respective transports.
const clients = {
  codex: process.env.KEEPDECK_TEST_CODEX,
  opencode: process.env.KEEPDECK_TEST_OPENCODE,
  "opencode-native": process.env.KEEPDECK_TEST_OPENCODE_NATIVE,
};
const ids = ["codex", "opencode", "opencode-native"] as const;

type Plugin = typeof ids[number];
interface Fleet {
  log: string;
  work: string;
  other: string;
  provider: string;
  socket?: string;
  forks: Partial<Record<Plugin, (handoff: string) => ReturnType<typeof seedFork>>>;
  auto: boolean[];
  changed?: boolean;
}

function adapter(id: Plugin, fleet: Fleet): PluginInstall {
  const { work, other, log } = fleet;
  const home = join(work, "fixture-" + id);
  mkdirSync(home);
  const launcher = join(home, "launch.cjs");
  const codex = id === "codex";
  const tools = id === "opencode";
  const config = {
    ...(tools && { plugin: [join(work, "plugin")], permission: { "*": "allow" } }),
    provider: { synthetic: {
      npm: "@ai-sdk/openai-compatible", name: "Synthetic",
      options: { baseURL: fleet.provider, apiKey: "fixture" },
      models: { synthetic: { name: "Synthetic", limit: { context: 65536, output: 2000 } } },
    } },
    model: "synthetic/synthetic", small_model: "synthetic/synthetic", enabled_providers: ["synthetic"],
  };
  if (codex) writeFileSync(join(home, "config.toml"), [
    'model = "gpt-5.4"', 'model_provider = "fixture"', "check_for_update_on_startup = false",
    "[model_providers.fixture]", 'name = "Fixture"', 'base_url = "http://127.0.0.1:1/v1"',
    'wire_api = "responses"', "requires_openai_auth = false",
    ...[work, other].flatMap((root) => ["[projects." + JSON.stringify(root) + "]", 'trust_level = "trusted"']),
  ].join("\n"));
  writeFileSync(launcher, `
    const args = process.argv.slice(2);
    const home = ${JSON.stringify(home)};
    const serving = args[0] === "serve" || args[0] === "app-server";
    const helper = args[2] === "session";
    const env = {
      PATH: "/usr/bin:/bin", TERM: "xterm-256color", HOME: home, TMPDIR: home, CODEX_HOME: home,
      XDG_CONFIG_HOME: home+"/config", XDG_DATA_HOME: home+"/data",
      XDG_CACHE_HOME: home+"/cache", XDG_STATE_HOME: home+"/state",
      OPENCODE_CONFIG_CONTENT: ${JSON.stringify(JSON.stringify(config))},
      OPENCODE_DISABLE_MODELS_FETCH: "1", OPENCODE_DISABLE_AUTOUPDATE: "1",
      ...(process.env.OPENCODE_PASSWORD && { OPENCODE_PASSWORD: process.env.OPENCODE_PASSWORD }),
    };
    if (${tools}) {
      env.OPENCODE_KEEPDECK_CHANNEL = process.env.OPENCODE_KEEPDECK_CHANNEL;
      if (!serving && !helper) {
        const key = process.env.KD_TEST_SKILLS;
        env.OPENCODE_KEEPDECK_SKILLS = JSON.stringify({
          cwd: process.cwd(), dir: require("node:path").join(${JSON.stringify(work)}, "staging", key, "skills"),
        });
        env.KEEPDECK_BRIDGE = process.env.KEEPDECK_BRIDGE;
        env.OPENCODE_KEEPDECK_LIBRARY = '["memory"]';
        env.KEEPDECK_OPENCODE_DECK = process.env.KEEPDECK_OPENCODE_DECK;
      }
    }
    if (args.includes("--standalone")) process.exit(20);
    if (serving) {
      if (process.env.KEEPDECK_BRIDGE) process.exit(21);
      require("node:fs").appendFileSync(${JSON.stringify(log)}, JSON.stringify([${JSON.stringify(id)},process.pid])+"\\n");
    } else if (args[0] !== ${JSON.stringify(codex ? "--remote" : "--server")}) process.exit(22);
    if (args[0] === "--remote" && args.at(-2) !== "resume") process.exit(23);
    const exe = serving || helper ? ${JSON.stringify(codex ? clients.codex : clients.opencode)} : ${JSON.stringify(clients[id])};
    const policy = '(version 1)(allow default)(deny network-outbound)(allow network-outbound (remote ip "localhost:*") (remote unix-socket))';
    process.execve("/usr/bin/sandbox-exec", ["sandbox-exec","-p",policy,exe,...args], env);
  `);
  const plan: SharedClientPlan = {
    command: "node", args: [launcher],
    service: {
      key: id, command: "node", env: [],
      args: [launcher, ...(codex ? CODEX_SERVICE.args : ["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"])],
      ready: codex ? CODEX_SERVICE.ready : { kind: "jsonLine", field: "url", passwordEnv: "OPENCODE_PASSWORD", probe: "tcp" },
      ...(tools && { channelEnv: "OPENCODE_KEEPDECK_CHANNEL" }),
      clientFlag: codex ? "--remote" : "--server", clientArgIndex: 1,
    },
  };
  const plugin: KeepDeckPlugin = {
    activate(ctx) {
      if (id !== "codex") {
        fleet.forks[id] = (handoff) => seedFork(id, other, ctx.services.sessions, launcher, {
          ...plan.service, handoff,
        });
      }
      ctx.agents.register({
        ...(tools && {
          binding: opencodeBinding,
          status: {
            normalize: normalizeOpencodeStatus, attribute: attributeOpencodeEvent,
            mail: { channels: OPENCODE_MAIL_CHANNELS, render: renderOpencodeMail }, wake: "bridge" as const,
          },
        }),
        id, label: id, detect: { bin: "node" },
        hooks: {
          "spawn.plan": async () => {},
          // Detection sees the Node launcher. The native adapter verifies the server version.
          "service.validate": async (input) => {
            if (codex) await validateCodex({ ...input, cliVersion: undefined });
          },
          "service.connect": async (input, direct) => {
            if (!codex) return {
              ...plan,
              args: [launcher, ...(input.yolo ? [tools ? "--dangerously-skip-permissions" : "--auto"] : [])],
              ...(tools && { env: [
                ["KEEPDECK_OPENCODE_DECK", JSON.stringify({ path: fleet.socket })],
                ["KD_TEST_SKILLS", fleet.changed ? "changed" : input.cwd === work ? "bravo" : "alpha"],
              ] }),
            };
            const connected = await connectCodex({ ...input, cliVersion: undefined }, direct);
            if (!connected) throw new Error("Missing Codex service");
            fleet.auto.push(JSON.parse(connected.service.clientConfig ?? "{}").auto);
            return {
              ...plan,
              args: [launcher, "--cd", input.cwd],
              service: { ...connected.service, command: "node", args: plan.service.args, clientArgIndex: 1 },
            };
          },
        },
      });
    },
  };
  return {
    manifest: {
      id: "keepdeck." + id, name: id, version: "1.0.0", minApiVersion: API_VERSION, category: "cli",
      description: "Isolated process fixture", capabilities: [{ kind: "exec", commands: ["node"] }],
      contributes: { agents: [{ id, label: id, bin: "node", features: [{ id: "session.new", label: "New", group: "sessions" }, { id: "execution.yolo", label: "YOLO", group: "execution" }, { id: "integration.mcp", label: "MCP servers", group: "integration" }] }] },
    },
    load: async () => plugin,
  };
}

function startRecord(line: string): [string, number] {
  const row: unknown = JSON.parse(line);
  if (!Array.isArray(row) || typeof row[0] !== "string" || typeof row[1] !== "number" || row[1] <= 1) {
    throw new Error("Invalid service start");
  }
  return [row[0], row[1]];
}

function alive(pid: number) {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

describe("service pool with synthetic adapters", () => {
  const host = useHost();
  it.skipIf(process.platform !== "darwin" || ids.some((id) => !clients[id]))(
    "keeps exactly one process per plugin across two workspaces and releases all three", async () => {
      const h = host();
      const log = join(h.work, "starts");
      const provider = openCodeModel();
      const { model } = provider;
      await new Promise<void>((ready) => model.listen(0, "127.0.0.1", ready));
      const address = model.address();
      if (!address || typeof address === "string") throw new Error("Missing local model");
      const fleet: Fleet = {
        work: h.work, other: h.trees, log, auto: [], forks: {},
        provider: "http://127.0.0.1:" + address.port + "/v1",
      };
      cpSync(resolve("plugins/opencode-common/resources/keepdeck-plugin"), join(h.work, "plugin"), { recursive: true });
      for (const key of ["alpha", "bravo", "changed"]) {
        const folder = join(h.work, "staging", key, "skills", "local");
        mkdirSync(folder, { recursive: true });
        writeFileSync(join(folder, "SKILL.md"),
          "---\nname: local\ndescription: local-" + key + "-description\n---\nlocal-" + key + "-body\n");
      }
      const d = await startDeck(h, {}, {
        plugins: ids.map((id) => adapter(id, fleet)), lay: "tiles", stage: { width: 3600, height: 1600 },
      });
      try {
        const first = await d.workspaceUp();
        await h.until("MCP listening", () => !!d.runtime.mcp.status().socket);
        fleet.socket = d.runtime.mcp.status().socket ?? undefined;
        await d.tasksOn();
        const baseline = await d.agentUp();
        const offered = [...await d.tools(baseline.paneId), "library_list", "library_call"].sort();
        const second = await d.anotherWorkspace("two", h.trees);
        await d.runtime.mcpLibrary.create({ kind: "global" }, memoryFixture(h.work, true)("global"), null);
        await d.runtime.mcpLibrary.create({ kind: "workspace", wsId: second.id }, memoryFixture(h.work)("private"), null);
        const groups: string[][] = [];
        for (const workspace of [first, second]) {
          const panes = [];
          for (const agentType of ids) {
            const member = workspace === first && agentType === "opencode";
            const pane = await d.addAgent({
              ...(member ? { team: d.pane(baseline.paneId).team.teamId, role: "impl-1" } : { role: "lead" }),
              asker: "user", agentType, workspace, yolo: workspace === second,
            });
            panes.push(pane);
            await h.until(agentType + " ready", () => d.output(pane).includes(agentType === "codex" ? "gpt-5.4" : "Synthetic"), 30000);
          }
          groups.push(panes);
        }
        const starts = readFileSync(log, "utf8");
        const rows = starts.trim().split("\n").map(startRecord);
        expect(rows.map(([id]) => id).sort()).toEqual([...ids].sort());
        const pids = rows.map(([, pid]) => pid);
        expect(new Set(pids).size).toBe(3);
        expect(pids.every(alive)).toBe(true);
        expect(fleet.auto).toEqual([false, true]);
        const checkClients = () => {
          for (const pane of groups.flat()) expect(d.slot(pane)).toBe("live");
          expect(pids.every(alive)).toBe(true);
          expect(readFileSync(log, "utf8")).toBe(starts);
        };
        checkClients();
        console.info("fleet: six clients", rows);
        // A changed skill set in the same location must not change the
        // live sessions or start another server to satisfy the new launch.
        fleet.changed = true;
        const conflict = await d.addAgent({ role: "lead", agentType: "opencode", workspace: first, asker: "user" });
        await h.until("incompatible skill set rejected", () =>
          stripVTControlCharacters(d.output(conflict)).includes("different KeepDeck skills"), 30000);
        await d.type(conflict, "rejected-probe");
        await h.until("conflicting client exited", () => d.slot(conflict) === "exited", 15000);
        await d.closeAgent(conflict);
        fleet.changed = false;
        checkClients();
        const launcher = join(h.work, "fixture-codex", "launch.cjs");
        const limits = () => pluginRpcRequest("keepdeck.codex", {
          id: "app-server", command: "node", args: [launcher, "app-server"],
          methods: ["account/rateLimits/read"],
          handshake: {
            method: "initialize", then: "initialized",
            params: { clientInfo: { name: "keepdeck", version: "0.1.0", title: "KeepDeck" } },
          },
          shared: { ...CODEX_SERVICE, command: "node", args: [launcher, ...CODEX_SERVICE.args] },
        }, "account/rateLimits/read", undefined);
        const [bravo, alpha] = groups.map((panes) => panes[1]);
        const transfer = async (id: "opencode" | "opencode-native") => {
          const seed = fleet.forks[id];
          if (!seed) throw new Error("Missing fork fixture");
          const handoff = crypto.randomUUID();
          await servicePreparation("keepdeck." + id, handoff, true);
          try {
            const fork = await seed(handoff);
            await fork.cancel();
            await fork.keep();
          } finally {
            await servicePreparation("keepdeck." + id, handoff, false);
          }
        };
        await Promise.all([
          transfer("opencode"), transfer("opencode-native"),
          expect(limits()).rejects.toContain("service rejected the RPC request"),
          d.type(alpha, "fixture-alpha"), d.type(bravo, "fixture-bravo"),
        ]);
        await h.until("both library calls", () => provider.toolResults.size === 2, 30000);
        for (const key of ["alpha", "bravo"]) {
          expect(provider.catalogs.get(key)).toEqual(offered);
          expect(provider.firstSkills.get(key)).toEqual(["local-" + key + "-description"]);
          expect(provider.loaded.get(key)).toContain("local-" + key + "-body");
        }
        expect(provider.results.get("alpha")).toContain("task-1");
        expect(provider.results.get("bravo")).toContain("assignee is set by whoever runs");
        expect(provider.toolResults.get("alpha")).toContain("private-");
        expect(provider.toolResults.get("bravo")).toContain("global-");
        const body = "only-bravo-marker";
        expect(await d.ask(baseline.paneId, "mail.send", { to: "impl-1", kind: "note", body })).toMatchObject({ ok: true });
        await h.until("addressed mail", () => provider.requests.some((text) => text.includes(body)), 20000);
        expect(provider.requests.filter((text) => text.includes(body))).toEqual([expect.stringContaining("fixture-bravo")]);
        expect(provider.requests.join("")).not.toMatch(/local-changed|rejected-probe/);
        checkClients();
        await d.closeAgent(baseline.paneId);
        expect(readFileSync(log, "utf8")).toBe(starts);
        for (const pane of groups[0]) await d.closeAgent(pane);
        expect(pids.every(alive)).toBe(true);
        console.info("fleet: first workspace closed, all three alive");
        for (const [index, pane] of groups[1].entries()) {
          await d.closeAgent(pane);
          const pid = rows.find(([id]) => id === ids[index])?.[1];
          if (!pid) throw new Error("Missing service PID");
          await h.until("last lease released " + ids[index], () => !alive(pid), 15000);
          expect(rows.filter(([, current]) => alive(current)).map(([id]) => id).sort()).toEqual(ids.slice(index + 1).sort());
          console.info("fleet: reaped", ids[index], pid);
        }
        await h.until("all servers reaped", () => pids.every((pid) => !alive(pid)), 15000);
        expect(readFileSync(log, "utf8")).toBe(starts);
        const next = await d.addAgent({ role: "lead", asker: "user", agentType: "codex", workspace: second });
        await h.until("new Codex generation", () => d.output(next).includes("gpt-5.4"), 30000);
        const history = readFileSync(log, "utf8");
        const [id, pid] = startRecord(history.slice(starts.length).trim());
        expect(id).toBe("codex");
        expect(pids).not.toContain(pid);
        expect(alive(pid)).toBe(true);
        await d.closeAgent(next);
        await h.until("replacement stopped", () => !alive(pid), 15000);
        expect(readFileSync(log, "utf8")).toBe(history);
        console.info("fleet: new generation started and reaped", id, pid);
      } finally {
        model.closeAllConnections();
        model.close();
        d.dispose();
      }
    }, 210000,
  );
});
