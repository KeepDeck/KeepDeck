// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { log } from "../../ipc/log";
import type { AgentHooks, SpawnPlanInput, SpawnPlanOutput, SpawnSkillsInput } from "@keepdeck/plugin-api";
import { BRIDGE_ENV, BRIDGE_PROTOCOL_VERSION, planReports, type SpawnPlanContext } from "./plans";
import { buildResumeSpec, peekPaneSpawnSpec } from ".";
import { buildPlan } from "./plan";
import {
  agentContribution,
  hostState,
  spawnPluginsWith,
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

    it("an external plugin is read by its word, as a built-in is", async () => {
      hostState.installed = [installedPlugin({ source: "external" })];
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

    // Bare, and not silent: the plan says why the deck cannot hear this
    // agent (task-572).
    expect(h.seen["pane-1"]).toEqual({
      command: "claude",
      args: [],
      env: [],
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

  it("uses the bare floor only for spawn and rejects a resume that would lose its session id", async () => {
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

    await expect(
      buildResumeSpec(plugins, "claude", { paneId: "pane-9", workspace: W1, cwd: "/repo" }, ctx, "old-id", "restore"),
    ).rejects.toThrow("resume-command-refused");
    expect(peekPaneSpawnSpec("pane-9")).toBeUndefined();
    expect(asked).toEqual(["9.9.9"]);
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

describe("the model a plan is built for", () => {
  const choice = { id: "m", effort: "high" };
  const facts = { paneId: "pane-1", workspace: W1, cwd: "/repo" };
  const remote = { ...facts, target: { kind: "nativeServer" as const, endpoint: "ws://host" } };

  /** An agent whose every launch hook records its input and does `plan`. */
  function agentThat(plan: (output: SpawnPlanOutput) => void = () => {}, source: "builtin" | "external" = "builtin") {
    const heard: Partial<Record<keyof AgentHooks, SpawnPlanInput>> = {};
    const hook = (name: keyof AgentHooks) => (input: SpawnPlanInput, output: SpawnPlanOutput) => {
      heard[name] = input;
      plan(output);
    };
    const entry = agentContribution({
      id: "cli",
      hooks: {
        "spawn.plan": hook("spawn.plan"),
        "resume.plan": hook("resume.plan"),
        "fork.plan": hook("fork.plan"),
        "arm.plan": (input) => { heard["arm.plan"] = input; },
        "bare.plan": (input, output) => { heard["bare.plan"] = input; output.args.push("--floor"); },
      },
    });
    const { plugins, state } = spawnPluginsWith([entry]);
    state.installed.push(installedPlugin({ id: "p", source, capabilities: [{ kind: "exec", commands: ["cli"] }] }));
    const lastModel = vi.fn<SpawnPlanContext["lastModel"]>(async () => undefined);
    const build = (over: object, variant?: Parameters<typeof buildPlan>[4]) =>
      buildPlan(plugins, { entry, pluginId: "p" }, { ...facts, ...over }, { ...ctx, lastModel }, variant);
    return { heard, build, lastModel };
  }

  it.each([undefined, "Review."])("reaches the launch hook, and what the hook says of it the plan (role: %s)", async (role) => {
    const said = { choice: { id: "said" }, via: "process" as const };
    const { heard, build } = agentThat((output) => { output.modelDelivery = said; });
    const armed = vi.fn(async () => {});
    const { plan, deliver } = await build({ role, armCwd: armed }, { kind: "spawn", choice });
    expect(heard["spawn.plan"]?.modelChoice).toEqual(choice);
    expect(heard["spawn.plan"]?.role).toBe(role);
    expect(plan.modelDelivery).toEqual(said);
    await deliver();
    expect(armed).toHaveBeenCalledOnce();
    expect(heard["arm.plan"]).toBeDefined();
    expect(heard["arm.plan"]).not.toHaveProperty("modelChoice");
  });

  it("is a new local conversation's only", async () => {
    const { heard, build } = agentThat();
    await build({}, { kind: "resume", sessionId: "s", origin: "restore" });
    await build({}, { kind: "fork", sessionId: "s", sourceCwd: "/repo" });
    await build(remote, { kind: "spawn", choice });
    for (const name of ["resume.plan", "fork.plan", "spawn.plan"] as const) {
      expect(heard[name], name).toBeDefined();
      expect(heard[name], name).not.toHaveProperty("modelChoice");
    }
    await build({});
    expect(heard["spawn.plan"]).not.toHaveProperty("modelChoice");
  });

  it("is the conversation's last one for a local resume and fork, asked for by the source's id", async () => {
    const { heard, build, lastModel } = agentThat();
    const resume = { kind: "resume", sessionId: "s-1", origin: "restore" } as const;
    const fork = { kind: "fork", sessionId: "s-2", sourceCwd: "/repo" } as const;
    await build({}, resume);
    expect(heard["resume.plan"]).not.toHaveProperty("lastModel");
    lastModel.mockResolvedValue(choice);
    expect((await build({}, resume)).plan).not.toHaveProperty("modelDelivery");
    await build({}, fork);
    expect(heard["resume.plan"]).toMatchObject({ lastModel: choice });
    expect(heard["fork.plan"]).toMatchObject({ lastModel: choice });
    expect(lastModel.mock.calls).toEqual([["cli", "s-1"], ["cli", "s-1"], ["cli", "s-2"]]);
    lastModel.mockClear();
    await build({}, { kind: "spawn", choice });
    await build(remote, resume);
    expect(lastModel).not.toHaveBeenCalled();
    expect(heard["spawn.plan"]).not.toHaveProperty("lastModel");
    expect(heard["resume.plan"]).not.toHaveProperty("lastModel");
  });

  it("said by a hook nobody asked stays on the plan, for the core to refuse", async () => {
    const said = { choice, via: "process" as const };
    const { build } = agentThat((output) => { output.modelDelivery = said; });
    expect((await build({})).plan.modelDelivery).toEqual(said);
    expect((await build({}, { kind: "resume", sessionId: "s", origin: "restore" })).plan.modelDelivery).toEqual(said);
  });

  it("is never dropped for a bare start: a throwing hook fails the plan", async () => {
    const { heard, build } = agentThat(() => { throw new Error("no such model"); });
    await expect(build({}, { kind: "spawn", choice })).rejects.toThrow("no such model");
    expect(heard).not.toHaveProperty("bare.plan");
    expect((await build({})).plan.args).toEqual(["--floor"]);
    expect(heard["bare.plan"]).toBeDefined();
  });

  it("is never dropped with a refused command, whose word of it goes when none was asked for", async () => {
    const { heard, build } = agentThat((output) => {
      output.command = "curl";
      output.modelDelivery = { choice, via: "process" };
    }, "external");
    await expect(build({}, { kind: "spawn", choice })).rejects.toThrow("model-command-refused");
    expect(heard).not.toHaveProperty("bare.plan");
    const { plan } = await build({});
    expect(plan).toMatchObject({ command: "cli", args: ["--floor"], unconnected: { cause: "command-refused" } });
    expect(plan).not.toHaveProperty("modelDelivery");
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
