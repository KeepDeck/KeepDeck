import { afterEach, describe, expect, it, vi } from "vitest";
import type {
  AgentContribution,
  PluginSessionEvent,
  SettingsSectionContribution,
  SpawnPlanOutput,
} from "@keepdeck/plugin-api";
import plugin, { registerKimi, setupNotification, type KimiPorts } from "./index";
import { COMPANION_DESCRIPTORS } from "./companion";
import { KIMI_MAIL_CHANNELS, kimiProgram, renderKimiMail } from "./status";
import { present } from "@keepdeck/plugin-api/testing";
import { kimiForkPlan } from "./fork";

// The fork's store surgery has its own suite (fork.test.ts); here only the
// launch the fork plan hands back matters.
vi.mock("./fork", () => ({ kimiForkPlan: vi.fn(async () => ({ sessionId: "session_forked", clone: "/k/sessions/wd_x/session_forked" })) }));

interface ActivationOptions {
  manifestPath?: string | null;
  installedPlugins?: unknown[];
  /** The variables the host answers with; one not named is not set. */
  env?: Record<string, string>;
  /** kimi's own config.toml; absent, the file cannot be read. */
  config?: string;
  /** What `kimi acp` answers; absent, there is none. */
  acp?: KimiPorts["services"]["rpc"]["request"];
}

/** Register against typed fake ports. A service a test does not fake
 * rejects, the way a missing capability does. */
function activate(options: ActivationOptions = {}) {
  const manifestPath =
    options.manifestPath === undefined
      ? "/App/Kimi/kimi.plugin.json"
      : options.manifestPath;
  let agent: AgentContribution | undefined;
  let settings: SettingsSectionContribution | undefined;
  const disposable = () => ({ dispose() {} });
  const close = vi.fn(async () => {});
  const notify = vi.fn();
  const spawn = options.installedPlugins
    ? vi.fn(
        async (
          _options: unknown,
          onEvent: (event: PluginSessionEvent) => void,
        ) => {
          onEvent({
            type: "output",
            bytes: new TextEncoder().encode(
              `Kimi server: http://127.0.0.1:64999/#token=test-token\r\n`,
            ),
          });
          return {
            id: "setup",
            write: vi.fn(async () => {}),
            resize: vi.fn(async () => {}),
            close,
          };
        },
      )
    : vi.fn(async () => {
        throw new Error("kimi unavailable in unit test");
      });
  const absent = (what: string) => async (): Promise<never> => {
    throw new Error(`${what} is not available here`);
  };
  const ctx: KimiPorts = {
    agents: {
      register: vi.fn((entry: AgentContribution) => {
        agent = entry;
        return disposable();
      }),
    },
    resources: { path: vi.fn(async () => manifestPath) },
    services: {
      sessions: { spawn },
      fs: {
        readFile:
          options.config === undefined
            ? absent("fs")
            : async (path) => {
                if (path !== "~/.kimi-code/config.toml") throw new Error(`${path} is not there`);
                const text = options.config ?? "";
                return { path, text, isBinary: false, truncated: false, size: text.length, readBytes: text.length };
              },
        readDir: absent("fs"),
      },
      fsWrite: {
        writeFile: absent("fsWrite"),
        copyFile: absent("fsWrite"),
        appendLine: absent("fsWrite"),
        remove: absent("fsWrite"),
      },
      sessionStore: { read: absent("sessionStore") },
      http: { get: absent("http") },
      exec: { read: options.acp ? async () => ({ ok: true, stdout: "/repo\n" }) : absent("exec") },
      rpc: { request: options.acp ?? absent("rpc") },
      env: { get: async (name) => options.env?.[name] ?? null },
    },
    settings: {
      registerSection: vi.fn((section: SettingsSectionContribution) => {
        settings = section;
        return disposable();
      }),
    },
    log: { info: vi.fn(), warn: vi.fn(), error: vi.fn() },
    notify,
  };
  // The packaged app's page, which the plugin runs in.
  vi.stubGlobal("location", { origin: "tauri://localhost" });
  return registerKimi(ctx).then(() => {
    if (!agent || !settings) {
      throw new Error("Kimi plugin did not register its surfaces");
    }
    return { agent, settings, ctx, notify };
  });
}

const output = (): SpawnPlanOutput => ({ command: "kimi", args: [], env: [] });
const input = {
  paneId: "pane-k",
  workspace: { id: "ws-1", instance: "workspace-instance-1" },
  cwd: "/repo",
};

describe("Kimi CLI plugin", () => {
  afterEach(async () => {
    await plugin.deactivate?.();
    vi.unstubAllGlobals();
  });

  it("registers the Kimi identity and an inert fresh PTY plan", async () => {
    const { agent } = await activate();
    expect(agent.hooks["service.connect"]).toBeUndefined();
    const out = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(input, out);

    expect(agent).toMatchObject({
      id: "kimi",
      label: "Kimi Code",
      detect: { bin: "kimi" },
    });
    expect(out).toMatchObject({ command: "kimi", args: [], env: [] });
  });

  it("every launch defaults kimi to trust the pane's directory", async () => {
    // Kimi 2.2 stops an unseen directory — every new worktree — on a
    // blocking trust prompt before any session exists. A DEFAULT, not env:
    // a user who set the variable themselves keeps their answer.
    const { agent } = await activate();
    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(input, spawn);
    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, sessionId: "session_123" }, resume);
    const fork = output();
    await present(agent.hooks["fork.plan"], "the fork.plan hook")(
      { ...input, sessionId: "session_123", sourceCwd: "/old" },
      fork,
    );
    expect(fork.args).toEqual(["--session", "session_forked"]);
    // The clone is declared: a rollback leaves nothing of the fork.
    expect(fork.discard).toEqual({ ifNeverStarted: ["/k/sessions/wd_x/session_forked"] });
    for (const out of [spawn, resume, fork]) {
      expect(out.envDefaults).toEqual([["KIMI_CODE_TRUST_WORKSPACE", "1"]]);
      expect(out.env).toEqual([]);
    }
  });

  it("uses Kimi's documented exact-session restore flag", async () => {
    const { agent } = await activate();
    const out = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, sessionId: "session_123" }, out);
    expect(out.args).toEqual(["--session", "session_123"]);
  });

  it("opens a session made on the chosen model, beside all a start carries", async () => {
    const { agent } = await activate({
      acp: async ({ method }) => ({
        result: JSON.stringify(
          method === "session/new" ? { sessionId: "session_made" } : { configOptions: [{ id: "model", currentValue: "deep" }] },
        ),
        sentAt: 0,
      }),
    });
    const modelChoice = { id: "deep" };
    const out = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, yolo: true, modelChoice }, out);
    expect(out.args).toEqual(["--auto", "--session", "session_made"]);
    expect(out.envDefaults).toEqual([["KIMI_CODE_TRUST_WORKSPACE", "1"]]);
    expect(out.modelDelivery).toEqual({ choice: modelChoice, via: "process" });
  });

  describe("the skills folders", () => {
    const skills = {
      dir: "/kd/staging/ws-1/skills",
      skills: [{ name: "review", content: "---\ndescription: Reviews\n---\n" }],
    };
    const flags = (...folders: string[]) => folders.flatMap((folder) => ["--skills-dir", folder]);
    // In kimi the folder named first wins a name: the project's, the
    // library's, the user's.
    const all = flags(
      ".kimi-code/skills",
      ".agents/skills",
      "/kd/staging/ws-1/skills",
      "~/.kimi-code/skills",
      "~/.agents/skills",
    );

    it("name the project's, the library's and the user's on every launch, in that order", async () => {
      const { agent } = await activate();
      const spawn = output();
      await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, skills }, spawn);
      expect(spawn.args).toEqual(all);
      const resume = output();
      await present(agent.hooks["resume.plan"], "the resume.plan hook")(
        { ...input, skills, sessionId: "session_123" },
        resume,
      );
      expect(resume.args).toEqual([...all, "--session", "session_123"]);
      const fork = output();
      await present(agent.hooks["fork.plan"], "the fork.plan hook")(
        { ...input, skills, sessionId: "session_123", sourceCwd: "/old" },
        fork,
      );
      expect(fork.args).toEqual([...all, "--session", "session_forked"]);
    });

    it("follow kimi's home where the user moved it", async () => {
      const { agent } = await activate({ env: { KIMI_CODE_HOME: "/moved/kimi" } });
      const spawn = output();
      await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, skills }, spawn);
      expect(spawn.args).toEqual(
        flags(
          ".kimi-code/skills",
          ".agents/skills",
          "/kd/staging/ws-1/skills",
          "/moved/kimi/skills",
          "~/.agents/skills",
        ),
      );
    });

    it("are left to kimi's own discovery when the library has none", async () => {
      const { agent } = await activate();
      const spawn = output();
      await present(agent.hooks["spawn.plan"], "the spawn.plan hook")(input, spawn);
      expect(spawn.args).toEqual([]);
      const resume = output();
      await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, sessionId: "session_123" }, resume);
      expect(resume.args).toEqual(["--session", "session_123"]);
    });
  });

  it("names KeepDeck's server and the library in the pane's environment on every launch", async () => {
    const { agent } = await activate();
    const mcp = {
      servers: [{
        name: "keepdeck", transport: "stdio" as const, command: "/bin/keepdeck",
        args: ["--mcp-shim", "/mcp.sock"], deckSocket: { path: "/mcp.sock" },
      }, {
        name: "library", transport: "stdio" as const, command: "/bin/keepdeck",
        args: ["--mcp-shim", "/mcp.sock", "--library-joined"], libraryToolServer: true as const,
      }],
    };
    const [spawn, resume, fork] = [output(), output(), output()];
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, mcp }, spawn);
    await present(agent.hooks["resume.plan"], "the resume.plan hook")({ ...input, mcp, sessionId: "session_123" }, resume);
    await present(agent.hooks["fork.plan"], "the fork.plan hook")(
      { ...input, mcp, sessionId: "session_123", sourceCwd: "/old" },
      fork,
    );
    const bare = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, mcp: { servers: mcp.servers.slice(0, 1) } }, bare);
    expect(bare.envDefaults).toEqual([["KIMI_CODE_TRUST_WORKSPACE", "1"]]);
    for (const out of [spawn, resume, fork]) {
      expect(out.env).toEqual([
        ["KEEPDECK_KIMI_MCP", "'/bin/keepdeck' '--mcp-shim' '/mcp.sock'"],
        ["KEEPDECK_KIMI_LIBRARY", "'/bin/keepdeck' '--mcp-shim' '/mcp.sock' '--library-joined'"],
      ]);
      // Only a library is worth holding the first request for.
      expect(out.envDefaults).toContainEqual(["KIMI_MCP_STARTUP_WAIT_MS", "6000"]);
    }
  });

  it("leaves the wait the user set in kimi's own config, which the environment would override", async () => {
    const { agent } = await activate({ config: "[mcp]\nstartup_wait_ms = 30000\n" });
    const out = output();
    const library = {
      name: "library", transport: "stdio" as const, command: "/bin/keepdeck",
      args: ["--library-joined"], libraryToolServer: true as const,
    };
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, mcp: { servers: [library] } }, out);
    expect(out.envDefaults).toEqual([["KIMI_CODE_TRUST_WORKSPACE", "1"]]);
  });

  it("opens a fork on its source's pair, and takes the clone out where kimi may still hold it", async () => {
    const pair = { id: "deep", effort: "high" };
    const clone = "/k/sessions/wd_x/session_forked";
    const forked = { ...input, sessionId: "session_1", sourceCwd: "/old", transcriptPath: "/w" };
    const asked: string[] = [];
    let busy = false;
    const { agent, ctx } = await activate({
      acp: async ({ method, params }) => {
        asked.push(method);
        if (busy && method === "session/close") throw new Error("busy");
        const { configId: id, value: currentValue } = Object(params);
        return { result: JSON.stringify({ configOptions: [{ id, currentValue }] }), sentAt: 0 };
      },
    });
    const remove = vi.fn(async () => {});
    ctx.services.fsWrite.remove = remove;
    const fork = async () => {
      vi.mocked(kimiForkPlan).mockResolvedValueOnce({ sessionId: "session_forked", clone, pair });
      const out = output();
      await present(agent.hooks["fork.plan"], "the fork.plan hook")(forked, out);
      return out;
    };

    const out = await fork();
    expect(out.args).toEqual(["--session", "session_forked"]);
    // Nobody chose it for this start, so there is nothing to confirm.
    expect(out.modelDelivery).toBeUndefined();
    expect(asked).toEqual(["session/resume", "session/set_config_option", "session/set_config_option", "session/close"]);
    expect(ctx.log.warn).not.toHaveBeenCalledWith(expect.stringContaining("fork"));
    expect(remove).not.toHaveBeenCalled();

    busy = true;
    await expect(fork()).rejects.toThrow("did not let go of the session");
    expect(remove).toHaveBeenCalledWith(clone);
  });

  it("plants nothing in the pane's cwd: its mcp.json is the user's", async () => {
    const { agent } = await activate();
    expect(agent.hooks["arm.plan"]).toBeUndefined();
  });

  it("a launch whose plan threw still starts in YOLO when it was asked", async () => {
    const { agent } = await activate();
    const floor = output();
    await present(agent.hooks["bare.plan"], "the bare.plan hook")({ ...input, yolo: true }, floor);
    expect(floor.args).toEqual(["--auto"]);
    expect(floor.yolo).toBe(true);
  });

  it("YOLO is kimi's never-ask --auto, on spawn and resume alike — not its ask-when-needed --yolo", async () => {
    const { agent } = await activate();

    const spawn = output();
    await present(agent.hooks["spawn.plan"], "the spawn.plan hook")({ ...input, yolo: true }, spawn);
    expect(spawn.args).toEqual(["--auto"]);
    // ...and says the launch starts in it.
    expect(spawn.yolo).toBe(true);

    const resume = output();
    await present(agent.hooks["resume.plan"], "the resume.plan hook")(
      { ...input, yolo: true, sessionId: "session_123" },
      resume,
    );
    expect(resume.args).toEqual(["--auto", "--session", "session_123"]);
  });

  it("registers plugin-owned setup UI even when its bundled resource is missing", async () => {
    const { settings } = await activate({ manifestPath: null });
    expect(settings.label).toBe("Kimi Code");
    expect(settings.fields).toHaveLength(1);
    expect(settings.fields[0]).toMatchObject({ kind: "custom", key: "setup" });
  });

  it("ships the official K-and-blue-accent product mark as path-only data", async () => {
    const { agent } = await activate();
    expect(agent.icon?.viewBox).toBe("0 0 24 20");
    expect(agent.icon?.paths).toHaveLength(2);
    expect(agent.icon?.paths[0].color).toBeUndefined();
    expect(agent.icon?.paths[1].color).toBe("#1783FF");
  });

  it("notifies on launch when Kimi confirms the companion is absent", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => ({
        ok: true,
        status: 200,
        json: async () => ({ code: 0, msg: "", data: { plugins: [] } }),
      })),
    );
    const { notify } = await activate({ installedPlugins: [] });

    await vi.waitFor(() => {
      expect(notify).toHaveBeenCalledWith({
        title: "Setup required",
        body: "Configure Kimi Code in Settings to restore sessions after KeepDeck restarts and to use MCP servers.",
        severity: "warning",
        tag: "setup-required",
      });
    });
  });

  it("starts the setup server with the page it runs in named, or kimi refuses that page", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => ({
      ok: true, status: 200, json: async () => ({ code: 0, msg: "", data: { plugins: [] } }),
    })));
    const { ctx } = await activate({ installedPlugins: [] });
    await vi.waitFor(() => expect(ctx.services.sessions.spawn).toHaveBeenCalledWith(
      expect.objectContaining({ env: [["KIMI_CODE_CORS_ORIGINS", "tauri://localhost"]] }),
      expect.any(Function),
    ));
  });

  it("takes the retired team companion out of a current setup on its own", async () => {
    const listed = (id: string, display_name: string, version: string) => ({
      id, display_name, version, enabled: true, state: "ok", has_errors: false, source: "local-path", original_source: `/App/${id}`,
    });
    const plugins = new Map<string, Record<string, unknown>>([
      ...COMPANION_DESCRIPTORS.map((d) => listed(d.id, d.displayName, d.version)),
      listed("keepdeck-teams", "KeepDeck Teams", "1.0.0"),
    ].map((plugin) => [plugin.id, plugin]));
    vi.stubGlobal("fetch", vi.fn(async (url: string, init?: RequestInit) => {
      const removed = /plugins\/([^:/]+):remove$/.exec(url)?.[1];
      if (removed) plugins.delete(removed);
      let data: unknown = { plugins: [...plugins.values()] };
      if (init?.method === "POST" && url.endsWith("/plugins")) {
        const { source } = JSON.parse(String(init.body));
        const plugin = { ...plugins.get(source.split("/").pop()), original_source: source };
        plugins.set(source.split("/").pop(), plugin);
        data = plugin;
      }
      return { ok: true, status: 200, url, json: async () => ({ code: 0, msg: "", data }) };
    }));
    await activate({ manifestPath: "/App/res/keepdeck-session-reporter/kimi.plugin.json", installedPlugins: [] });
    await vi.waitFor(() => expect([...plugins.keys()]).toEqual(COMPANION_DESCRIPTORS.map((d) => d.id)));
  });

  it("does not turn a failed check into a false setup warning", async () => {
    const { notify } = await activate();
    await vi.waitFor(() => {
      expect(notify).not.toHaveBeenCalled();
    });
  });

  it("only creates setup notifications for actionable states", () => {
    expect(
      setupNotification({
        kind: "configured",
        operation: null,
        version: "1.0.0",
      }),
    ).toBeNull();
    expect(
      setupNotification({
        kind: "error",
        operation: null,
        message: "kimi not found",
        failedOperation: "check",
      }),
    ).toBeNull();
  });

  it("registers terminal status independently of companion installation", async () => {
    const { agent } = await activate({ manifestPath: null });
    expect(agent?.status?.program).toBe(kimiProgram);
  });

  it("contributes its mail renderer, which is what puts it on the labelled channel", async () => {
    // By identity: the deck looks for exactly this field to decide whether a
    // pane is worth holding mail for, so a plugin that renders mail perfectly
    // and forgets to contribute it has its messages typed into a terminal
    // instead — with every renderer test still green.
    const { agent } = await activate();
    expect(agent?.status?.mail?.render).toBe(renderKimiMail);
    expect(agent?.status?.mail?.channels).toBe(KIMI_MAIL_CHANNELS);
    expect(agent?.status?.tail?.watches).toEqual(expect.arrayContaining([
      expect.objectContaining({ lane: "status", match: [
        { key: "type", equals: "turn.ended" }, { key: "agentId", equals: "main" },
      ] }),
    ]));
  });
});
