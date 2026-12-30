import { describe, expect, it } from "vitest";
import type { RpcCall } from "@keepdeck/plugin-api";
import { prepareSession, restorePair } from "./prepare";

const CWD = "/link/repo";
const PAIR = { id: "deep", effort: "high" };

type Answer = (call: RpcCall) => unknown;

/** `kimi acp` as 2.11.0 answers, and what it was asked. `other` answers in
 * its place where it has something to say. */
function kimi(other: Answer = () => undefined, pwd = { ok: true, stdout: "/real/repo\n" }) {
  const asked: unknown[] = [];
  const set: Record<string, unknown> = { model: "plain", thinking: "off" };
  const answer: Answer = ({ method, params }) => {
    if (method === "session/new") return { sessionId: "session_1" };
    if (method === "session/close" || method === "session/resume") return {};
    const { configId, value } = Object(params);
    set[configId] = value;
    return { configOptions: Object.entries(set).map(([id, currentValue]) => ({ id, currentValue })) };
  };
  const ports = {
    services: {
      exec: {
        read: async ({ cwd }: { cwd?: string }) => {
          expect(cwd).toBe(CWD);
          return pwd;
        },
      },
      rpc: {
        request: async (call: RpcCall) => {
          asked.push([call.server, call.method, call.params]);
          return { result: JSON.stringify(other(call) ?? answer(call)), sentAt: 0 };
        },
      },
    },
  };
  return { ports, asked };
}

const NEW = ["acp", "session/new", { cwd: "/real/repo", mcpServers: [] }];
const set = (configId: string, value: string) => ["acp", "session/set_config_option", { sessionId: "session_1", configId, value }];
const CLOSE = ["acp", "session/close", { sessionId: "session_1" }];
/** Answers `value` to a call of the option or method named. */
const at = (what: string, value: () => unknown): Answer => ({ method, params }) =>
  method === what || Object(params).configId === what ? value() : undefined;
const fail = (message: string) => () => {
  throw new Error(message);
};

describe("a session prepared on a chosen model", () => {
  it("is made under the folder's real path, set and let go of, in that order", async () => {
    const both = kimi();
    expect(await prepareSession(both.ports, CWD, PAIR)).toBe("session_1");
    expect(both.asked).toEqual([NEW, set("model", "deep"), set("thinking", "high"), CLOSE]);

    const model = kimi();
    await prepareSession(model.ports, CWD, { id: "deep" });
    expect(model.asked).toEqual([NEW, set("model", "deep"), CLOSE]);
  });

  it.each<[string, Answer, string, number]>([
    ["a model kimi refuses", at("model", fail("kimi acp error -32603: Internal error")), 'Kimi did not take the model "deep": kimi acp error -32603: Internal error', 3],
    ["another model in the answer", at("model", () => ({ configOptions: [{ id: "model", currentValue: "plain" }] })), 'Kimi did not take the model "deep"', 3],
    ["an effort kimi refuses", at("thinking", fail("no")), 'Kimi did not take the effort "high" for "deep": no', 4],
    ["an answer without the effort", at("thinking", () => ({ configOptions: [{ id: "model", currentValue: "deep" }] })), 'Kimi did not take the effort "high" for "deep"', 4],
    ["a session kimi keeps", at("session/close", fail("busy")), "Kimi did not let go of the session: busy", 4],
  ])("stops the start, and closes what it made: %s", async (_what, other, said, calls) => {
    const { ports, asked } = kimi(other);
    await expect(prepareSession(ports, CWD, PAIR)).rejects.toThrow(new Error(said));
    expect(asked).toHaveLength(calls);
    expect(asked[asked.length - 1]).toEqual(CLOSE);
  });

  it("reports the first error where the close fails too", async () => {
    const { ports } = kimi((call) => at("model", fail("first"))(call) ?? at("session/close", fail("second"))(call));
    await expect(prepareSession(ports, CWD, PAIR)).rejects.toThrow("first");
  });

  it("has nothing to close where none was made, and says nothing of kimi's output", async () => {
    const died = kimi(at("session/new", fail("kimi acp stopped; stderr: secret")));
    await expect(prepareSession(died.ports, CWD, PAIR)).rejects.toThrow(
      new Error("Kimi did not make a session for the chosen model: kimi acp stopped"),
    );
    const unnamed = kimi(at("session/new", () => ({ sessionId: "" })));
    await expect(prepareSession(unnamed.ports, CWD, PAIR)).rejects.toThrow("did not make a session");
    for (const { asked } of [died, unnamed]) expect(asked).toEqual([NEW]);
    const lost = kimi(undefined, { ok: false, stdout: "" });
    await expect(prepareSession(lost.ports, CWD, PAIR)).rejects.toThrow("real path");
    expect(lost.asked).toEqual([]);
  });
});

describe("a fork put on its source's pair", () => {
  const RESUME = ["acp", "session/resume", { sessionId: "session_1", cwd: "/real/repo", mcpServers: [] }];
  const both = [RESUME, set("model", "deep"), set("thinking", "high"), CLOSE];
  const restore = async ({ ports }: ReturnType<typeof kimi>) => {
    const warned: string[] = [];
    await restorePair(ports, CWD, "session_1", PAIR, (what) => warned.push(what));
    return warned;
  };

  it("has both set, though kimi names them as the current ones", async () => {
    const configOptions = [{ id: "model", currentValue: "deep" }, { id: "thinking", currentValue: "high" }];
    const fork = kimi(at("session/resume", () => ({ configOptions })));
    expect(await restore(fork)).toEqual([]);
    expect(fork.asked).toEqual(both);
  });

  it.each<[string, Answer, string, unknown[]]>([
    ["the model", at("model", fail("gone")), 'Kimi did not take the model "deep": gone', [RESUME, both[1], CLOSE]],
    ["the effort", at("thinking", fail("gone")), 'Kimi did not take the effort "high" for "deep": gone', both],
    ["the session", at("session/resume", fail("no; stderr: secret")), "Kimi did not open the session: no", [RESUME]],
  ])("warns and goes on where kimi refuses %s", async (_what, other, said, asked) => {
    const fork = kimi(other);
    expect(await restore(fork)).toEqual([said]);
    expect(fork.asked).toEqual(asked);
  });

  it("fails where kimi may still hold the session", async () => {
    await expect(restore(kimi(at("session/close", fail("busy"))))).rejects.toThrow("did not let go of the session: busy");
  });
});
