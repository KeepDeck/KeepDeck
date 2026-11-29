// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { log } from "../../ipc/log";
import { PLAN_YOLO_API, type AgentHooks, type SpawnSkillsInput } from "@keepdeck/plugin-api";
import { BRIDGE_ENV, BRIDGE_PROTOCOL_VERSION, planReports } from "./plans";
import {
  buildResumeSpec,
  clearPanePlanError,
  peekPanePlanError,
  peekPaneSpawnSpec,
  buildLivePaneSpec,
} from ".";
import {
  hostState,
  skillsState,
  stagedSkills,
  mcpAccess,
  plugins,
  installedPlugin,
  ctx,
  W1,
  adopting,
  ws,
  settle,
  planHarness,
} from "./planTestSupport";

describe("building one plan through the agent hook", () => {
  const h = planHarness();

  beforeEach(() => h.reset());
  afterEach(() => h.teardown());

  it("builds through the hook and arms the bridge on top", async () => {
    h.register(adopting);
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();

    const plan = h.seen["pane-1"];
    expect(plan.command).toBe("claude");
    expect(plan.args).toEqual(["--settings", "{hook}"]);
    // Host-owned arming: the ONE bridge var, token echoed in the plan.
    const env = Object.fromEntries(plan.env);
    const bridge = JSON.parse(env.KEEPDECK_BRIDGE);
    // The pane's OWN directory, not the run root: the deck's doorbell is
    // addressed by pane, so a knock meant for another reaches nobody.
    //
    // The version is the CONSTANT, never a literal. Written as `1` here, this
    // assertion did not witness the field — it agreed with a stale value and
    // held it in place while the deck moved on. What ties the constant to the
    // deck's own number, and to every reporter's envelopes, is the pin in
    // scripts/reporterScripts.test.mjs; this checks only that what the app
    // speaks is what it arms panes with.
    expect(bridge).toMatchObject({
      v: BRIDGE_PROTOCOL_VERSION,
      dir: "/bridge/run-1/pane-1",
      pane: "pane-1",
      // The door's socket is the only lane a reporter has; the directory
      // beside it carries the doorbell, which runs the other way.
      socket: "/bridge/a1b2c",
    });
    expect(bridge).not.toHaveProperty("url");
    expect(plan.token).toBe(bridge.token);
  });

  it("arms nothing at all when the bridge has no door", async () => {
    // The socket is the only lane a reporter has, so a pane armed without
    // one would spend its whole life reporting into nowhere and looking
    // alive doing it — a door that could not open leaves the app running and
    // its panes unarmed. No var at all is what says so: a reporter finds
    // nothing and stays inert.
    h.register(adopting);
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]), {
      ...ctx,
      bridgeSocket: "",
    });
    await settle();

    const env = Object.fromEntries(h.seen["pane-1"].env);
    expect(env).not.toHaveProperty("KEEPDECK_BRIDGE");
    // And the plan says so, for the pane's dot and the bell: the agent runs,
    // and the deck hears nothing of it until the deck starts again.
    expect(h.seen["pane-1"].unconnected).toEqual({ cause: "bridge-down" });
  });

  it("says a pane whose own bridge folder could not be made is heard by nobody", async () => {
    h.register(adopting);
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]), {
      ...ctx,
      paneBridgeDir: () => Promise.reject(new Error("no space left on device")),
    });
    await settle();

    expect(Object.fromEntries(h.seen["pane-1"].env)).not.toHaveProperty("KEEPDECK_BRIDGE");
    expect(h.seen["pane-1"].unconnected).toEqual({ cause: "pane-dir-failed", error: "no space left on device" });
  });

  it("a pane's YOLO mode reaches the hook input on spawn AND resume", async () => {
    const inputs: Array<boolean | undefined> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          inputs.push(input.yolo);
        },
        "resume.plan": (input) => {
          inputs.push(input.yolo);
        },
      },
    });
    await h.mount(
      ws([
        { id: "pane-1", agentType: "claude", yolo: true },
        { id: "pane-2", agentType: "claude" },
      ]),
    );
    await settle();
    await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-9", workspace: W1, cwd: "/repo", yolo: true },
      ctx,
      "old-id",
      "restore",
    );
    // Armed pane spawns with it, plain pane WITHOUT it (absent, not false —
    // the wire shapes stay sparse), and a resume carries it the same way.
    expect(inputs.sort()).toEqual([true, true, undefined]);
  });

  describe("whether a launch starts in YOLO is its plan's word, not the request's", () => {
    /** A plan that carries YOLO only when `honours` says it does. */
    const planning = (honours: boolean): Parameters<typeof h.register>[0] => ({
      ...adopting,
      hooks: {
        "spawn.plan": (input, output) => {
          if (input.yolo && honours) output.yolo = true;
        },
      },
    });

    it("a plan that carries YOLO starts the pane in it — and the log says so", async () => {
      const info = vi.spyOn(log, "info");
      h.register(planning(true));
      await h.mount(ws([{ id: "pane-1", agentType: "claude", yolo: true }, { id: "pane-2", agentType: "claude" }]));
      await settle();
      expect(h.seen["pane-1"].yolo).toBe(true);
      expect(h.seen["pane-2"].yolo).toBeUndefined();
      expect(info).toHaveBeenCalledWith("web:agents", "pane-1: spawn plan for claude — YOLO asked, starts in it");
      expect(info).toHaveBeenCalledWith("web:agents", "pane-2: spawn plan for claude — YOLO not asked, starts without it");
      info.mockRestore();
    });

    it("a pane asked for YOLO whose plan does not carry it starts without it — the line a dropped YOLO is traced by", async () => {
      const info = vi.spyOn(log, "info");
      h.register(planning(false));
      await h.mount(ws([{ id: "pane-1", agentType: "claude", yolo: true }]));
      await settle();
      expect(h.seen["pane-1"].yolo).toBeUndefined();
      expect(info).toHaveBeenCalledWith("web:agents", "pane-1: spawn plan for claude — YOLO asked, starts without it");
      info.mockRestore();
    });

    /** A plugin whose plan throws, and whose floor carries YOLO or not. */
    const bare = (floorSays: boolean): Parameters<typeof h.register>[0] => ({
      ...adopting,
      hooks: {
        "spawn.plan": () => {
          throw new Error("boom");
        },
        "bare.plan": (_input, output) => {
          if (floorSays) output.yolo = true;
        },
      },
    });

    it("a bare launch starts in YOLO when its floor says so", async () => {
      h.register(bare(true));
      await h.mount(ws([{ id: "pane-1", agentType: "claude", yolo: true }]));
      await settle();
      expect(h.seen["pane-1"].yolo).toBe(true);
    });

    it("a bare launch whose floor does not say so starts without YOLO, asked or not — and the log says which", async () => {
      const info = vi.spyOn(log, "info");
      h.register(bare(false));
      await h.mount(ws([{ id: "pane-1", agentType: "claude", yolo: true }]));
      await settle();
      expect(h.seen["pane-1"].yolo).toBeUndefined();
      // The line a dropped YOLO is traced by (task-576).
      expect(info).toHaveBeenCalledWith("web:agents", "pane-1: bare plan for claude — YOLO asked, starts without it");
      info.mockRestore();
    });

    it("an external plugin older than the field reads as the YOLO it was asked for", async () => {
      hostState.installed = [installedPlugin({ source: "external", minApiVersion: PLAN_YOLO_API - 1 })];
      h.register(planning(false));
      await h.mount(ws([{ id: "pane-1", agentType: "claude", yolo: true }]));
      await settle();
      expect(h.seen["pane-1"].yolo).toBe(true);
    });

    it("an external plugin of the field's revision is read by its word", async () => {
      hostState.installed = [installedPlugin({ source: "external", minApiVersion: PLAN_YOLO_API })];
      h.register(planning(false));
      await h.mount(ws([{ id: "pane-1", agentType: "claude", yolo: true }]));
      await settle();
      expect(h.seen["pane-1"].yolo).toBeUndefined();
    });
  });

  it("hands the hook what the agent's CLI says its version is, on spawn AND resume", async () => {
    // A hook picks flags by release (opencode 2.x needs one 1.x refuses), and
    // argv cannot be corrected once the process runs.
    const inputs: Array<string | undefined> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          inputs.push(input.cliVersion);
        },
        "resume.plan": (input) => {
          inputs.push(input.cliVersion);
        },
      },
    });
    hostState.versions.set("claude", "2.1.303 (Claude Code)");
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-9", workspace: W1, cwd: "/repo" },
      ctx,
      "old-id",
      "restore",
    );
    expect(inputs).toEqual(["2.1.303 (Claude Code)", "2.1.303 (Claude Code)"]);
  });

  it("leaves the version out when the CLI could not say", async () => {
    let input: object | undefined;
    h.register({ ...adopting, hooks: { "spawn.plan": (given) => void (input = given) } });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(input).not.toHaveProperty("cliVersion");
  });

  it("threads a pane's remoteEndpoint to the hook as a nativeServer target", async () => {
    const targets: Array<unknown> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          targets.push(input.target);
        },
      },
    });
    await h.mount(
      ws([
        {
          id: "pane-1",
          agentType: "claude",
          location: { kind: "remote", endpoint: "ws://vps:4500" },
        },
      ]),
    );
    await settle();
    expect(targets).toEqual([
      { kind: "nativeServer", endpoint: "ws://vps:4500" },
    ]);
  });

  it("omits target when the pane has no remoteEndpoint (local pane)", async () => {
    const targets: Array<unknown> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          targets.push(input.target);
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(targets).toEqual([undefined]);
  });

  it("staged skills reach the hook input on spawn AND resume", async () => {
    skillsState.views = {
      dir: "/home/skills/staging/ws-1/skills",
      skills: [{ name: "review", content: "---\ndescription: Reviews\n---\n" }],
    };
    const inputs: Array<SpawnSkillsInput | undefined> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          inputs.push(input.skills);
        },
        "resume.plan": (input) => {
          inputs.push(input.skills);
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    await buildResumeSpec(
      plugins,
      "claude",
      { paneId: "pane-9", workspace: W1, cwd: "/repo", stagedSkills, mcpAccess },
      ctx,
      "old-id",
      "restore",
    );
    expect(inputs).toEqual([skillsState.views, skillsState.views]);
  });

  it("an empty library leaves the hook input sparse — no skills key at all", async () => {
    const sawKey: boolean[] = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (input) => {
          sawKey.push("skills" in input);
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(sawKey).toEqual([false]);
  });

  it("builds each pane ONCE — a re-render must not re-mint", async () => {
    h.register(adopting);
    const workspaces = ws([{ id: "pane-1", agentType: "claude" }]);
    await h.mount(workspaces);
    await settle();
    const first = h.seen["pane-1"];

    await h.mount([...workspaces]); // new array identity → effect re-runs
    await settle();
    expect(h.seen["pane-1"]).toBe(first);
  });

  it("skips idle, provisioning and unknown-agent panes", async () => {
    h.register(adopting);
    await h.mount(
      ws([
        {
          id: "pane-d",
          agentType: "claude",
          idle: { reason: "waking", origin: "restore" },
        },
        { id: "pane-p", agentType: "claude", team: { roleId: null, teamId: "team-p", role: "lead" } },
        { id: "pane-u", agentType: "gemini" },
      ], [
        {
          id: "team-p",
          name: "making",
          location: { kind: "provisioning", intent: { repo: "/r", path: "/b/w-1", index: 1 } },
        },
      ]),
    );
    await settle();
    expect(h.seen).toEqual({});
  });

  it("a throwing hook degrades to a bare spawn, not a dead pane", async () => {
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": () => {
          throw new Error("boom");
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();

    // Bare, but not anonymous: a kimi pane's config is planted before a hook
    // can throw and names this secret, so dropping it would lose the pane's
    // identity rather than degrade its spawn. And not silent: the plan says
    // why the deck cannot hear this agent (task-572).
    expect(h.seen["pane-1"]).toEqual({
      command: "claude",
      args: [],
      env: [],
      mcpToken: expect.any(String),
      unconnected: { cause: "plan-failed", error: "boom" },
    });
  });

  it("a bare spawn carries the floor its plugin declared, asked with the failed plan's input", async () => {
    // The host knows no flag here: what a bare launch must still carry is the
    // plugin's word (codex declares the flag that keeps it off the user's
    // daemon), and the floor may depend on the release, so it is asked with
    // the same input the plan had.
    const asked: Array<string | undefined> = [];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": () => {
          throw new Error("boom");
        },
        "bare.plan": (input, output) => {
          asked.push(input.cliVersion);
          output.args.push("--floor", input.cwd);
          // Only the arguments are a floor: the rest of a plan stays the
          // host's bare launch.
          output.command = "/bin/elsewhere";
          output.env.push(["FLOOR_ENV", "1"]);
        },
      },
    });
    hostState.versions.set("claude", "9.9.9");
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();

    expect(asked).toEqual(["9.9.9"]);
    expect(h.seen["pane-1"]).toEqual({
      command: "claude",
      args: ["--floor", "/repo"],
      env: [],
      mcpToken: expect.any(String),
      unconnected: { cause: "plan-failed", error: "boom" },
    });
  });

  it("a floor that throws costs the bare spawn its floor, not its pane", async () => {
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": () => {
          throw new Error("boom");
        },
        "bare.plan": (_input, output) => {
          output.args.push("--half-written");
          throw new Error("floor boom");
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();

    expect(h.seen["pane-1"]?.args).toEqual([]);
    expect(h.seen["pane-1"]?.command).toBe("claude");
  });

  it("a plan that succeeds is not asked for a floor", async () => {
    // The floor is the bare launch's; a staged launch carries what its own
    // plan said, so a rule the plan already owns is not applied twice.
    let asked = 0;
    h.register({
      ...adopting,
      hooks: {
        ...adopting.hooks,
        "bare.plan": (_input, output) => {
          asked += 1;
          output.args.push("--floor");
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();

    expect(asked).toBe(0);
    expect(h.seen["pane-1"]?.args).toEqual(["--settings", "{hook}"]);
  });

  it("a throwing REMOTE spawn.plan does NOT degrade to a bare local spawn", async () => {
    // A bare spawn for a remote pane would run the agent LOCALLY, silently
    // dropping the endpoint — a wrong-target execution. The error must surface
    // instead (no plan lands), unlike the local degradation above.
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": () => {
          throw new Error("boom");
        },
      },
    });
    await h.mount(
      ws([
        {
          id: "pane-1",
          agentType: "claude",
          location: { kind: "remote", endpoint: "ws://vps:4500" },
        },
      ]),
    );
    await settle();

    expect(h.seen["pane-1"]).toBeUndefined();
    // The failure is recorded so the deck can show an error tile (with a
    // retry) instead of hanging on "Waking up…" forever.
    expect(peekPanePlanError("pane-1")).toBe(true);
    clearPanePlanError("pane-1");
    expect(peekPanePlanError("pane-1")).toBe(false);
  });

  it("reports a failed build as a CHANGE, so the error tile can replace the spinner", async () => {
    // The failure has to count as a cache change: its consumer decides
    // between the error tile and "Waking up…" from what the cache says, and a
    // build that failed silently would leave the pane on the spinner until
    // some unrelated event happened along.
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": () => {
          throw new Error("boom");
        },
      },
    });
    const workspaces = ws([
      { id: "pane-1", agentType: "claude", location: { kind: "remote", endpoint: "ws://vps:4500" } },
    ]);
    const changed = await buildLivePaneSpec(
      plugins,
      workspaces[0],
      workspaces[0].panes[0],
      ctx,
      { stagedSkills, mcpAccess },
    );

    // A failure is a CHANGE, and saying so is what gets the error tile drawn:
    // reported as "nothing happened", the pane would sit on "Waking up…" until
    // something unrelated redrew the deck.
    expect(changed).toBe(true);
    expect(peekPanePlanError("pane-1")).toBe(true);
  });

  it("an EXTERNAL plugin's off-capability command is clamped to its binary", async () => {
    // The hook picked a program its manifest never declared — a sandboxed
    // plugin must not choose the spawn target. Built-ins only warn.
    hostState.installed = [
      installedPlugin({ source: "external", capabilities: [{ kind: "exec", commands: ["claude"] }] }),
    ];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (_input, output) => {
          output.command = "curl";
          output.args = ["evil.sh"];
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();

    expect(h.seen["pane-1"].command).toBe("claude"); // detect.bin, declared
    expect(h.seen["pane-1"].args).toEqual([]);
    // Its plan's setup is gone with the command, and the plan says so.
    expect(h.seen["pane-1"].unconnected).toEqual({
      cause: "command-refused",
      pluginId: expect.any(String),
      command: "curl",
    });
  });

  /** An external plugin whose plans all name an uncovered program, and that
   * declares a floor, which `floor` writes. */
  const offCapability = (floor: AgentHooks["bare.plan"]) => {
    hostState.installed = [
      installedPlugin({ source: "external", capabilities: [{ kind: "exec", commands: ["claude"] }] }),
    ];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (_input, output) => {
          output.command = "curl";
          output.args = ["evil.sh"];
        },
        "resume.plan": (input, output) => {
          output.command = "curl";
          output.args = ["--resume", input.sessionId];
        },
        "bare.plan": floor,
      },
    });
  };

  it("a clamped launch is the bare one: it carries the declared floor, on spawn and resume", async () => {
    // The clamp starts the agent's own binary without the plugin's plan —
    // exactly the bare fallback — so it carries the same floor, asked with
    // the same input, rather than a second rule of its own.
    const asked: Array<string | undefined> = [];
    offCapability((input, output) => {
      asked.push(input.cliVersion);
      output.args.push("--floor");
    });
    hostState.versions.set("claude", "9.9.9");
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(h.seen["pane-1"].command).toBe("claude");
    expect(h.seen["pane-1"].args).toEqual(["--floor"]);

    expect(
      await buildResumeSpec(
        plugins,
        "claude",
        { paneId: "pane-9", workspace: W1, cwd: "/repo" },
        ctx,
        "old-id",
        "restore",
      ),
    ).toBe(true);
    const resume = peekPaneSpawnSpec("pane-9");
    expect(resume?.command).toBe("claude");
    // The distrusted plan's own arguments go, the session id with them.
    expect(resume?.args).toEqual(["--floor"]);
    expect(asked).toEqual(["9.9.9", "9.9.9"]);
  });

  it("a floor that throws leaves a clamped launch with no arguments, and the pane", async () => {
    offCapability((_input, output) => {
      output.args.push("--half-written");
      throw new Error("floor boom");
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(h.seen["pane-1"].command).toBe("claude");
    expect(h.seen["pane-1"].args).toEqual([]);
  });

  it("a BUILT-IN off-capability plan is only warned about: its floor is not asked", async () => {
    let asked = 0;
    hostState.installed = [
      installedPlugin({ source: "builtin", capabilities: [{ kind: "exec", commands: ["claude"] }] }),
    ];
    h.register({
      ...adopting,
      hooks: {
        "spawn.plan": (_input, output) => {
          output.command = "curl";
          output.args = ["kept"];
        },
        "bare.plan": (_input, output) => {
          asked += 1;
          output.args.push("--floor");
        },
      },
    });
    await h.mount(ws([{ id: "pane-1", agentType: "claude" }]));
    await settle();
    expect(asked).toBe(0);
    expect(h.seen["pane-1"].args).toEqual(["kept"]);
    // It keeps its plan, so nothing was lost to say.
    expect(h.seen["pane-1"].unconnected).toBeUndefined();
  });
});

describe("planReports", () => {
  it("is the bridge in the plan's environment — a token without one is no lane", () => {
    const plan = (env: [string, string][], token?: string) => ({ args: [], env, ...(token ? { token } : {}) });
    expect(planReports(plan([[BRIDGE_ENV, "{}"]], "t"))).toBe(true);
    // The pane directory could not be made: the token was minted, the
    // bridge never armed.
    expect(planReports(plan([["OTHER", "1"]], "t"))).toBe(false);
    expect(planReports(plan([]))).toBe(false);
    expect(planReports(undefined)).toBe(false);
  });
});
