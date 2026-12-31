import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync, type FSWatcher } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { admitMail } from "@keepdeck/plugin-api";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { startDeck } from "../../../scripts/reporterHarness";
import { DECK_SOCKET_ENV, encodeDeckSocket } from "../resources/keepdeck-plugin/deck-socket.js";
import { HEARTBEAT_MS, writeForeground } from "../resources/keepdeck-plugin/foreground.js";
import { OPENCODE_MAIL_CHANNELS, renderOpencodeMail } from "./mail";
import { opencodeModel } from "./reportedModel";
import { attributeOpencodeEvent, normalizeOpencodeStatus } from "./status";
import { READY_EVENT } from "../resources/keepdeck-plugin/events.js";
import { present } from "@keepdeck/plugin-api/testing";

/** Every directory watcher the plugin opens, and those it closed. A watcher
 * left running after cleanup shows nothing a test could wait for — it only
 * follows a screen or a ring nobody makes — so the cleanup case counts them.
 * The real `watch` underneath: what it watches still fires. */
const watchers = vi.hoisted(() => ({ opened: [] as FSWatcher[], closed: [] as FSWatcher[] }));
vi.mock("node:fs", async (importOriginal) => {
  const actual = await importOriginal<typeof import("node:fs")>();
  return {
    ...actual,
    watch: (path: string, listener: () => void) => {
      const watcher = actual.watch(path, listener);
      watchers.opened.push(watcher);
      watcher.on("close", () => watchers.closed.push(watcher));
      return watcher;
    },
  };
});

/**
 * KeepDeck's plugin on opencode 2.x, driven through a stand-in of the
 * `setup(context)` domains it uses — shapes from packages/plugin/src/promise
 * at v2.1.2 — against a stand-in deck on a real socket.
 */

/** A bus a test pushes 2.x events into, optionally with a session log position. */
function createBus() {
  const queued: unknown[] = [];
  let wake: (() => void) | undefined;
  return {
    push(type: string, data: Record<string, unknown>, created?: number, durable?: { aggregateID: string; seq: unknown }) {
      queued.push({ id: `evt_${queued.length}`, type, created, data, ...(durable && { durable: { ...durable, version: 1 } }) });
      wake?.();
    },
    async *subscribe() {
      for (;;) {
        while (queued.length > 0) yield queued.shift();
        await new Promise<void>((resume) => (wake = resume));
      }
    },
  };
}

type Hook = (event: unknown) => Promise<void> | void;

/** What `session.get` answers with: a session made on the default has no
 * model of its own. */
interface SessionInfo {
  id: string;
  parentID?: string;
  agent?: string;
  model?: { providerID: string; id: string };
  location?: unknown;
}

/** The 2.x domains the plugin touches, recording what it does with them. */
function createContext(parents: Record<string, string | undefined> = {}) {
  const bus = createBus();
  const hooks: Record<string, Hook> = {};
  const prompts: { sessionID: string; text: string }[] = [];
  const synthetics: { sessionID: string; text: string; resume?: boolean }[] = [];
  /** Both kinds of write into a session, in the order they were made. */
  const writes: string[] = [];
  const created: Record<string, unknown>[] = [];
  const interrupted: string[] = [];
  /** What a session the plugin creates does once it exists — as opencode
   * does, announce it on the bus (overridable per test). */
  const onCreate = { announce: true };
  /** The assistant messages opencode has saved, by id. */
  const messages: Record<string, unknown> = {};
  /** Where a session lies, when that is not `/repo`. */
  const locations: Record<string, unknown> = {};
  const context = {
    event: { subscribe: () => bus.subscribe() },
    session: {
      get: async ({ sessionID }: { sessionID: string }): Promise<SessionInfo> => ({
        id: sessionID,
        parentID: parents[sessionID],
        agent: "build",
        model: { providerID: "fixture", id: "probe" },
        location: sessionID in locations ? locations[sessionID] : { directory: "/repo" },
      }),
      message: {
        get: async ({ messageID }: { messageID: string }) => {
          if (!messages[messageID]) throw new Error("no such message");
          return messages[messageID];
        },
      },
      create: async (input: Record<string, unknown>) => {
        created.push(input);
        const id = `ses_made${created.length}`;
        if (onCreate.announce) bus.push("session.created", { sessionID: id });
        return { id };
      },
      interrupt: async ({ sessionID }: { sessionID: string }) => {
        interrupted.push(sessionID);
        return true;
      },
      // As opencode does: a prompt runs every plugin's prompt hook before it
      // is taken in — this courier's own included.
      prompt: async (input: { sessionID: string; text: string; metadata?: unknown }) => {
        const event = { sessionID: input.sessionID, prompt: { text: input.text }, metadata: input.metadata };
        await hooks["session.prompt"]?.(event);
        prompts.push({ sessionID: input.sessionID, text: event.prompt.text });
        writes.push(`prompt ${input.sessionID}`);
        return {};
      },
      synthetic: async (input: { sessionID: string; text: string; resume?: boolean }) => {
        synthetics.push(input);
        writes.push(`synthetic ${input.sessionID}`);
        return {};
      },
      hook: async (name: string, callback: Hook) => {
        hooks[`session.${name}`] = callback;
        return { dispose: async () => {} };
      },
    },
    tool: {
      hook: async (name: string, callback: Hook) => {
        hooks[`tool.${name}`] = callback;
        return { dispose: async () => {} };
      },
    },
    model: {
      // The shape 2.1.2 answers with (measured, task-375).
      list: async () => ({
        location: { directory: "/repo" },
        data: [{ id: "probe", providerID: "fixture", limit: { context: 200_000 } }],
      }),
    },
  };
  return { context, bus, hooks, prompts, synthetics, writes, created, interrupted, onCreate, messages, locations };
}

/** Taken before any case fakes timers: the test's own waiting is on real
 * time, whatever clock the plugin runs on. */
const realSetTimeout = globalThis.setTimeout;
const realSetInterval = globalThis.setInterval;
const realClearInterval = globalThis.clearInterval;
const tick = () => new Promise((resolve) => realSetTimeout(resolve, 1));

describe("KeepDeck's plugin on opencode 2.x", () => {
  let dir: string;
  let deck: Awaited<ReturnType<typeof startDeck>>;
  /** Answers the deck hands out, in order, to an admitted mail ask. */
  let pending: unknown[];
  /** Every mail ask, as the deck received it. */
  let asked: { type: string; target: string }[];
  let setup: (context: unknown) => Promise<(() => void) | undefined>;
  /** What each setup handed back for opencode to clean up with. */
  let cleanups: (() => void)[];
  let drained: () => Promise<void>;
  let ambientSkipsApprovals: string | undefined;

  /** Through the deck's own admission, on opencode's own attribution. */
  const answerAsk: NonNullable<Parameters<typeof startDeck>[0]> = (envelope) => {
    const type = envelope?.payload?.event?.type;
    if (type !== "mail.ask" && type !== "mail.ask.tool") return { status: 204 };
    asked.push(envelope.payload.event);
    const admitted = admitMail(
      {
        attribute: attributeOpencodeEvent,
        mail: { channels: OPENCODE_MAIL_CHANNELS, render: renderOpencodeMail },
      },
      envelope.payload,
    );
    if ("refused" in admitted) return { status: 204 };
    const answer = pending.shift();
    return answer === undefined ? { status: 204 } : { status: 200, body: JSON.stringify(answer) };
  };

  beforeEach(async () => {
    vi.resetModules();
    watchers.opened.length = 0;
    watchers.closed.length = 0;
    // Resource JS — shipped to, and loaded by, the user's opencode
    // process; loaded fresh, as a new pane's process would.
    const { setupV2 } = await import("../resources/keepdeck-plugin/opencode-v2.js");
    cleanups = [];
    setup = async (context: unknown) => {
      const cleanup = await setupV2(context);
      if (typeof cleanup === "function") cleanups.push(cleanup);
      return cleanup;
    };
    ({ drained } = await import("../resources/keepdeck-plugin/keepdeck-bridge.js"));
    dir = mkdtempSync(join(tmpdir(), "kd-v2-"));
    pending = [];
    asked = [];
    deck = await startDeck(answerAsk);
    process.env.KEEPDECK_BRIDGE = JSON.stringify({ v: 3, dir, pane: "pane-3", token: "tok", socket: deck.socket });
    ambientSkipsApprovals = process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS;
    delete process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS;
  });

  afterEach(async () => {
    for (const cleanup of cleanups) cleanup();
    delete process.env.KEEPDECK_BRIDGE;
    delete process.env.KEEPDECK_OPENCODE_SESSION;
    if (ambientSkipsApprovals === undefined) delete process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS;
    else process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = ambientSkipsApprovals;
    await deck.close();
    rmSync(dir, { recursive: true, force: true });
  });

  /** Every envelope the plugin posted, once everything pushed so far was
   * handled. */
  const posted = async () => {
    await deck.settled();
    await drained();
    await deck.settled();
    return deck.envelopes;
  };
  /** Wait for `done` — something a real watcher, a timer or the deck brings.
   * Its ceiling fails the case: a wait that runs it out is waiting for the
   * wrong thing, and passing anyway would hide it. */
  const until = async (done: () => boolean, rounds = 2_000) => {
    for (let round = 0; round < rounds && !done(); round++) await tick();
    if (!done()) throw new Error("until: waited out its ceiling for something that never came");
  };
  /** Ring, and have it heard before this returns, whatever the real
   * watcher does with the write: it can drop the event, and the heartbeat
   * that finds the file then is a second away, or moves the clock a case
   * orders things by. How a ring is noticed is doorbell.test.ts's. */
  const ring = () => {
    const wake = join(dir, "mail.wake");
    writeFileSync(wake, "");
    for (const watcher of watchers.opened) watcher.emit("change", "rename", "mail.wake");
    expect(existsSync(wake)).toBe(false);
  };
  /** What the plugin reported of the bus — the courier's asks and the
   * startup's own word that the agent is at its prompt set aside. */
  const reported = async () =>
    (await posted()).filter((envelope) => {
      const type = envelope?.payload?.event?.type;
      return type?.startsWith?.("mail.") !== true && type !== READY_EVENT;
    });
  const ofType = (all: typeof deck.envelopes, type: string) => all.filter((envelope) => envelope.type === type);
  const lastOf = (all: typeof deck.envelopes) => all[all.length - 1];
  const stepsPosted = () => ofType(deck.envelopes, "agent.report").flatMap((report) => report.payload.steps ?? []);
  /** What the plugin's model reader makes of everything posted so far. */
  const models = () =>
    ofType(deck.envelopes, "agent.report").flatMap((report) => opencodeModel.normalize(report.payload) ?? []);
  const selected = (sessionID: string, id: string, variant?: string) => ({
    sessionID,
    model: { providerID: "fixture", id, variant },
  });
  const binding = (envelope: (typeof deck.envelopes)[number]) => ({
    sessionId: envelope.payload.sessionId,
    source: envelope.payload.source,
  });

  describe("binding", () => {
    it("binds the pane to its first conversation, and a later one as continuing", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_b" });

      expect(ofType(await reported(), "session.bound").map(binding)).toEqual([
        { sessionId: "ses_a", source: "startup" },
        { sessionId: "ses_b", source: "new" },
      ]);
    });

    it("binds a resumed pane, which fires no session.created, from its first turn", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.execution.started", { sessionID: "ses_resumed" });

      const all = await reported();
      expect(ofType(all, "session.bound").map(binding)).toEqual([
        { sessionId: "ses_resumed", source: "startup" },
      ]);
    });

    it("binds a pane resumed into a known session at once, before that session says anything", async () => {
      // The launch names the session in the environment too (src/launch.ts):
      // the plugin's process never sees `-s`. Without it the pane waits for
      // the session's first event, and mail with it.
      process.env.KEEPDECK_OPENCODE_SESSION = "ses_r";
      const { context } = createContext();
      await setup(context);

      expect(ofType(await reported(), "session.bound").map(binding)).toEqual([
        { sessionId: "ses_r", source: "startup" },
      ]);
    });

    it("delivers a ring that was waiting before the resumed pane's plugin started", async () => {
      // The deck rang while opencode was still loading; the ring is on disk,
      // and the pane must already know where it goes when it is taken.
      process.env.KEEPDECK_OPENCODE_SESSION = "ses_r";
      pending.push({ v: 1, prompt: "while you were away" });
      writeFileSync(join(dir, "mail.wake"), "");
      const { context, prompts } = createContext();
      await setup(context);
      await until(() => prompts.length > 0);

      expect(prompts).toEqual([{ sessionID: "ses_r", text: "while you were away" }]);
    });

    it("holds the mail, not loses it, when the resumed session is gone", async () => {
      // Deleted between being recorded and being resumed: opencode cannot
      // find it, and writing into it fails. The deck would count the mail as
      // delivered — so it is not asked for until the session exists.
      process.env.KEEPDECK_OPENCODE_SESSION = "ses_gone";
      pending.push({ v: 1, prompt: "do not drop me" });
      writeFileSync(join(dir, "mail.wake"), "");
      const { context, prompts } = createContext();
      let lookedUp!: () => void;
      const lookup = new Promise<void>((resolve) => (lookedUp = resolve));
      let lookups = 0;
      context.session.get = async () => {
        // The reporter reads its model first; the courier's lookup follows.
        if (++lookups === 2) lookedUp();
        throw new Error("Session not found: ses_gone");
      };
      await setup(context);
      // The plugin looked the session up and found it gone: whatever it does
      // with the waiting mail follows from that, and is on the wire by now.
      await lookup;
      await reported();

      expect(asked).toEqual([]);
      expect(pending).toHaveLength(1);
      expect(prompts).toEqual([]);
    });

    it("binds to the conversation, not the subagent, when a subagent speaks first", async () => {
      const { context, bus } = createContext({ ses_child: "ses_root" });
      await setup(context);
      bus.push("session.step.started", { sessionID: "ses_child", model: { id: "probe", providerID: "fixture" } });

      expect(ofType(await reported(), "session.bound").map((e) => e.payload.sessionId)).toEqual(["ses_root"]);
    });
  });

  describe("status", () => {
    it("says the agent is at its prompt as the plugin starts — a resumed pane too, before any event", async () => {
      // 2.x binds a resumed root at startup and says nothing else until it
      // works; this is the pane's only word before its first turn.
      process.env.KEEPDECK_OPENCODE_SESSION = "ses_r";
      const { context } = createContext();
      await setup(context);
      const statuses = ofType(await posted(), "agent.status");
      expect(statuses.map((e) => e.payload.event.type)).toEqual([READY_EVENT]);
      expect(normalizeOpencodeStatus(statuses[0].payload, 9)).toEqual({ kind: "ready", at: 9 });
    });

    it("forwards the pane's turn events whole, its data as properties", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.execution.started", { sessionID: "ses_a" });
      bus.push("session.execution.interrupted", { sessionID: "ses_a", reason: "user" });

      expect(ofType(await reported(), "agent.status").map((e) => e.payload.event)).toEqual([
        { type: "session.execution.started", properties: { sessionID: "ses_a" } },
        { type: "session.execution.interrupted", properties: { sessionID: "ses_a", reason: "user" } },
      ]);
    });

    it("states the old conversation's ending even when a new one begins right behind it", async () => {
      // The server answers slowly, so the reporter is still busy with the
      // first turn when the bus has already moved on. Nothing but the
      // reporter may move the pane meanwhile, or the old turn's ending is
      // read against the new conversation and dropped — the pane stays
      // "working" on a conversation that ended.
      const { context, bus } = createContext();
      const answer = context.session.get;
      context.session.get = async (input: { sessionID: string }) => {
        await tick();
        return answer(input);
      };
      await setup(context);
      bus.push("session.execution.started", { sessionID: "ses_a" });
      bus.push("session.execution.succeeded", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_b" });
      // The last of the three is reported, whatever became of the second.
      await until(() => ofType(deck.envelopes, "session.bound").some((e) => e.payload.sessionId === "ses_b"));

      expect(ofType(await reported(), "agent.status").map((e) => e.payload.event.type)).toEqual([
        "session.execution.started",
        "session.execution.succeeded",
      ]);
    });

    it("keeps a subagent's turns off the pane", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_a" });
      bus.push("session.execution.started", { sessionID: "ses_kid" });

      expect(ofType(await reported(), "agent.status")).toEqual([]);
    });

    it("forwards approval prompts", async () => {
      const normal = createContext();
      await setup(normal.context);
      normal.bus.push("permission.asked", { sessionID: "ses_a", id: "per_1" });
      expect(ofType(await reported(), "agent.status")).toHaveLength(1);
    });

    it("drops approval prompts for a pane that skips them", async () => {
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const skipping = createContext();
      await setup(skipping.context);
      skipping.bus.push("permission.asked", { sessionID: "ses_a", id: "per_1" });
      skipping.bus.push("form.created", { form: { id: "frm_1", sessionID: "ses_a" } });
      // A form has no default answer to pick, so it still parks the pane.
      expect(ofType(await reported(), "agent.status").map((e) => e.payload.event.type)).toEqual(["form.created"]);
    });

    it("forwards the ask a policy requires of a person, and its reply, for a pane that skips the rest", async () => {
      // The TUI answers every ask for itself but a required one: the terminal
      // stands on that one, so the pane waits.
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const skipping = createContext();
      await setup(skipping.context);
      skipping.bus.push("permission.asked", { sessionID: "ses_a", id: "per_1" });
      skipping.bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_1", reply: "once" });
      skipping.bus.push("permission.asked", { sessionID: "ses_a", id: "per_2", metadata: { required: true } });
      skipping.bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_2", reply: "reject" });
      // A reply heard twice, or to an ask never heard, is not a resume.
      skipping.bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_2", reply: "reject" });
      skipping.bus.push("permission.replied", { sessionID: "ses_a", reply: "once" });

      expect(await approvals()).toEqual([
        ["permission.asked", "per_2"],
        ["permission.replied", "per_2"],
      ]);
    });

    /** The turn events that travelled, each by its type and the request or
     * session it names. */
    const approvals = async () =>
      ofType(await reported(), "agent.status").map((e) => {
        const { id, requestID, sessionID } = e.payload.event.properties;
        return [e.payload.event.type, id ?? requestID ?? sessionID];
      });
    const required = { required: true };

    it.each([
      { ending: "failed", detail: { error: { type: "provider_error", message: "429" } } },
      { ending: "succeeded", detail: {} },
      { ending: "interrupted", detail: { reason: "user" } },
    ])("keeps turn B and its approval when turn A's $ending arrives late", async ({ ending, detail }) => {
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { context, bus } = createContext();
      await setup(context);
      const sessionID = "ses_root";
      const at = (seq: number) => ({ aggregateID: sessionID, seq });
      bus.push("session.created", { sessionID });
      bus.push("session.execution.started", { sessionID }, 100, at(1));
      bus.push("session.execution.started", { sessionID }, 200, at(5));
      bus.push("permission.asked", { sessionID, id: "per_b", metadata: required });
      bus.push(`session.execution.${ending}`, { sessionID, ...detail }, 200, at(4));
      bus.push("session.execution.started", { sessionID }, 200, at(5));
      const ongoing = [
        ["session.execution.started", sessionID],
        ["session.execution.started", sessionID],
        ["permission.asked", "per_b"],
      ];
      expect(await approvals()).toEqual(ongoing);

      bus.push("session.execution.succeeded", { sessionID }, 300, at(8));
      bus.push("session.execution.succeeded", { sessionID }, 300, at(8));
      bus.push("session.execution.started", { sessionID }, 200, at(5));
      expect(await approvals()).toEqual([
        ...ongoing,
        ["permission.replied", "per_b"],
        ["session.execution.succeeded", sessionID],
      ]);
    });

    it("releases A's unanswered ask at the start of B and keeps another tab's ask", async () => {
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { context, bus } = createContext();
      await setup(context);
      const sessionID = "ses_root";
      const at = (seq: number) => ({ aggregateID: sessionID, seq });
      bus.push("session.created", { sessionID });
      bus.push("permission.asked", { sessionID: "ses_other", id: "per_other", metadata: required });
      bus.push("session.execution.started", { sessionID }, 100, at(1));
      bus.push("permission.asked", { sessionID, id: "per_a", metadata: required });
      bus.push("session.execution.started", { sessionID }, 200, at(5));
      bus.push("session.execution.interrupted", { sessionID, reason: "user" }, 150, at(4));
      bus.push("permission.asked", { sessionID, id: "per_b", metadata: required });
      bus.push("session.created", { sessionID: "ses_other" });
      expect(await approvals()).toEqual([
        ["session.execution.started", sessionID],
        ["permission.asked", "per_a"],
        ["permission.replied", "per_a"],
        ["session.execution.started", sessionID],
        ["permission.asked", "per_b"],
        ["permission.asked", "per_other"],
      ]);
    });

    it("keeps independent execution positions for tabs and subagents across switches", async () => {
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { context, bus } = createContext();
      await setup(context);
      const execution = (sessionID: string, type: string, seq: number) =>
        bus.push(`session.execution.${type}`, { sessionID }, undefined, { aggregateID: sessionID, seq });
      bus.push("session.created", { sessionID: "ses_a" });
      execution("ses_a", "started", 20);
      bus.push("session.created", { sessionID: "ses_b" });
      execution("ses_b", "started", 0);
      execution("ses_b", "started", 0);
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_b" });
      execution("ses_kid", "started", 50);
      bus.push("permission.asked", { sessionID: "ses_kid", id: "per_kid", metadata: required });
      execution("ses_kid", "succeeded", 49);
      const waiting = [
        ["session.execution.started", "ses_a"],
        ["session.execution.started", "ses_b"],
        ["permission.asked", "per_kid"],
      ];
      expect(await approvals()).toEqual(waiting);

      execution("ses_b", "succeeded", 1);
      bus.push("session.created", { sessionID: "ses_a" });
      execution("ses_a", "started", 19);
      execution("ses_a", "succeeded", 21);
      expect(await approvals()).toEqual([
        ...waiting,
        ["permission.replied", "per_kid"],
        ["session.execution.succeeded", "ses_b"],
        ["session.execution.succeeded", "ses_a"],
      ]);
    });

    it("preserves arrival order without a usable position and keeps the last proven position", async () => {
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { context, bus } = createContext();
      await setup(context);
      const sessionID = "ses_root";
      const at = (seq: unknown) => ({ aggregateID: sessionID, seq });
      const unpositioned = [
        undefined,
        { aggregateID: "ses_other", seq: 99 },
        at(-1),
        at(0.5),
        at("100"),
        at(Number.MAX_SAFE_INTEGER + 1),
      ];
      bus.push("session.created", { sessionID });
      bus.push("session.execution.started", { sessionID }, 100, at(5));
      bus.push("permission.asked", { sessionID, id: "per_a", metadata: required });
      for (const durable of unpositioned) bus.push("session.execution.started", { sessionID }, 50, durable);
      bus.push("session.execution.interrupted", { sessionID, reason: "user" }, 100, at(4));
      bus.push("session.execution.started", { sessionID }, 100, at(6));
      bus.push("session.execution.succeeded", { sessionID }, 50);
      expect(await approvals()).toEqual([
        ["session.execution.started", sessionID],
        ["permission.asked", "per_a"],
        ...unpositioned.map(() => ["session.execution.started", sessionID]),
        ["session.execution.started", sessionID],
        ["permission.replied", "per_a"],
        ["session.execution.succeeded", sessionID],
      ]);
    });

    it("keeps a required ask of a tab the pane does not show, and its reply, off the pane", async () => {
      // The TUI shows the asks of the open session and its subagents only.
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_b" });
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_b" });
      bus.push("permission.asked", { sessionID: "ses_a", id: "per_a", metadata: required });
      bus.push("permission.asked", { sessionID: "ses_kid", id: "per_kid", metadata: required });
      bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_a", reply: "once" });
      bus.push("permission.replied", { sessionID: "ses_kid", requestID: "per_kid", reply: "once" });

      expect(await approvals()).toEqual([
        ["permission.asked", "per_kid"],
        ["permission.replied", "per_kid"],
      ]);
    });

    it("holds the wait until the last required ask on screen is answered", async () => {
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("permission.asked", { sessionID: "ses_a", id: "per_1", metadata: required });
      bus.push("permission.asked", { sessionID: "ses_a", id: "per_2", metadata: required });
      bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_1", reply: "once" });
      bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_2", reply: "once" });

      // One wait, told once, and ended by the reply that leaves none.
      expect(await approvals()).toEqual([
        ["permission.asked", "per_1"],
        ["permission.replied", "per_2"],
      ]);
    });

    it("lets a required ask go with the turn that ended without answering it", async () => {
      // An interrupted ask vanishes without a reply; it must not hold up the
      // reply that ends the next turn's wait.
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("permission.asked", { sessionID: "ses_a", id: "per_1", metadata: required });
      bus.push("session.execution.interrupted", { sessionID: "ses_a", reason: "user" });
      bus.push("permission.asked", { sessionID: "ses_a", id: "per_2", metadata: required });
      bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_2", reply: "once" });

      expect(await approvals()).toEqual([
        ["permission.asked", "per_1"],
        ["permission.replied", "per_1"],
        ["session.execution.interrupted", "ses_a"],
        ["permission.asked", "per_2"],
        ["permission.replied", "per_2"],
      ]);
    });

    it("ends the wait on a subagent's required ask when the subagent's turn ends without a reply", async () => {
      // The conversation runs on; only the subagent's ask went.
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_a" });
      bus.push("permission.asked", { sessionID: "ses_kid", id: "per_kid", metadata: required });
      bus.push("session.execution.interrupted", { sessionID: "ses_kid", reason: "user" });
      // A background tab's turn ending says nothing of this one's wait.
      bus.push("permission.asked", { sessionID: "ses_kid", id: "per_kid2", metadata: required });
      bus.push("session.execution.interrupted", { sessionID: "ses_other", reason: "user" });
      // The conversation's own end takes its subagents' asks with it.
      bus.push("session.execution.interrupted", { sessionID: "ses_a", reason: "user" });

      expect(await approvals()).toEqual([
        ["permission.asked", "per_kid"],
        ["permission.replied", "per_kid"],
        ["permission.asked", "per_kid2"],
        ["permission.replied", "per_kid2"],
        ["session.execution.interrupted", "ses_a"],
      ]);
    });
  });

  describe("usage", () => {
    const tokens = (input: number) => ({ input, output: 10, reasoning: 0, cache: { read: 5, write: 0 } });
    const probe = { id: "probe", providerID: "fixture" };
    /** Every step the reports carried, in report order. */
    const reportedSteps = async () =>
      ofType(await reported(), "agent.report").flatMap((report) => report.payload.steps ?? []);

    it("reports each step of the conversation and its subagents as a call, and the root's context", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_a" });
      bus.push("session.step.started", { sessionID: "ses_a", assistantMessageID: "msg_a", model: probe, started: 100 });
      bus.push("session.step.started", {
        sessionID: "ses_kid",
        assistantMessageID: "msg_k",
        model: { id: "kid-model", providerID: "fixture" },
        started: 150,
      });
      bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_a", cost: 1, tokens: tokens(100) });
      bus.push("session.step.ended", { sessionID: "ses_kid", assistantMessageID: "msg_k", cost: 0.5, tokens: tokens(300) });

      expect(await reportedSteps()).toEqual([
        { id: "msg_a@100", sessionID: "ses_a", providerID: "fixture", modelID: "probe", created: 100, tokens: tokens(100) },
        {
          id: "msg_k@150",
          sessionID: "ses_kid",
          providerID: "fixture",
          modelID: "kid-model",
          created: 150,
          tokens: tokens(300),
        },
      ]);
      expect(lastOf(ofType(await reported(), "agent.report"))?.payload).toMatchObject({
        sessionId: "ses_a",
        windowTokens: 200_000,
        // The root's last finished step is what its context holds — never a
        // subagent's.
        contextTokens: 115,
      });
    });

    it("books each billed send of a retried step, and nothing for a send that was not billed", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.step.started", { sessionID: "ses_a", assistantMessageID: "msg_a", model: probe, started: 100 });
      bus.push("session.step.failed", { sessionID: "ses_a", assistantMessageID: "msg_a", tokens: tokens(40) });
      bus.push("session.step.started", { sessionID: "ses_a", assistantMessageID: "msg_a", model: probe, started: 200 });
      bus.push("session.step.failed", { sessionID: "ses_a", assistantMessageID: "msg_a" });
      bus.push("session.step.started", { sessionID: "ses_a", assistantMessageID: "msg_a", model: probe, started: 300 });
      bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_a", tokens: tokens(100) });

      expect((await reportedSteps()).map((step) => step.id)).toEqual(["msg_a@100", "msg_a@300"]);
    });

    /** The plugin loaded fresh, in a process of its own, knowing nothing of
     * what the one before it was told. */
    const takeOver = async (context: unknown) => {
      for (const cleanup of cleanups.splice(0)) cleanup();
      vi.resetModules();
      const { setupV2 } = await import("../resources/keepdeck-plugin/opencode-v2.js");
      ({ drained } = await import("../resources/keepdeck-plugin/keepdeck-bridge.js"));
      const cleanup = await setupV2(context);
      if (typeof cleanup === "function") cleanups.push(cleanup);
    };
    /** An assistant message as opencode saves it: `created` is the start of
     * its latest send, `completed` the moment that ended. */
    const saved = (created: number, completed?: number) => ({ type: "assistant", model: probe, time: { created, completed } });
    const ids = async () => (await reportedSteps()).map((step) => step.id);

    it("gives a step the same call id in the process that takes over from one replaced", async () => {
      const step = (bus: ReturnType<typeof createBus>) => {
        bus.push("session.step.started", { sessionID: "ses_a", assistantMessageID: "msg_a", model: probe, started: 100 });
        bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_a", tokens: tokens(100) }, 190);
      };
      const first = createContext();
      await setup(first.context);
      first.bus.push("session.created", { sessionID: "ses_a" });
      step(first.bus);
      expect(await ids()).toEqual(["msg_a@100"]);

      // It heard the step end, or begin and end: one id either way.
      const second = createContext();
      second.messages.msg_a = saved(100, 190);
      await takeOver(second.context);
      second.bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_a", tokens: tokens(100) }, 190);
      step(second.bus);
      expect(await ids()).toEqual(["msg_a@100", "msg_a@100", "msg_a@100"]);
    });

    it("books the steps that were running when it took over, a subagent's too, and what that subagent does next", async () => {
      // A subagent of a subagent: neither was ever named to this process.
      const { context, bus, messages } = createContext({ ses_kid: "ses_mid", ses_mid: "ses_a", ses_far: "ses_other" });
      process.env.KEEPDECK_OPENCODE_SESSION = "ses_a";
      await setup(context);
      Object.assign(messages, { msg_a: saved(100, 190), msg_k: saved(150, 195), msg_far: saved(160, 196) });
      bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_a", tokens: tokens(100) }, 190);
      bus.push("session.step.ended", { sessionID: "ses_kid", assistantMessageID: "msg_k", tokens: tokens(300) }, 195);
      // Another tab's subagent is asked about as well, and is not the pane's.
      bus.push("session.step.ended", { sessionID: "ses_far", assistantMessageID: "msg_far", tokens: tokens(9) }, 196);
      bus.push("session.step.started", { sessionID: "ses_kid", assistantMessageID: "msg_k2", model: probe, started: 200 });
      bus.push("session.step.ended", { sessionID: "ses_kid", assistantMessageID: "msg_k2", tokens: tokens(8) }, 210);

      expect(await reportedSteps()).toEqual([
        { id: "msg_a@100", sessionID: "ses_a", providerID: "fixture", modelID: "probe", created: 100, tokens: tokens(100) },
        { id: "msg_k@150", sessionID: "ses_kid", providerID: "fixture", modelID: "probe", created: 150, tokens: tokens(300) },
        { id: "msg_k2@200", sessionID: "ses_kid", providerID: "fixture", modelID: "probe", created: 200, tokens: tokens(8) },
      ]);
    });

    it("books no step whose start it can only guess, and the one after it", async () => {
      const { context, bus, messages } = createContext();
      process.env.KEEPDECK_OPENCODE_SESSION = "ses_a";
      await setup(context);
      Object.assign(messages, {
        // Sent again since: the start is the retry's.
        msg_retried: saved(200),
        // And that one is over too, before the first one's end was asked about.
        msg_ended_again: saved(200, 260),
        msg_user: { ...saved(100, 190), type: "user" },
        msg_no_model: { ...saved(100, 190), model: undefined },
        msg_no_start: { ...saved(100, 190), time: { completed: 190 } },
        msg_untimed: saved(100),
      });
      for (const id of ["msg_retried", "msg_ended_again", "msg_user", "msg_no_model", "msg_no_start", "msg_gone"]) {
        bus.push("session.step.failed", { sessionID: "ses_a", assistantMessageID: id, tokens: tokens(40) }, 190);
      }
      // An end that does not say when it was.
      bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_untimed", tokens: tokens(40) });
      bus.push("session.step.started", { sessionID: "ses_a", assistantMessageID: "msg_next", model: probe, started: 300 });
      bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_next", tokens: tokens(7) }, 310);

      expect(await ids()).toEqual(["msg_next@300"]);
    });

    it("books nothing of a step it did not hear begin on a host that does not hand out messages", async () => {
      const { context, bus } = createContext();
      process.env.KEEPDECK_OPENCODE_SESSION = "ses_a";
      const { message: _none, ...session } = context.session;
      await setup({ ...context, session });
      bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_a", tokens: tokens(100) }, 190);
      expect(await ids()).toEqual([]);
    });

    it("books a subagent already at work in the conversation the pane moves to", async () => {
      const { context, bus, messages } = createContext({ ses_kid: "ses_b" });
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_b" });
      bus.push("session.step.started", { sessionID: "ses_kid", assistantMessageID: "msg_k", model: probe, started: 100 });
      bus.push("session.created", { sessionID: "ses_b" });
      messages.msg_k = saved(100, 190);
      bus.push("session.step.ended", { sessionID: "ses_kid", assistantMessageID: "msg_k", tokens: tokens(300) }, 190);

      expect(await ids()).toEqual(["msg_k@100"]);
    });

    it("asks for a role, in a terminal of a shared server, only when the server has picked that terminal", async () => {
      const { context } = createContext();
      vi.stubEnv("OPENCODE_KEEPDECK_CHANNEL", dir);
      vi.stubEnv(DECK_SOCKET_ENV, encodeDeckSocket({ path: join(dir, "tools.sock"), client: "s" }));
      const { channelPath } = await import("../resources/keepdeck-plugin/shared-channel.js");
      const { default: tui } = await import("../resources/keepdeck-plugin/tui.js");
      const shown = { sessionID: "ses_a" };
      // A terminal that cannot list the deck's tools drops its connection.
      const tools = createServer((socket) => {
        socket.on("error", () => {});
        socket.once("data", () => socket.write(`${JSON.stringify({ result: { tools: [] } })}\n`));
      });
      await new Promise<void>((resolve) => tools.listen(join(dir, "tools.sock"), resolve));
      let pick = () => {};
      const server = createServer((socket) => {
        const send = (frame: Record<string, unknown>) => socket.write(`${JSON.stringify(frame)}\n`);
        socket.on("error", () => {});
        socket.once("data", () => send({ kind: "skills", state: "ready" }));
        pick = () => send({ kind: "mail", seq: 1, sessionID: "ses_a", revision: 1, afterTool: true });
      });
      await new Promise<void>((resolve) => server.listen(present(channelPath(dir), "the channel"), resolve));
      const listeners = new Map<string, (event: unknown) => void>();
      const stop = tui.setup({
        location: { directory: dir },
        // The client of a shared server has no hooks: those run in the server.
        client: { ...context, session: { ...context.session, hook: undefined }, tool: undefined },
        data: {
          on: (type: string, listener: (event: unknown) => void) => {
            listeners.set(type, listener);
            return () => listeners.delete(type);
          },
        },
        ui: { router: { current: () => ({ type: "session", ...shown }) } },
      } as Parameters<typeof tui.setup>[0]);
      try {
        await until(() => listeners.has("session.compaction.ended"));
        const say = (type: string) =>
          present(listeners.get(type), type)({ type, data: { sessionID: "ses_a" } });
        // Compacted while the user looks at another conversation.
        shown.sessionID = "ses_b";
        say("session.compaction.ended");
        shown.sessionID = "ses_a";
        say("session.execution.succeeded");
        ring();
        await until(() => asked.length > 1);
        for (const ask of asked) expect(ask).toEqual({ type: "mail.ask", target: "root" });
        // The compaction has waited for the ask that may bring a role.
        asked.length = 0;
        pick();
        await until(() => asked.length > 0);
        expect(asked).toEqual([{ type: "mail.ask.tool", target: "root", session: "ses_a", compacted: expect.any(Number) }]);
      } finally {
        stop?.();
        vi.unstubAllEnvs();
        await new Promise((resolve) => tools.close(resolve));
        await new Promise((resolve) => server.close(resolve));
      }
    });

    it("hears, in a terminal of a shared server, a selection and the subagents that ran before it, no other tab's", async () => {
      const { context, messages } = createContext({ ses_kid: "ses_a", ses_far: "ses_other" });
      vi.stubEnv("OPENCODE_KEEPDECK_CHANNEL", dir);
      vi.stubEnv(DECK_SOCKET_ENV, encodeDeckSocket({ path: join(dir, "none.sock"), client: "s" }));
      const { channelPath } = await import("../resources/keepdeck-plugin/shared-channel.js");
      const { default: tui } = await import("../resources/keepdeck-plugin/tui.js");
      // The server's side of the channel, which admits the terminal.
      const server = createServer((socket) => {
        socket.on("error", () => {});
        socket.once("data", () => socket.write(`${JSON.stringify({ kind: "skills", state: "ready" })}\n`));
      });
      await new Promise<void>((resolve) => server.listen(present(channelPath(dir), "the channel"), resolve));
      const listeners = new Map<string, (event: unknown) => void>();
      const shown = { sessionID: "ses_a" };
      const stop = tui.setup({
        location: { directory: dir },
        client: context,
        data: {
          on: (type: string, listener: (event: unknown) => void) => {
            listeners.set(type, listener);
            return () => listeners.delete(type);
          },
        },
        ui: { router: { current: () => ({ type: "session", ...shown }) } },
      } as Parameters<typeof tui.setup>[0]);
      try {
        await until(() => listeners.has("session.step.ended"));
        const end = (sessionID: string, id: string, created: number) =>
          present(listeners.get("session.step.ended"), "a listener for ended steps")({
            type: "session.step.ended",
            created,
            data: { sessionID, assistantMessageID: id, tokens: tokens(7) },
          });
        Object.assign(messages, { msg_far: saved(90, 180), msg_k: saved(100, 190) });
        end("ses_far", "msg_far", 180);
        end("ses_kid", "msg_k", 190);
        await until(() => stepsPosted().length > 0);
        // The user opens the other tab: its subagent was at work all along.
        shown.sessionID = "ses_other";
        messages.msg_far2 = saved(200, 290);
        end("ses_far", "msg_far2", 290);
        await until(() => stepsPosted().length > 1);

        expect(await ids()).toEqual(["msg_k@100", "msg_far2@200"]);
        present(listeners.get("session.model.selected"), "a listener for selections")({
          type: "session.model.selected",
          data: selected("ses_other", "big"),
        });
        await until(() => models().some((said) => said.choice.id === "fixture/big"));
      } finally {
        stop?.();
        vi.unstubAllEnvs();
        await new Promise((resolve) => server.close(resolve));
      }
    });

    it("leaves a step of the conversation it moved away from out of the new one", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.step.started", { sessionID: "ses_a", assistantMessageID: "msg_a", model: probe, started: 100 });
      await reported();
      bus.push("session.created", { sessionID: "ses_b" });
      bus.push("session.step.ended", { sessionID: "ses_a", assistantMessageID: "msg_a", tokens: tokens(100) });
      bus.push("session.step.started", { sessionID: "ses_b", assistantMessageID: "msg_b", model: probe, started: 400 });
      bus.push("session.step.ended", { sessionID: "ses_b", assistantMessageID: "msg_b", tokens: tokens(7) });

      expect((await reportedSteps()).map((step) => step.id)).toEqual(["msg_b@400"]);
      expect(lastOf(ofType(await reported(), "agent.report"))?.payload).toMatchObject({
        sessionId: "ses_b",
        contextTokens: 22,
      });
    });
  });

  describe("model", () => {
    const step = (bus: ReturnType<typeof createBus>, sessionID: string, id: string) =>
      bus.push("session.step.started", {
        sessionID,
        assistantMessageID: `msg_${id}`,
        model: { providerID: "fixture", id },
        started: 1,
      });
    const said = (sessionId: string, id: string, effort?: string) => ({
      sessionId,
      choice: { id: `fixture/${id}`, ...(effort && { effort }) },
    });

    it("says the conversation's model as it is bound, then each selection, and no other session's", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_a" });
      await until(() => models().length > 0);
      bus.push("session.model.selected", selected("ses_kid", "kid"));
      bus.push("session.model.selected", selected("ses_other", "other"));
      bus.push("session.model.selected", selected("ses_a", "big", "high"));
      bus.push("session.model.selected", selected("ses_a", "big", "default"));
      // It has a model of its own: what a step ran on is not the word on it.
      step(bus, "ses_a", "stepped");
      await reported();

      expect(models()).toEqual([said("ses_a", "probe"), said("ses_a", "big", "high"), said("ses_a", "big")]);
    });

    it("drops a read answered after a selection, after a move, or after the plugin stopped", async () => {
      const { context, bus } = createContext();
      const answer = context.session.get;
      const reads: (() => void)[] = [];
      context.session.get = (input: { sessionID: string }) =>
        new Promise((resolve) => reads.push(() => resolve(answer(input))));
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.model.selected", selected("ses_a", "newer"));
      await until(() => models().length > 0);
      reads[0]();
      await reported();
      bus.push("session.created", { sessionID: "ses_b" });
      bus.push("session.created", { sessionID: "ses_c" });
      await until(() => reads.length === 3);
      reads[1]();
      reads[2]();
      await until(() => models().length > 1);
      bus.push("session.created", { sessionID: "ses_d" });
      await until(() => reads.length === 4);
      for (const cleanup of cleanups.splice(0)) cleanup();
      reads[3]();
      await reported();

      expect(models()).toEqual([said("ses_a", "newer"), said("ses_c", "probe")]);
    });

    it("says the default a step names only for a session with no model of its own, until one is selected", async () => {
      const { context, bus } = createContext();
      let answer!: () => void;
      context.session.get = ({ sessionID }) =>
        new Promise((resolve, reject) => {
          answer = () => (sessionID === "ses_a" ? resolve({ id: sessionID }) : reject(new Error("unread")));
        });
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_a" });
      step(bus, "ses_a", "usual");
      step(bus, "ses_kid", "kid");
      await reported();
      // Not known yet whether it has a model of its own.
      expect(models()).toEqual([]);
      answer();
      await until(() => models().length > 0);
      step(bus, "ses_a", "moved");
      bus.push("session.model.selected", selected("ses_a", "own"));
      step(bus, "ses_a", "late");
      // A failed read leaves it unknown: its steps say nothing.
      bus.push("session.created", { sessionID: "ses_b" });
      await reported();
      answer();
      step(bus, "ses_b", "unread");
      await reported();

      expect(models()).toEqual([said("ses_a", "usual"), said("ses_a", "moved"), said("ses_a", "own")]);
    });
  });

  describe("mail", () => {
    it("puts the brief in a new conversation without a turn, and somebody's words with one", async () => {
      const { context, bus, prompts, synthetics, writes } = createContext();
      await setup(context);
      pending.push({ v: 1, context: "you are impl-1", prompt: "ship it" });
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();

      expect(synthetics).toEqual([{ sessionID: "ses_a", text: "you are impl-1", resume: false }]);
      expect(prompts).toEqual([{ sessionID: "ses_a", text: "ship it" }]);
      // The brief lands before the words that assume it.
      expect(writes).toEqual(["synthetic ses_a", "prompt ses_a"]);
    });

    it("collects at a turn's end", async () => {
      const { context, bus, prompts } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();
      pending.push({ v: 1, prompt: "next" });
      bus.push("session.execution.succeeded", { sessionID: "ses_a" });
      await reported();

      expect(prompts).toEqual([{ sessionID: "ses_a", text: "next" }]);
    });

    it("reports a finished compaction once, with that conversation's next ask", async () => {
      const { context, bus } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();
      asked.length = 0;
      bus.push("session.compaction.failed", { sessionID: "ses_a" });
      bus.push("session.execution.succeeded", { sessionID: "ses_a" });
      await reported();
      bus.push("session.compaction.ended", { sessionID: "ses_a" });
      for (let turn = 0; turn < 2; turn++) {
        bus.push("session.execution.succeeded", { sessionID: "ses_a" });
        await reported();
      }
      const ask = { type: "mail.ask", target: "root", session: "ses_a" };
      expect(asked).toEqual([ask, { ...ask, compacted: expect.any(Number) }, ask]);
    });

    it("answers the doorbell for an idle pane", async () => {
      const { context, bus, prompts } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();
      pending.push({ v: 1, prompt: "rung" });
      ring();
      await until(() => prompts.length > 0);

      expect(prompts).toEqual([{ sessionID: "ses_a", text: "rung" }]);
    });

    it("rides along in the user's own prompt, for the pane's conversation only", async () => {
      const { context, bus, hooks } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();
      bus.push("session.created", { sessionID: "ses_kid", parentID: "ses_a" });
      await reported();
      pending.push({ v: 1, prompt: "from lead" }, { v: 1, prompt: "also waiting" });
      const other = { sessionID: "ses_kid", prompt: { text: "task" } };
      await present(hooks["session.prompt"], "the session.prompt hook")(other);
      const mine = { sessionID: "ses_a", prompt: { text: "hi" } };
      await present(hooks["session.prompt"], "the session.prompt hook")(mine);

      expect(mine.prompt.text).toBe("hi\n\nfrom lead");
      expect(other.prompt.text).toBe("task");
      // A subagent's prompt is not even asked about.
      expect(asked.filter((ask) => ask.target !== "root")).toEqual([]);
    });

    it("rides back to the model with a tool's result, mid-turn", async () => {
      const { context, bus, hooks } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();
      pending.push({ v: 1, prompt: "stop and rebase" });
      const event = {
        sessionID: "ses_a",
        status: "completed",
        result: { content: [{ type: "text", text: "3 files changed" }] },
      };
      await present(hooks["tool.execute.after"], "the tool.execute.after hook")(event);

      expect(event.result.content).toEqual([
        { type: "text", text: "3 files changed" },
        { type: "text", text: "stop and rebase" },
      ]);
    });

    it("keeps a tool's output when its result carries no content", async () => {
      const { context, bus, hooks } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();
      pending.push({ v: 1, prompt: "note" });
      const event: { sessionID: string; status: string; result: { output: unknown; content?: unknown } } = {
        sessionID: "ses_a",
        status: "completed",
        result: { output: { files: 3 } },
      };
      await present(hooks["tool.execute.after"], "the tool.execute.after hook")(event);

      expect(event.result.content).toEqual([
        { type: "text", text: '{"files":3}' },
        { type: "text", text: "note" },
      ]);
    });

    it("delivers by the doorbell without waiting on itself, and leaves the pane usable", async () => {
      // opencode runs this courier's prompt hook for the courier's own
      // prompt; the hook once waited on the very collection delivering it, and
      // every prompt after it hung (2.1.2, task-375).
      const { context, bus, hooks, prompts } = createContext();
      await setup(context);
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();
      pending.push({ v: 1, prompt: "rung" }, { v: 1, prompt: "should not ride" });
      ring();
      await until(() => prompts.length > 0);
      // The user can still send; what is waiting rides along with it.
      const mine = { sessionID: "ses_a", prompt: { text: "hi" } };
      await present(hooks["session.prompt"], "the session.prompt hook")(mine);

      // The courier's own prompt carried only its own words.
      expect(prompts).toEqual([{ sessionID: "ses_a", text: "rung" }]);
      expect(mine.prompt.text).toBe("hi\n\nshould not ride");
    });

    it("asks nothing for a pane with no conversation yet", async () => {
      const { context, prompts } = createContext();
      await setup(context);
      pending.push({ v: 1, prompt: "early" });
      ring();
      await reported();

      expect(prompts).toEqual([]);
      expect(pending).toHaveLength(1);
    });
  });

  describe("following the TUI's screen (task-436)", () => {
    // The follower's heartbeat and the courier's wait for a shown session
    // run on the test's clock here, advanced by the product's own constant.
    // The screen's watcher and the deck stay real.
    beforeEach(() => {
      vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "setTimeout", "clearTimeout"] });
    });
    afterEach(() => {
      vi.clearAllTimers();
      vi.useRealTimers();
    });

    /** The 2.x TUI half's record: written by the TUI process, the plugin's
     * parent under `--standalone`. */
    const screen = (route: Record<string, unknown>, pid = process.ppid) =>
      writeForeground(dir, route, Date.now(), pid);
    /** Move the plugin's clock: run the timers due within `ms`, then one
     * turn of the event loop for what they started. */
    const advance = async (ms: number) => {
      await vi.advanceTimersByTimeAsync(ms);
      await new Promise((resolve) => setImmediate(resolve));
    };
    /** A screen the user moved to, as the follower reads it: at once from
     * the watcher, and by the next heartbeat whatever the watcher did. */
    const show = async (route: Record<string, unknown>, pid?: number) => {
      screen(route, pid);
      await advance(HEARTBEAT_MS);
    };
    const posted = () => deck.envelopes.map((e) => (e.type === "agent.status" ? e.payload?.event?.type : e.type));
    const asks = () => asked.filter((a) => a.type === "mail.ask").length;

    /** The pane bound to `ses_a`, shown on screen. */
    const onA = async () => {
      const ctx = createContext();
      await setup(ctx.context);
      ctx.bus.push("session.created", { sessionID: "ses_a" });
      // The follower has read the screen by its next heartbeat at the
      // latest: the directory watcher can drop the write's event, and a home
      // screen it never saw a session before is not a leaving.
      await show({ route: "session", sessionID: "ses_a" });
      await reported();
      deck.envelopes.length = 0;
      asked.length = 0;
      return ctx;
    };

    /** The TUI half — its own process, on real time: shows what it is asked
     * to while on the home screen. */
    const obedientTui = () => {
      let tuiShowed!: () => void;
      const showed = new Promise<void>((resolve) => (tuiShowed = resolve));
      const timer = realSetInterval(() => {
        try {
          const request = JSON.parse(readFileSync(join(dir, "show.json"), "utf8"));
          rmSync(join(dir, "show.json"));
          screen({ route: "session", sessionID: request.sessionID });
          tuiShowed();
        } catch {
          // Nothing asked yet.
        }
      }, 20);
      return { showed, stop: () => realClearInterval(timer) };
    };

    it("moves the pane to the session the user opens — the binding first, and stops nothing", async () => {
      const { bus, interrupted } = await onA();
      await show({ route: "session", sessionID: "ses_b" });
      await until(() => posted().includes("session.bound"));
      bus.push("session.execution.started", { sessionID: "ses_b" });
      const all = await reported();

      expect(ofType(all, "session.bound").map(binding)).toEqual([{ sessionId: "ses_b", source: "resume" }]);
      // The new session's events are the pane's now, and come after its binding.
      const order = posted();
      expect(order.indexOf("session.execution.started")).toBeGreaterThan(order.indexOf("session.bound"));
      // A tab left behind runs on (user decision): nothing was interrupted.
      expect(interrupted).toEqual([]);
    });

    it("says a tab's standing required ask again when the user opens it, and nothing of it while away", async () => {
      // The deck starts a newly bound conversation from calm, and the TUI
      // shows a tab's asks only while it is open.
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { bus } = await onA();
      bus.push("permission.asked", { sessionID: "ses_a", id: "per_a", metadata: { required: true } });
      await show({ route: "session", sessionID: "ses_b" });
      await until(() => posted().includes("session.bound"));
      await show({ route: "session", sessionID: "ses_a" });
      await until(() => posted().filter((type) => type === "session.bound").length === 2);
      bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_a", reply: "once" });
      await reported();

      // The courier's asks for mail and each binding's model ride along; they
      // are not the wait.
      expect(posted().filter((type) => type !== "mail.ask" && type !== "agent.report")).toEqual([
        "permission.asked",
        "session.bound",
        "session.bound",
        "permission.asked",
        "permission.replied",
      ]);
    });

    it("tells nothing of a required ask once the pane let its conversation go", async () => {
      // The deck starts a pane that let go from calm: a reply after it is no
      // resume.
      process.env.KEEPDECK_OPENCODE_SKIPS_APPROVALS = "1";
      const { bus } = await onA();
      bus.push("permission.asked", { sessionID: "ses_a", id: "per_a", metadata: { required: true } });
      await show({ route: "home" });
      await until(() => posted().includes("session.unbound"));
      bus.push("permission.replied", { sessionID: "ses_a", requestID: "per_a", reply: "once" });
      await reported();

      expect(posted().filter((type) => type !== "mail.ask")).toEqual(["permission.asked", "session.unbound"]);
    });

    it("on /new lets the conversation go at once — the tab runs on, and no background tab takes the pane", async () => {
      const { bus, interrupted } = await onA();
      await show({ route: "home" });
      await until(() => posted().includes("session.unbound"));
      expect(posted()).toContain("session.unbound");
      expect(interrupted).toEqual([]);

      deck.envelopes.length = 0;
      // The tab left behind finishes, and another background tab works: the
      // home screen shows neither, so neither is the pane's.
      bus.push("session.execution.succeeded", { sessionID: "ses_a" });
      bus.push("session.execution.started", { sessionID: "ses_x" });
      bus.push("session.usage.updated", { sessionID: "ses_x", tokens: { input: 5, output: 1 }, cost: 0.1 });
      const all = await reported();
      expect(ofType(all, "agent.report")).toEqual([]);
      expect(ofType(all, "session.bound")).toEqual([]);
      expect(posted()).not.toContain("session.execution.succeeded");
      expect(posted()).not.toContain("session.execution.started");

      // The user's first prompt from home makes the next conversation.
      bus.push("session.created", { sessionID: "ses_c" });
      expect(ofType(await reported(), "session.bound").map(binding)).toEqual([{ sessionId: "ses_c", source: "new" }]);
    });

    it("binds a conversation again when the user comes back to it after /new", async () => {
      await onA();
      await show({ route: "home" });
      await until(() => posted().includes("session.unbound"));
      deck.envelopes.length = 0;
      await show({ route: "session", sessionID: "ses_a" });
      await until(() => posted().includes("session.bound"));
      expect(ofType(await reported(), "session.bound").map(binding)).toEqual([{ sessionId: "ses_a", source: "resume" }]);
    });

    it("reaches nobody where the user is not looking — not at a turn's end, not after a tool call", async () => {
      const { bus, hooks, prompts } = await onA();
      // A plugin's own page: no session on screen.
      await show({ route: "other" });
      await reported();
      pending.push({ v: 1, prompt: "should wait" });
      bus.push("session.execution.succeeded", { sessionID: "ses_a" });
      const result = { content: "done" };
      const call = { sessionID: "ses_a", status: "completed", result };
      await present(hooks["tool.execute.after"], "the tool.execute.after hook")(call);
      await reported();
      expect(asks()).toBe(0);
      expect(prompts).toEqual([]);
      expect(call.result).toBe(result);

      // Back on it, the waiting mail goes at the next boundary — asked for
      // then, not on the screen's change.
      await show({ route: "session", sessionID: "ses_a" });
      bus.push("session.execution.succeeded", { sessionID: "ses_a" });
      await until(() => prompts.length > 0);
      expect(asks()).toBe(1);
      expect(prompts).toEqual([{ sessionID: "ses_a", text: "should wait" }]);
    });

    it.each(["before", "after"])("opens the first conversation for a ring %s the first screen", async (when) => {
      const { context, created, prompts, synthetics } = createContext();
      pending.push({ v: 1, context: "brief", prompt: "first task" });
      if (when === "before") writeFileSync(join(dir, "mail.wake"), "");
      // 2.x can announce its own session before create resolves.
      const create = context.session.create;
      context.session.create = async (input) => {
        const session = await create(input);
        await until(() => posted().includes("session.bound"));
        return session;
      };
      await setup(context);
      await show({ route: "home" }, process.pid);
      await reported();
      expect(created).toEqual([]);
      await show({ route: "home" });
      if (when === "after") {
        await reported();
        expect(created).toEqual([]);
        ring();
      }
      await advance(HEARTBEAT_MS);
      await until(() => existsSync(join(dir, "show.json")));
      expect(JSON.parse(readFileSync(join(dir, "show.json"), "utf8"))).toMatchObject({ sessionID: "ses_made1" });
      await reported();
      expect(asks()).toBe(0);
      // Repeated wake while navigation is pending cannot start another session.
      ring();
      await show({ route: "session", sessionID: "ses_made1" });
      await until(() => prompts.length > 0);
      await reported();
      expect(created).toEqual([{}]);
      expect(posted().indexOf("mail.ask")).toBeGreaterThan(posted().indexOf("session.bound"));
      expect(synthetics).toEqual([{ sessionID: "ses_made1", text: "brief", resume: false }]);
      expect(prompts).toEqual([{ sessionID: "ses_made1", text: "first task" }]);
    });

    it("lets a simultaneous first prompt carry the mail without another session or turn", async () => {
      const { context, bus, hooks, prompts, created } = createContext();
      await setup(context);
      await show({ route: "home" });
      pending.push({ v: 1, prompt: "first task" });
      ring();
      bus.push("session.created", { sessionID: "ses_user" });
      await until(() => posted().includes("session.bound"));
      const mine = { sessionID: "ses_user", prompt: { text: "hello" } };
      await present(hooks["session.prompt"], "the session.prompt hook")(mine);
      await show({ route: "session", sessionID: "ses_user" });
      await reported();
      expect(mine.prompt.text).toBe("hello\n\nfirst task");
      expect(asks()).toBe(1);
      expect(created).toEqual([]);
      expect(prompts).toEqual([]);
    });

    it("waits while home is occupied and opens once the user clears the draft", async () => {
      const { context, created } = createContext();
      await setup(context);
      await show({ route: "home" });
      ring();
      await show({ route: "other" });
      expect(created).toEqual([]);
      await show({ route: "home" });
      await advance(HEARTBEAT_MS);
      await until(() => created.length === 1);
      await advance(4_000);
      expect(asks()).toBe(0);
    });

    it("cancels a pending first ring when the plugin stops", async () => {
      const { context, created } = createContext();
      const cleanup = await setup(context);
      await show({ route: "home" });
      // The cleanup runs while the opening is pending.
      const timers = vi.getTimerCount();
      ring();
      expect(vi.getTimerCount()).toBe(timers + 1);
      present(cleanup, "the cleanup")();
      expect(vi.getTimerCount()).toBe(0);
      await advance(HEARTBEAT_MS);
      expect(created).toEqual([]);
      expect(vi.getTimerCount()).toBe(0);
    });

    it("after /new, a ring makes a session in the left one's agent and model, has the TUI show it, then delivers", async () => {
      const { created, prompts, synthetics } = await onA();
      await show({ route: "home" });
      await until(() => posted().includes("session.unbound"));
      const tui = obedientTui();
      try {
        pending.push({ v: 1, context: "brief", prompt: "after /new" });
        ring();
        // The courier waits on its own clock for the session to come on
        // screen: once the TUI showed it, a heartbeat's time sees it there.
        await tui.showed;
        await advance(HEARTBEAT_MS);
        await until(() => prompts.length > 0);
      } finally {
        tui.stop();
      }
      expect(created).toEqual([{ agent: "build", model: { providerID: "fixture", id: "probe" } }]);
      // Into the session made for it: the brief as context, the words as a turn.
      expect(synthetics).toEqual([{ sessionID: "ses_made1", text: "brief", resume: false }]);
      expect(prompts).toEqual([{ sessionID: "ses_made1", text: "after /new" }]);
      // Shown and bound before the mail was asked for.
      const order = posted();
      expect(order.indexOf("session.bound")).toBeGreaterThanOrEqual(0);
      const askAt = deck.envelopes.findIndex((e) => e?.payload?.event?.type === "mail.ask");
      expect(askAt).toBeGreaterThan(order.indexOf("session.bound"));
    });

    describe("after the user's own /new (new-session.js)", () => {
      const model = { providerID: "fixture", id: "probe", variant: "high" };
      type Began = (left: { sessionID: string; model: typeof model; kept: () => boolean }) => void;

      /** The pane on `ses_a` with the reporter and the courier in the
       * terminal's own process, where the command is heard. */
      const onAInTui = async () => {
        const { isV2Context, startReporting } = await import("../resources/keepdeck-plugin/opencode-v2.js");
        const { follower } = await import("../resources/keepdeck-plugin/follower.js");
        const { readBridge } = await import("../resources/keepdeck-plugin/keepdeck-bridge.js");
        const ctx = createContext();
        const host: unknown = ctx.context;
        if (!isV2Context(host)) throw new Error("the stand-in is no 2.x host");
        const components = (await startReporting(host, present(readBridge(), "the bridge"), "/repo")) as Partial<
          Record<"onEvent" | "stop", (event?: unknown) => void> & { began: Began }
        >[];
        cleanups.push(follower().start(dir, process.ppid), () => components.forEach((each) => each?.stop?.()));
        void (async () => {
          for await (const event of ctx.bus.subscribe()) components.forEach((each) => each?.onEvent?.(event));
        })();
        ctx.bus.push("session.created", { sessionID: "ses_a" });
        await show({ route: "session", sessionID: "ses_a" });
        await reported();
        deck.envelopes.length = 0;
        asked.length = 0;
        const began = present(components.find((each) => each?.began)?.began, "the courier's began");
        return { ...ctx, runNew: (kept = false) => began({ sessionID: "ses_a", model, kept: () => kept }) };
      };
      const goHome = async () => {
        await show({ route: "home" });
        await until(() => posted().includes("session.unbound"));
        await reported();
      };

      it("opens the next conversation on the pair it left, with no prompt sent", async () => {
        const { runNew, created, prompts } = await onAInTui();
        const tui = obedientTui();
        try {
          runNew();
          await goHome();
          await tui.showed;
          await advance(HEARTBEAT_MS);
          await until(() => asks() > 0);
        } finally {
          tui.stop();
        }
        await reported();
        expect(created).toEqual([{ location: { directory: "/repo" }, agent: "build", model }]);
        expect(ofType(deck.envelopes, "session.bound").map(binding)).toEqual([{ sessionId: "ses_made1", source: "new" }]);
        expect(prompts).toEqual([]);
        // Once: the next way home is no `/new`.
        deck.envelopes.length = 0;
        await goHome();
        expect(created).toHaveLength(1);
      });

      it("makes one session for the command and a ring together, and delivers the mail once", async () => {
        const { runNew, created, prompts } = await onAInTui();
        const tui = obedientTui();
        try {
          pending.push({ v: 1, prompt: "after /new" });
          runNew();
          await goHome();
          ring();
          await tui.showed;
          await advance(HEARTBEAT_MS);
          await until(() => prompts.length > 0);
        } finally {
          tui.stop();
        }
        await reported();
        expect(created).toEqual([{ location: { directory: "/repo" }, agent: "build", model }]);
        expect(prompts).toEqual([{ sessionID: "ses_made1", text: "after /new" }]);
      });

      it("makes nothing when the composer still has the pair", async () => {
        const { runNew, created } = await onAInTui();
        runNew(true);
        await goHome();
        await advance(HEARTBEAT_MS);
        expect(created).toEqual([]);
        expect(existsSync(join(dir, "show.json"))).toBe(false);
      });

      it("makes nothing when the conversation left lies in another folder — a ring still opens one here", async () => {
        const { runNew, created, locations, prompts } = await onAInTui();
        locations.ses_a = { directory: "/other" };
        runNew();
        await goHome();
        await advance(HEARTBEAT_MS);
        expect(created).toEqual([]);

        const tui = obedientTui();
        try {
          pending.push({ v: 1, prompt: "mail" });
          ring();
          await tui.showed;
          await advance(HEARTBEAT_MS);
          await until(() => prompts.length > 0);
        } finally {
          tui.stop();
        }
        expect(created).toEqual([
          { location: { directory: "/repo" }, agent: "build", model: { providerID: "fixture", id: "probe" } },
        ]);
      });

      it("makes nothing once another conversation came on screen", async () => {
        const { runNew, created } = await onAInTui();
        runNew();
        await show({ route: "session", sessionID: "ses_b" });
        await until(() => posted().includes("session.bound"));
        await goHome();
        await advance(HEARTBEAT_MS);
        expect(created).toEqual([]);
      });
    });

    it("trusts only its parent's record — its own pid's is not the TUI's", async () => {
      await onA();
      await show({ route: "session", sessionID: "ses_wrong" }, process.pid);
      // Then the TUI's own record: it binds, so the follower has read past
      // the wrong one — and that one must not have bound first.
      await show({ route: "session", sessionID: "ses_b" });
      await until(() => posted().includes("session.bound"));
      expect(ofType(await reported(), "session.bound").map(binding)).toEqual([{ sessionId: "ses_b", source: "resume" }]);
    });

    it("counts a Native turn once when another directory also loads the plugin", async () => {
      vi.stubEnv("OPENCODE_KEEPDECK_SCREEN_DIR", join(dir, "screen"));
      try {
        const primary = createContext();
        const secondary = createContext();
        await setup({ ...primary.context, location: { directory: process.cwd() } });
        await setup({ ...secondary.context, location: { directory: dir } });
        for (const { bus } of [primary, secondary]) {
          bus.push("session.created", { sessionID: "ses_native" });
          bus.push("session.execution.started", { sessionID: "ses_native" });
        }
        await reported();
        expect(posted().filter((type) => type === READY_EVENT)).toHaveLength(1);
        expect(posted().filter((type) => type === "session.execution.started")).toHaveLength(1);
        expect(ofType(deck.envelopes, "session.bound").map((e) => e.payload.agent)).toEqual(["opencode-native"]);
        expect(watchers.opened).toHaveLength(2);
      } finally {
        vi.unstubAllEnvs();
      }
    });

    it("stops everything when opencode cleans the plugin up", async () => {
      const { context, bus, prompts } = createContext();
      const cleanup = await setup(context);
      expect(typeof cleanup).toBe("function");
      // The screen's follower and the courier's doorbell.
      expect(watchers.opened).toHaveLength(2);
      bus.push("session.created", { sessionID: "ses_a" });
      await reported();
      present(cleanup, "the cleanup")();
      // Every watcher closed — a ring or a screen would otherwise still be
      // followed — and nothing left on the plugin's clock: no heartbeat
      // reads the screen again. A watcher says it closed on its own event.
      await until(() => watchers.closed.length === watchers.opened.length);
      expect(watchers.closed).toEqual(expect.arrayContaining(watchers.opened));
      expect(vi.getTimerCount()).toBe(0);
      // And opencode's own events reach nobody.
      deck.envelopes.length = 0;
      bus.push("session.execution.started", { sessionID: "ses_a" });
      await reported();
      expect(deck.envelopes).toEqual([]);
      expect(prompts).toEqual([]);
    });
  });

  it("stays inert outside KeepDeck, and on a host that is not 2.x", async () => {
    const { context, bus, prompts } = createContext();
    await expect(setup({})).resolves.toBeUndefined();
    delete process.env.KEEPDECK_BRIDGE;
    await setup(context);
    bus.push("session.created", { sessionID: "ses_a" });
    await reported();
    expect(deck.envelopes).toEqual([]);
    expect(prompts).toEqual([]);
  });

  describe("the deck's tools", () => {
    /** A 2.x context that also offers tools, recording each transform. */
    const withTools = (order: string[] = []) => {
      const made = createContext();
      const transforms: unknown[] = [];
      return {
        ...made,
        transforms,
        context: {
          ...made.context,
          tool: {
            ...made.context.tool,
            transform: async (edit: unknown) => {
              order.push("tools");
              transforms.push(edit);
            },
            reload: async () => {},
          },
          permission: { assert: async () => {} },
        },
      };
    };

    beforeEach(() => {
      // A socket nobody listens on: the listing fails quietly, and what is
      // asserted here is only what setup starts, in what order.
      process.env[DECK_SOCKET_ENV] = encodeDeckSocket({ path: join(dir, "none.sock"), client: "s" });
      vi.spyOn(console, "error").mockImplementation(() => {});
    });
    afterEach(() => {
      delete process.env[DECK_SOCKET_ENV];
      vi.restoreAllMocks();
    });

    it("are offered in a pane without a bridge: the two are separate facts", async () => {
      delete process.env.KEEPDECK_BRIDGE;
      const { context, transforms } = withTools();

      expect(typeof (await setup(context))).toBe("function");
      expect(transforms).toHaveLength(1);
      // And nothing that needs the bridge started.
      expect(await posted()).toEqual([]);
    });

    it("start before the plugin says the agent is ready, which lets the deck deliver mail", async () => {
      const order: string[] = [];
      vi.resetModules();
      vi.doMock("../resources/keepdeck-plugin/ready.js", () => ({
        announceReady: () => {
          order.push("ready");
          return {};
        },
      }));
      try {
        const { setupV2 } = await import("../resources/keepdeck-plugin/opencode-v2.js");
        const cleanup = await setupV2(withTools(order).context);
        if (typeof cleanup === "function") cleanups.push(cleanup);
      } finally {
        vi.doUnmock("../resources/keepdeck-plugin/ready.js");
      }

      expect(order).toEqual(["tools", "ready"]);
    });
  });
});
