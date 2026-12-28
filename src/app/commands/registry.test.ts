import { describe, expect, it, vi } from "vitest";
import type { CommandSpec, JournalEntry } from "../../domain/commands";
import { CommandRefusal, commandFailed } from "../../presentation/commandFailure";
import { createCommandRegistry } from "./registry";

const PERSON = { kind: "plugin", pluginId: "keepdeck.voice" } as const;

function spawnSpec(overrides: Partial<CommandSpec> = {}): CommandSpec {
  return {
    id: "agent.spawn",
    title: "Spawn agent",
    args: [
      { name: "workspace", type: "string", required: true, description: "ws" },
      { name: "task", type: "string", description: "prompt" },
    ],
    run: () => ({ paneId: "p1" }),
    ...overrides,
  };
}

describe("createCommandRegistry", () => {
  it("registers, lists without handlers, and unregisters", () => {
    const reg = createCommandRegistry();
    const off = reg.register(spawnSpec());
    expect(reg.has("agent.spawn")).toBe(true);
    expect(reg.list()).toEqual([
      {
        id: "agent.spawn",
        title: "Spawn agent",
        args: spawnSpec().args,
      },
    ]);
    off();
    expect(reg.has("agent.spawn")).toBe(false);
  });

  it("throws on duplicate and invalid ids — wiring bugs, not runtime errors", () => {
    const reg = createCommandRegistry();
    reg.register(spawnSpec());
    expect(() => reg.register(spawnSpec())).toThrow(/already registered/);
    expect(() => reg.register(spawnSpec({ id: "spawn" }))).toThrow(/invalid/);
  });

  it("a stale unregister does not tear down a newer registration", () => {
    const reg = createCommandRegistry();
    const offOld = reg.register(spawnSpec());
    offOld();
    reg.register(spawnSpec({ title: "Newer" }));
    offOld();
    expect(reg.has("agent.spawn")).toBe(true);
  });

  it("executes a command and returns its serializable value", async () => {
    const reg = createCommandRegistry();
    reg.register(spawnSpec());
    const result = await reg.execute(
      "agent.spawn",
      { workspace: "web", task: "fix header" },
      PERSON,
    );
    expect(result).toEqual({ ok: true, value: { paneId: "p1" } });
  });

  it("normalizes a void handler result to null", async () => {
    const reg = createCommandRegistry();
    reg.register(spawnSpec({ run: () => undefined }));
    const result = await reg.execute("agent.spawn", { workspace: "w" }, PERSON);
    expect(result).toEqual({ ok: true, value: null });
  });

  it("rejects an unknown command", async () => {
    const reg = createCommandRegistry();
    const result = await reg.execute("agent.spawn", {}, PERSON);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.code).toBe("unknown-command");
  });

  it("rejects invalid args without running the handler", async () => {
    const run = vi.fn();
    const reg = createCommandRegistry();
    reg.register(spawnSpec({ run }));
    const result = await reg.execute("agent.spawn", {}, PERSON);
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.code).toBe("invalid-args");
    expect(run).not.toHaveBeenCalled();
  });

  it("reports a deliberate host refusal with its message", async () => {
    const reg = createCommandRegistry();
    reg.register(
      spawnSpec({
        run: () => {
          throw new CommandRefusal("no such workspace");
        },
      }),
    );
    const result = await reg.execute("agent.spawn", { workspace: "x" }, PERSON);
    expect(result).toEqual({
      ok: false,
      error: { code: "failed", message: "no such workspace" },
    });
  });

  it("never relays arbitrary exceptions or a plugin's claim to a public refusal", async () => {
    const marker = "private-source-9fd8";
    for (const thrown of [marker, new Error(marker), { message: marker }, new CommandRefusal(marker)]) {
      const reg = createCommandRegistry();
      reg.register(spawnSpec({
        plugin: thrown instanceof CommandRefusal ? "example" : undefined,
        run: () => { throw thrown; },
      }));
      const result = await reg.execute("agent.spawn", { workspace: "web" }, PERSON);
      expect(result).toEqual({ ok: false, error: { code: "failed", message: commandFailed } });
    }
  });

  it("journals every attempt — rejections included — with source and clock", async () => {
    let t = 0;
    const reg = createCommandRegistry({ now: () => ++t });
    reg.register(spawnSpec());
    await reg.execute("agent.spawn", { workspace: "web" }, PERSON);
    await reg.execute("nope.nope", {}, { kind: "plugin", pluginId: "voice" });
    await reg.execute("agent.spawn", {}, { kind: "plugin", pluginId: "mcp" });

    const entries = reg.journal();
    expect(entries[1].commandId).toBeNull();
    expect(entries.map((e) => [e.seq, e.at, e.outcome])).toEqual([
      [1, 1, "ok"],
      [2, 2, "error"],
      [3, 3, "error"],
    ]);
    expect(entries[1].source).toEqual({ kind: "plugin", pluginId: "voice" });
    expect(entries[2].errorCode).toBe("invalid-args");
  });

  it("caps the journal, dropping oldest entries", async () => {
    const reg = createCommandRegistry({ journalCap: 2 });
    reg.register(spawnSpec({ args: [] , run: () => null }));
    await reg.execute("agent.spawn", {}, PERSON);
    await reg.execute("agent.spawn", {}, PERSON);
    await reg.execute("agent.spawn", {}, PERSON);
    expect(reg.journal().map((e) => e.seq)).toEqual([2, 3]);
  });

  it("notifies onDidExecute with the journal entry and honors unsubscribe", async () => {
    const reg = createCommandRegistry();
    reg.register(spawnSpec());
    const seen: JournalEntry[] = [];
    const off = reg.onDidExecute((e) => seen.push(e));
    await reg.execute("agent.spawn", { workspace: "web" }, PERSON);
    off();
    await reg.execute("agent.spawn", { workspace: "web" }, PERSON);
    expect(seen).toHaveLength(1);
    expect(seen[0].commandId).toBe("agent.spawn");
  });

  it("a throwing listener cannot flip a succeeded command's outcome", async () => {
    const reported = vi.fn();
    const reg = createCommandRegistry({
      onListenerError: reported,
    });
    reg.register(spawnSpec());
    const seen: JournalEntry[] = [];
    reg.onDidExecute(() => {
      throw new Error("broken subscriber");
    });
    reg.onDidExecute(async () => { throw new Error("private asynchronous failure"); });
    reg.onDidExecute((e) => seen.push(e));

    // The command's side effects already happened by the time listeners run —
    // an {ok:false} here would invite the caller to re-run a done (possibly
    // destructive) action.
    const result = await reg.execute("agent.spawn", { workspace: "web" }, PERSON);
    expect(result.ok).toBe(true);
    // One journal entry, outcome "ok" — not a second "error" re-record.
    expect(reg.journal().map((e) => e.outcome)).toEqual(["ok"]);
    // The broken listener doesn't starve the one after it, and is reported.
    expect(seen).toHaveLength(1);
    expect(reported.mock.calls).toEqual([[], []]);
  });

  it("a throwing listener cannot turn a refusal into a rejection", async () => {
    const reg = createCommandRegistry();
    reg.onDidExecute(() => {
      throw new Error("broken subscriber");
    });

    // Refusal paths record outside execute's try — unguarded, the throw would
    // escape and break the documented "returns a result" contract that RPC
    // callers rely on.
    const result = await reg.execute("nope.nope", {}, PERSON);
    expect(result).toMatchObject({ ok: false, error: { code: "unknown-command" } });
  });
});
