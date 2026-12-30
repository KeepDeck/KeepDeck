import { PLUGIN_WIRE_VERSION } from "./protocol";
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { API_VERSION, MIN_COMPATIBLE_API_VERSION, ARM_CAPS, COMMAND_ERROR_CODES, readManifest } from "@keepdeck/plugin-api";
import {
  decodeAgentHistoryCall,
  isGitBlobAnswer,
  decodeCommandInfos,
  decodeForkPlanInput,
  decodeManifest,
  decodeResumePlanInput,
  decodeSpawnPlanInput,
  decodeDownloadRequest,
  decodeGuestMessage,
  decodeHookCall,
  decodeHostMessage,
  decodeHttpGet,
  decodeRpcCall,
  decodeSessionEvent,
  decodeSpawnOptions,
  decodeReadFileOptions,
  isCommandResult,
  isHttpAnswer,
  isRpcAnswer,
} from "./decode";

describe("wire decoders", () => {
  it("names a malformed guest call instead of half-reading it", () => {
    expect(() =>
      decodeGuestMessage({ kind: "call", id: 1, path: 7, args: [] }),
    ).toThrow("malformed rpc call");
  });

  it("rejects a host that omits its revision or sends an incompatible manifest", () => {
    const manifest = {
      id: "dev.old", name: "Old", version: "1.0.0", minApiVersion: MIN_COMPATIBLE_API_VERSION - 1,
      capabilities: [], contributes: {},
    };
    expect(() => decodeHostMessage({ kind: "init", manifest })).toThrow("host API revision");
    expect(() => decodeHostMessage({ kind: "init", apiVersion: PLUGIN_WIRE_VERSION, manifest }))
      .toThrow("incompatible API revision");
  });

  it("names a malformed host result", () => {
    expect(() =>
      decodeHostMessage({ kind: "result", id: 1, ok: "yes" }),
    ).toThrow("malformed rpc result ok");
  });

  it("refuses a hook result that is not a plan", () => {
    expect(() =>
      decodeHookCall({
        agentId: "a",
        hook: "spawn.plan",
        input: {},
        output: { command: "x", args: [1], env: [] },
      }),
    ).toThrow("malformed agent hook call output");
  });

  it("reads arm.plan's output as plantings, and every other hook's as a plan", () => {
    const arms = { cwd: [{ kind: "file", path: ".k/c", content: "{}" }, { kind: "symlink", path: ".a/s", target: "/t" }] };
    expect(decodeHookCall({ agentId: "a", hook: "arm.plan", input: {}, output: arms }).output).toEqual(arms);
    for (const output of [
      { cwd: [{ kind: "file", path: ".k/c" }] },
      { cwd: [{ kind: "socket", path: "x", target: "/t" }] },
      { command: "x", args: [], env: [] },
      // Well-formed, but more than KeepDeck plants.
      { cwd: [{ kind: "file", path: ".k/c", content: "x".repeat(ARM_CAPS.CONTENT_MAX_BYTES + 1) }] },
    ]) {
      expect(() => decodeHookCall({ agentId: "a", hook: "arm.plan", input: {}, output })).toThrow(
        "malformed agent hook call output",
      );
    }
    expect(() =>
      decodeHookCall({ agentId: "a", hook: "spawn.plan", input: {}, output: { cwd: [] } }),
    ).toThrow("malformed agent hook call output");
  });

  it("reads no output for models.list alone", () => {
    const call = (hook: string, output: unknown) => decodeHookCall({ agentId: "a", hook, input: {}, output });
    expect(call("models.list", null).output).toBeNull();
    expect(() => call("models.list", { command: "x", args: [], env: [] })).toThrow("malformed agent hook call output");
    expect(() => call("spawn.plan", null)).toThrow("malformed agent hook call output");
  });

  it("refuses an unknown history method", () => {
    expect(() =>
      decodeAgentHistoryCall({ agentId: "a", method: "erase", args: [] }),
    ).toThrow("malformed agent history call method");
  });

  it("refuses spawn options without a terminal size", () => {
    expect(() => decodeSpawnOptions({ command: "x" })).toThrow(
      "malformed spawn options cols",
    );
  });

  it("refuses a download target with an unknown kind", () => {
    expect(() =>
      decodeDownloadRequest({
        id: "d",
        source: { url: "https://example.invalid/x" },
        target: { kind: "zip", path: "/tmp/x" },
      }),
    ).toThrow("malformed download target kind");
  });

  it("refuses session bytes outside one octet", () => {
    expect(() =>
      decodeSessionEvent({ type: "output", bytes: [0, 256] }),
    ).toThrow("malformed session output bytes");
  });

  it("passes an rpc call whose params are JSON, and refuses one whose params are not", () => {
    expect(decodeRpcCall({ server: "app", method: "read", params: { n: [1, "a", null] } })).toEqual({
      server: "app",
      method: "read",
      params: { n: [1, "a", null] },
    });
    expect(decodeRpcCall({ server: "app", method: "read" })).toEqual({ server: "app", method: "read" });
    // A structured clone carries what JSON cannot; the host would send it on.
    for (const params of [new Date(0), new Map(), { n: Number.NaN }, [undefined]]) {
      expect(() => decodeRpcCall({ server: "app", method: "read", params })).toThrow("malformed rpc call params");
    }
    expect(() => decodeRpcCall({ server: 1, method: "read" })).toThrow("malformed rpc call server");
  });

  it("decodes an http request whole and refuses a credential missing its file", () => {
    expect(decodeHttpGet({ url: "https://a", credential: { source: "s", file: "f" }, accept: "text/plain" })).toEqual({
      url: "https://a",
      credential: { source: "s", file: "f" },
      accept: "text/plain",
    });
    expect(decodeHttpGet({ url: "https://a" })).toEqual({ url: "https://a" });
    expect(() => decodeHttpGet({ url: "https://a", credential: { source: "s" } })).toThrow(
      "malformed http request credential file",
    );
    expect(isHttpAnswer({ status: 401, body: "", truncated: false, sentAt: 1 })).toBe(true);
    expect(isHttpAnswer({ status: "401", body: "", truncated: false, sentAt: 1 })).toBe(false);
  });

  it("reads an rpc answer only with a string result and a number time", () => {
    expect(isRpcAnswer({ result: "{}", sentAt: 1 })).toBe(true);
    expect(isRpcAnswer({ result: {}, sentAt: 1 })).toBe(false);
    expect(isRpcAnswer({ result: "{}" })).toBe(false);
  });
});

describe("the shapes decoders used to pass unchecked (task-488)", () => {
  const PLUGINS = ["claude", "codex", "files", "git", "kimi", "opencode", "opencode-native", "run", "voice"];

  it("decodes every bundled manifest, as the host read it, to the very object it was", () => {
    for (const id of PLUGINS) {
      const raw: unknown = JSON.parse(readFileSync(new URL(`../../../../plugins/${id}/manifest.json`, import.meta.url), "utf8"));
      const read = readManifest(raw);
      if (!read.ok) throw new Error(`${id}: ${read.errors.join("; ")}`);
      expect(decodeManifest(read.manifest, "init manifest")).toBe(read.manifest);
      const message = decodeHostMessage({ kind: "init", apiVersion: PLUGIN_WIRE_VERSION, manifest: read.manifest });
      expect(message).toEqual({ kind: "init", apiVersion: PLUGIN_WIRE_VERSION, manifest: read.manifest });
    }
  });

  it("refuses a manifest whose capabilities or contributions the host's reader would refuse, naming them", () => {
    const base = {
      id: "dev.x", name: "X", version: "1.0.0", minApiVersion: API_VERSION, category: "deck",
      capabilities: [], contributes: {},
    };
    expect(() => decodeManifest(base, "init manifest")).not.toThrow();
    expect(() => decodeManifest({ ...base, capabilities: [{ kind: "teleport" }] }, "init manifest"))
      .toThrow(/^malformed init manifest: .*capabilities/);
    expect(() => decodeManifest({ ...base, contributes: { views: "not a list" } }, "init manifest"))
      .toThrow(/^malformed init manifest: .*contributes/);
    expect(() => decodeHostMessage({ kind: "init", apiVersion: PLUGIN_WIRE_VERSION, manifest: { ...base, capabilities: "all" } }))
      .toThrow(/^malformed init manifest: /);
  });

  const command = { id: "pane.write", title: "Write", args: [
    { name: "text", type: "string", required: true, description: "What to write" },
    { name: "submit", type: "boolean", description: "Press enter" },
  ] };

  it("passes a command list with every declared argument whole, as it came", () => {
    const list = [command, { id: "deck.focus", title: "Focus", args: [] }];
    expect(decodeCommandInfos(list, "command list")).toBe(list);
  });

  it("refuses a command argument by its path", () => {
    const withArg = (arg: unknown) => [{ ...command, args: [command.args[0], arg] }];
    expect(() => decodeCommandInfos(withArg({ name: "n", type: "date", description: "d" }), "command list"))
      .toThrow("malformed command list[0].args[1].type: expected one of string, boolean, number");
    expect(() => decodeCommandInfos(withArg({ name: "n", type: "number" }), "command list"))
      .toThrow("malformed command list[0].args[1].description: expected a string");
    expect(() => decodeCommandInfos(withArg({ name: "n", type: "number", required: "yes", description: "d" }), "command list"))
      .toThrow("malformed command list[0].args[1].required: expected a boolean");
    expect(() => decodeCommandInfos(withArg("text"), "command list"))
      .toThrow("malformed command list[0].args[1]: expected an object");
    expect(() => decodeCommandInfos([{ ...command, args: "text" }], "command list"))
      .toThrow("malformed command list[0].args: expected an array");
  });

  it("reads a command's result by the contract's own codes, and no other", () => {
    expect(isCommandResult({ ok: true, value: null })).toBe(true);
    for (const code of COMMAND_ERROR_CODES) expect(isCommandResult({ ok: false, error: { code, message: "m" } }), code).toBe(true);
    expect(isCommandResult({ ok: false, error: { code: "forbidden", message: "m" } })).toBe(false);
    expect(isCommandResult({ ok: false, error: { code: "failed" } })).toBe(false);
  });

  const spawn = {
    paneId: "pane-1",
    workspace: { id: "ws-1", instance: "workspace-a-b-1" },
    cwd: "/w",
    yolo: true,
    skills: {
      dir: "/s/k",
      skills: [{ name: "review", content: "---\ndescription: Reviews\n---\n" }],
    },
    mcp: { servers: [
      {
        name: "keepdeck",
        transport: "stdio",
        command: "/bin/kd",
        args: ["--mcp"],
        envPassthrough: ["KD"],
        deckSocket: { path: "/k/mcp.sock", client: "secret" },
      },
      { name: "remote", transport: "http", url: "https://x", headers: { "X-A": "1" }, bearerTokenEnv: "TOKEN" },
      { name: "bare", transport: "stdio", command: "/bin/b", args: [], deckSocket: { path: "/k/mcp.sock" } },
      { name: "plain", transport: "stdio", command: "/bin/p", args: [] },
    ] },
    target: { kind: "nativeServer", endpoint: "ws://vps:4500" },
  };

  it("passes a spawn, resume and fork input with skills, MCP servers and a target, as it came", () => {
    expect(decodeSpawnPlanInput(spawn, "spawn plan input")).toBe(spawn);
    const resume = { ...spawn, sessionId: "s1" };
    expect(decodeResumePlanInput(resume, "resume plan input")).toBe(resume);
    const fork = { ...resume, sourceCwd: "/src", transcriptPath: "/t.jsonl" };
    expect(decodeForkPlanInput(fork, "fork plan input")).toBe(fork);
    const continued = { ...fork, lastModel: { id: "alpha", effort: "high" } };
    expect(decodeForkPlanInput(continued, "fork plan input")).toBe(continued);
    const chosen = { ...spawn, modelChoice: { id: "alpha", effort: "high" } };
    expect(decodeSpawnPlanInput(chosen, "spawn plan input")).toBe(chosen);
    const bare = { paneId: "p", workspace: spawn.workspace, cwd: "/w" };
    expect(decodeSpawnPlanInput(bare, "spawn plan input")).toBe(bare);
  });

  it("refuses each nested part of a spawn input by its path", () => {
    const refused: [unknown, string][] = [
      [{ ...spawn, skills: { ...spawn.skills, dir: 7 } }, "spawn plan input.skills.dir: expected a string"],
      [{ ...spawn, skills: { ...spawn.skills, skills: "x" } }, "spawn plan input.skills.skills: expected an array"],
      [
        { ...spawn, skills: { ...spawn.skills, skills: [{ name: "a", content: 7 }] } },
        "spawn plan input.skills.skills[0].content: expected a string",
      ],
      [{ ...spawn, skills: "dir" }, "spawn plan input.skills: expected an object"],
      [{ ...spawn, mcp: { servers: "all" } }, "spawn plan input.mcp.servers: expected an array"],
      [{ ...spawn, mcp: { servers: [{ ...spawn.mcp.servers[0], args: "--mcp" }] } }, "spawn plan input.mcp.servers[0].args: expected an array of strings"],
      [{ ...spawn, mcp: { servers: [spawn.mcp.servers[0], { name: "x", transport: "sse", url: "u" }] } }, `spawn plan input.mcp.servers[1].transport: expected "stdio" or "http"`],
      [{ ...spawn, mcp: { servers: [{ ...spawn.mcp.servers[1], headers: { "X-A": 1 } }] } }, "spawn plan input.mcp.servers[0].headers.X-A: expected a string"],
      [{ ...spawn, mcp: { servers: [{ ...spawn.mcp.servers[0], deckSocket: "/k/mcp.sock" }] } }, "spawn plan input.mcp.servers[0].deckSocket: expected an object"],
      [{ ...spawn, mcp: { servers: [{ ...spawn.mcp.servers[0], deckSocket: { client: "s" } }] } }, "spawn plan input.mcp.servers[0].deckSocket.path: expected a string"],
      [{ ...spawn, mcp: { servers: [{ ...spawn.mcp.servers[0], deckSocket: { path: "/k", client: 7 } }] } }, "spawn plan input.mcp.servers[0].deckSocket.client: expected a string"],
      [{ ...spawn, target: { kind: "ssh", endpoint: "e" } }, `spawn plan input.target.kind: expected "nativeServer"`],
      [{ ...spawn, workspace: { id: "ws-1" } }, "spawn plan input.workspace: expected a workspace ref"],
      [{ ...spawn, yolo: "yes" }, "spawn plan input.yolo: expected a boolean"],
      [{ ...spawn, role: 42 }, "spawn plan input.role: expected a string"],
      [{ ...spawn, modelChoice: { id: "" } }, "spawn plan input.modelChoice"],
      [{ ...spawn, modelChoice: { id: "alpha", effort: 3 } }, "spawn plan input.modelChoice"],
    ];
    for (const [input, message] of refused) {
      expect(() => decodeSpawnPlanInput(input, "spawn plan input")).toThrow(`malformed ${message}`);
    }
    expect(() => decodeResumePlanInput(spawn, "resume plan input")).toThrow("malformed resume plan input.sessionId: expected a string");
    expect(() => decodeResumePlanInput({ ...spawn, sessionId: "s", lastModel: { id: "" } }, "resume plan input")).toThrow("malformed resume plan input.lastModel");
    expect(() => decodeForkPlanInput({ ...spawn, sessionId: "s" }, "fork plan input")).toThrow("malformed fork plan input.sourceCwd: expected a string");
  });
});

describe("isGitBlobAnswer", () => {
  it("takes a stored file, a binary one, or the null that says it is not there", () => {
    expect(isGitBlobAnswer({ text: "x\n", isBinary: false, truncated: true })).toBe(true);
    expect(isGitBlobAnswer({ text: null, isBinary: true, truncated: false })).toBe(true);
    expect(isGitBlobAnswer(null)).toBe(true);
  });

  it("refuses anything else", () => {
    expect(isGitBlobAnswer(undefined)).toBe(false);
    expect(isGitBlobAnswer({ text: "x", truncated: false })).toBe(false);
    expect(isGitBlobAnswer({ text: 1, isBinary: false, truncated: false })).toBe(false);
  });

  it("passes an external plugin's read options through — inflate included — and refuses a malformed one", () => {
    expect(decodeReadFileOptions(undefined)).toBeUndefined();
    expect(decodeReadFileOptions({ maxBytes: 5, offset: 1, inflate: true })).toEqual({
      maxBytes: 5,
      offset: 1,
      inflate: true,
    });
    expect(decodeReadFileOptions({ maxBytes: 5 })).toEqual({ maxBytes: 5 });
    expect(() => decodeReadFileOptions({ inflate: "yes" })).toThrow(/inflate/);
  });
});
