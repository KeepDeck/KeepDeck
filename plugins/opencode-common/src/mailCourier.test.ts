import {
  existsSync,
  mkdtempSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { admitMail } from "@keepdeck/plugin-api";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MAIL_ASK_EVENT, MAIL_REPLY_VERSION, MAIL_TOOL_ASK_EVENT, OPENCODE_MAIL_CHANNELS, renderOpencodeMail } from "./mail";
import { attributeOpencodeEvent } from "./status";
import { requireHooks, sdkSection, type Armed } from "./resourceTestSupport.test-support";
// The courier is resource JS — shipped to, and loaded by, the user's
// opencode process, never bundled into the plugin. The pane's session it
// shares is ONE object per module instance — which is the point of it — so
// each test loads the courier fresh, as a new pane's process would (see
// `beforeEach`).
type CourierResult = Awaited<ReturnType<typeof import("../resources/keepdeck-plugin/mail-courier.js").startCourier>>;
let rawCourierPlugin: typeof import("../resources/keepdeck-plugin/mail-courier.js").startCourier;
let courierPlugin: (input?: unknown) => Promise<Armed<CourierResult, "event" | "chat.message" | "tool.execute.after">>;
import { startDeck } from "../../../scripts/reporterHarness";
import { present } from "@keepdeck/plugin-api/testing";
import { recordOf, stringOf } from "@keepdeck/plugin-api/testing";

/**
 * This suite runs the courier on its REAL clock.
 *
 * A doorbell ring travels through the filesystem and the ask that follows is
 * a real HTTP round trip to the stand-in deck below, so a single delivery
 * takes tens of milliseconds. Nothing here is a latency assertion, and no
 * wait below is a nap: each is for the delivery, the ask or the answer it
 * names.
 *
 * It used to be far slower, under a ceiling of its own: the courier polled a
 * directory for its answer over a two-second window and the fake deck was a
 * polling loop of its own. Neither exists — the answer comes back on the
 * connection the question went out on.
 */

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const last = <T,>(items: T[]): T | undefined => items[items.length - 1];

/** An opencode `session.created` event; `parentID` marks a CHILD session. */
const created = (id: string, parentID?: string) => ({
  event: { type: "session.created", properties: { info: { id, parentID } } },
});
const idle = (sessionID: string) => ({
  event: { type: "session.idle", properties: { sessionID } },
});
const busy = (sessionID: string) => ({
  event: {
    type: "session.status",
    properties: { sessionID, status: { type: "busy" } },
  },
});

const bodyOf = (value: unknown): PromptBody => {
  const record = recordOf(value, "prompt body");
  const parts = Array.isArray(record.parts)
    ? record.parts.map((part) => {
        const item = recordOf(part, "prompt part");
        return {
          type: stringOf(item.type, "part type"),
          text: stringOf(item.text, "part text"),
          ...(typeof item.synthetic === "boolean" ? { synthetic: item.synthetic } : {}),
        };
      })
    : undefined;
  const model = record.model === undefined ? undefined : recordOf(record.model, "prompt model");
  return {
    ...(typeof record.noReply === "boolean" ? { noReply: record.noReply } : {}),
    ...(parts ? { parts } : {}),
    ...(typeof record.agent === "string" ? { agent: record.agent } : {}),
    ...(model
      ? {
          model: {
            providerID: stringOf(model.providerID, "model provider"),
            modelID: stringOf(model.modelID, "model id"),
          },
        }
      : {}),
    ...(typeof record.variant === "string" ? { variant: record.variant } : {}),
  };
};

interface PromptBody {
  noReply?: boolean;
  parts?: { type: string; text: string; synthetic?: boolean }[];
  agent?: string;
  model?: { providerID: string; modelID: string };
  variant?: string;
}
interface PromptCall {
  sessionID?: string;
  body?: PromptBody;
}

/**
 * The one contract this suite exists to hold: the SHAPE opencode's plugin
 * client accepts, and the way it reports a shape it does not.
 *
 * Measured against opencode 1.18.15, by loading a probe plugin into a live
 * `opencode serve` and calling both forms:
 *
 *   session.promptAsync({sessionID, ...})        → {error: UnknownError}
 *   session.promptAsync({path:{id}, body:{...}}) → {data: {}}
 *   tui.appendPrompt({text})                     → {error: BadRequest}
 *   tui.appendPrompt({body:{text}})              → {data: true}
 *
 * The failure mode is what makes this worth a fake of its own: the client
 * RESOLVES with `{error}` instead of throwing. The courier's first version
 * sent the flat form and awaited it inside a try/catch, so every delivery it
 * ever made was dropped and every test passed — because the fake accepted
 * whatever it was handed. A stub that says yes to everything tests nothing.
 */
const rejectsFlat = <T,>(call: Record<string, unknown>, accept: () => T) =>
  call.path === undefined && call.body === undefined
    ? { error: { name: "UnknownError" } }
    : accept();

describe("opencode mail courier", () => {
  let dir: string;
  let prompts: PromptCall[];
  let submitted: string[];
  let client: {
    session: {
      get: (call: Record<string, unknown>) => Promise<unknown>;
      promptAsync: (call: Record<string, unknown>) => Promise<unknown>;
    };
    tui: {
      appendPrompt: (call: Record<string, unknown>) => Promise<unknown>;
      submitPrompt: () => Promise<unknown>;
    };
  };
  /** Answers the fake deck will hand out, in order. Anything asked past the
   * end gets "" — which is what the real deck answers most of the time. */
  /** sessionId → parent, as the client would answer. Absent = a root. */
  let parents: Record<string, string | undefined>;
  /** sessionId → the agent and model it holds, as the client would answer. */
  let selections: Record<string, Record<string, unknown>>;
  let pending: unknown[];
  /** How many of the next asks the deck is too slow to answer. */
  let unanswered = 0;
  /** Every question the courier asked, in order. */
  let asked: {
    paneId: string;
    payload: { reporter: string; event: { type: string; target?: string } };
  }[];

  let deck: Awaited<ReturnType<typeof startDeck>>;

  /**
   * Stand in for the deck's side of the bridge: take every question and
   * ALWAYS answer it. Answering everything is not test convenience — it is
   * what the deck does, because an asker left unanswered waits out its whole
   * timeout, and a test that answered selectively would stall the courier on
   * every turn that had no mail.
   *
   * And hand mail out only where the deck would — through the deck's own
   * admission (src/app/mail/hookReply.ts) on opencode's own attribution and
   * channels. A stand-in that answered every `mail.ask` hid a courier that
   * asked naming no target, which the deck refuses before anything leaves
   * the queue: the ride-along never once delivered.
   */
  const admits = (payload: unknown) =>
    !(
      "refused" in
      admitMail(
        {
          attribute: attributeOpencodeEvent,
          mail: { channels: OPENCODE_MAIL_CHANNELS, render: renderOpencodeMail },
        },
        payload,
      )
    );
  const answerAsk: NonNullable<Parameters<typeof startDeck>[0]> = (envelope) => {
    const type = envelope?.payload?.event?.type;
    if (type !== "mail.ask" && type !== "mail.ask.tool") return { status: 204 };
    asked.push(envelope);
    if (unanswered > 0) {
      unanswered -= 1;
      return { status: 504 };
    }
    if (!admits(envelope.payload)) return { status: 204 };
    const answer = pending.shift();
    const body =
      answer === undefined
        ? ""
        : typeof answer === "string"
          ? answer
          : JSON.stringify(answer);
    // 204 for an empty answer, exactly as the deck's own route does: nothing
    // was waiting, and that is a different thing from an answer that is blank.
    return body ? { status: 200, body } : { status: 204 };
  };

  beforeEach(async () => {
    vi.resetModules();
    const resource = await import("../resources/keepdeck-plugin/mail-courier.js");
    rawCourierPlugin = resource.startCourier;
    courierPlugin = async (input) => requireHooks(await resource.startCourier(input), ["event", "chat.message", "tool.execute.after"]);
    dir = mkdtempSync(join(tmpdir(), "kd-courier-"));
    deck = await startDeck(answerAsk);
    process.env.KEEPDECK_BRIDGE = JSON.stringify({
      v: 3,
      dir,
      pane: "pane-3",
      token: "tok",
      socket: deck.socket,
    });
    prompts = [];
    submitted = [];
    pending = [];
    asked = [];
    parents = {};
    selections = {};
    // Sections shaped as the generated client's: a method called bare throws
    // here as it does in opencode (task-569).
    client = {
      session: sdkSection({
        // How the courier asks whether a session is somebody's child before
        // adopting it as the pane's own conversation, and what it runs as.
        get: async (call: Record<string, unknown>) =>
          rejectsFlat(call, () => {
            const id = stringOf(recordOf(call.path, "call path").id, "session id");
            return { data: { id, parentID: parents[id], ...selections[id] } };
          }),
        promptAsync: async (call: Record<string, unknown>) =>
          rejectsFlat(call, () => {
            prompts.push({
              sessionID: call.path === undefined ? undefined : stringOf(recordOf(call.path, "call path").id, "session id"),
              body: bodyOf(call.body),
            });
            return { data: {} };
          }),
      }),
      tui: sdkSection({
        appendPrompt: async (call: Record<string, unknown>) =>
          rejectsFlat(call, () => {
            submitted.push(stringOf(recordOf(call.body, "prompt body").text, "prompt text"));
            return { data: true };
          }),
        submitPrompt: async () => {
          submitted.push("<submit>");
          return { data: true };
        },
      }),
    };
  });

  afterEach(async () => {
    delete process.env.KEEPDECK_BRIDGE;
    await deck.close();
    rmSync(dir, { recursive: true, force: true });
  });

  // Each case's courier keeps its doorbell's watcher: opencode 1.x gives a
  // plugin no cleanup, so the product drops the handle and the watcher lives
  // as long as the process. It is unref'd, and watches a directory removed
  // above.
  const start = () => courierPlugin({ client });

  /**
   * Ring the deck's doorbell and wait, RE-ringing while nothing happens.
   *
   * Not test-flavoured patience: a ring is consumed the moment the courier
   * notices it, and if the ask that follows times out — which it will if this
   * process is starved past the courier's two-second window — the ring is
   * gone and nothing retries it. The deck behaves exactly the same way and
   * re-nudges a pane whose mail is still queued, so a test that rang once and
   * waited was asserting something the product does not promise.
   */
  const ringUntil = async (done: () => boolean) => {
    for (let rings = 0; rings < 6 && !done(); rings++) {
      writeFileSync(join(dir, "mail.wake"), "");
      for (let tries = 0; tries < 100 && !done(); tries++) await sleep(5);
    }
  };

  it("puts the standing brief in the session without starting a turn", async () => {
    // The whole reason this plugin exists. A brief is not something somebody
    // said — it is where the pane stands from now on — so it is stored and
    // nothing runs. `synthetic` keeps a wall of setup text out of the
    // transcript the user is reading; opencode marks its own injections the
    // same way.
    const courier = await start();
    pending.push({ v: 1, context: "you are impl-1" });
    await courier.event(created("ses_root"));

    expect(prompts).toEqual([
      {
        sessionID: "ses_root",
        body: {
          noReply: true,
          parts: [{ type: "text", text: "you are impl-1", synthetic: true }],
        },
      },
    ]);
  });

  it("spends a turn on somebody's words, and shows them", async () => {
    // The other half. A message nobody reads until the user next happens to
    // type is not delivered in any sense that matters — so it runs. And it is
    // NOT synthetic: the person watching should see what arrived and why
    // their agent just moved.
    const courier = await start();
    await courier.event(created("ses_root"));
    pending.push({ v: 1, prompt: "ship it" });
    await courier.event(idle("ses_root"));

    expect(last(prompts)).toEqual({
      sessionID: "ses_root",
      body: { parts: [{ type: "text", text: "ship it" }] },
    });
    expect(last(prompts)?.body).not.toHaveProperty("noReply");
  });

  it("delivers as the session's own selection says: agent, model and variant", async () => {
    // Without them opencode switches the session to the default agent and
    // runs the turn without the user's variant (1.19.3) — the context call
    // included, since a noReply message sets the session's agent and model
    // too. The brief as a conversation begins comes before the user's first
    // message has landed, and the session already holds the composer's
    // choice; nothing here can read the history, and nothing needs to
    // (task-777).
    selections.ses_root = { agent: "custom", model: { id: "alt", providerID: "probe", variant: "max" } };
    const courier = await start();
    pending.push({ v: 1, context: "you are impl-1" });
    await courier.event(created("ses_root"));
    pending.push({ v: 1, prompt: "ship it" });
    await courier.event(idle("ses_root"));

    const selection = {
      agent: "custom",
      model: { providerID: "probe", modelID: "alt" },
      variant: "max",
    };
    expect(prompts).toEqual([
      {
        sessionID: "ses_root",
        body: {
          ...selection,
          noReply: true,
          parts: [{ type: "text", text: "you are impl-1", synthetic: true }],
        },
      },
      { sessionID: "ses_root", body: { ...selection, parts: [{ type: "text", text: "ship it" }] } },
    ]);
  });

  it("rides the user's own message when there is one, spending nothing", async () => {
    // The cheapest delivery there is: no extra turn, no wake. The parts have
    // to be in place before the request is built, which is why this hook is
    // awaited and the injection is not a prompt of its own.
    const courier = await start();
    await courier.event(created("ses_root"));
    const message = { id: "msg_1", sessionID: "ses_root" };
    // Minted by opencode with its own counter, which this process cannot
    // see — so its id can run ahead of any fresh time-and-counter the courier
    // takes. A minute ahead keeps that case certain rather than a race with
    // the clock. (opencode keeps the low 48 bits of time × 4096 + counter.)
    const head = (BigInt(Date.now() + 60_000) * 0x1000n) & 0xffffffffffffn;
    const own = {
      id: `prt_${head.toString(16).padStart(12, "0")}zzzzzzzzzzzzzz`,
      sessionID: "ses_root",
      messageID: "msg_1",
      type: "text",
      text: "hi",
    };
    const output = { message, parts: [own] };
    pending.push({ v: 1, context: "you are impl-1", prompt: "ship it" });
    await courier["chat.message"]({ sessionID: "ses_root" }, output);

    // Whole parts, as opencode's own are by the time this hook runs: 1.16.0
    // on, saving one without its session fails the user's whole prompt
    // ("Missing id/sessionID/messageID", measured on 1.19.3).
    const partId = expect.stringMatching(/^prt_[0-9a-f]{12}[0-9A-Za-z]{14}$/);
    expect(output.parts).toEqual([
      own,
      { id: partId, sessionID: "ses_root", messageID: "msg_1", type: "text", text: "you are impl-1", synthetic: true },
      { id: partId, sessionID: "ses_root", messageID: "msg_1", type: "text", text: "ship it" },
    ]);
    // opencode reads a message's parts back ordered by id: the user's own
    // words first, then the brief, then the message it frames.
    const ids = output.parts.map((part) => part.id);
    expect([...ids].sort()).toEqual(ids);
    // Nothing was prompted separately — that is the point of riding along.
    expect(prompts).toEqual([]);
  });

  it("takes nothing to ride along when the message cannot carry it", async () => {
    // The deck books mail as delivered the moment it hands it over, so a
    // message with nowhere to put the parts must not ask at all.
    const courier = await start();
    await courier.event(created("ses_root"));
    asked.length = 0;
    pending.push({ v: 1, prompt: "ship it" });
    await courier["chat.message"]({ sessionID: "ses_root" }, { parts: [] });

    expect(asked).toEqual([]);
    expect(pending).toHaveLength(1);
  });

  it("reaches a working pane after each tool call, inside the turn", async () => {
    // The mid-turn channel: the deck holds mail for a working pane, and this
    // is the boundary it holds for. The words ride back to the model with
    // the tool's result — no prompt, no turn of their own.
    const courier = await start();
    await courier.event(created("ses_root"));
    asked.length = 0;
    pending.push({ v: MAIL_REPLY_VERSION, prompt: "stop and rebase first" });
    const output = { title: "bash", output: "3 files changed", metadata: {} };
    await courier["tool.execute.after"]({ tool: "bash", sessionID: "ses_root", callID: "c1" }, output);

    expect(output.output).toBe("3 files changed\n\nstop and rebase first");
    expect(asked.map((ask) => ask.payload.event))
      .toEqual([{ type: MAIL_TOOL_ASK_EVENT, target: "root", session: "ses_root" }]);
    expect(prompts).toEqual([]);
  });

  it("reports a compaction with that conversation's next ask, until the deck takes it", async () => {
    const courier = await start();
    await courier.event(created("ses_root"));
    const compacted = async () => {
      await courier["tool.execute.after"]({ tool: "bash", sessionID: "ses_root", callID: "c" }, { output: "ok" });
      return recordOf(last(asked)?.payload.event, "ask").compacted;
    };
    await courier.event({ event: { type: "session.compacted", properties: { sessionID: "ses_child" } } });
    expect(await compacted()).toBeUndefined();
    unanswered = 1;
    // Not waited for: a tool call can end before the courier's queue moves.
    void courier.event({ event: { type: "session.compacted", properties: { sessionID: "ses_root" } } });
    const at = await compacted();
    expect(at).toEqual(expect.any(Number));
    expect([await compacted(), await compacted()]).toEqual([at, undefined]);
    // Tool calls that end together tell it once.
    void courier.event({ event: { type: "session.compacted", properties: { sessionID: "ses_root" } } });
    asked.length = 0;
    await Promise.all([compacted(), compacted()]);
    expect(asked.filter((ask) => recordOf(ask.payload.event, "ask").compacted !== undefined)).toHaveLength(1);
  });

  it("says when the conversation's requests pass no system hook, and stops once one does", async () => {
    vi.stubEnv("OPENCODE_KEEPDECK_ROLE", "ROLE");
    const { startRole } = await import("../resources/keepdeck-plugin/role-prompt.js");
    const role = startRole({ client });
    const courier = await start();
    await courier.event(created("ses_root"));
    const missing = async () => {
      await courier["tool.execute.after"]({ tool: "bash", sessionID: "ses_root", callID: "c" }, { output: "ok" });
      return recordOf(last(asked)?.payload.event, "ask").roleMissing;
    };
    expect(await missing()).toBeUndefined();
    await role["chat.params"]?.({ sessionID: "ses_root" });
    expect(await missing()).toBe(true);
    await role["experimental.chat.system.transform"]?.({ sessionID: "ses_root" }, { system: [] });
    await role["chat.params"]?.({ sessionID: "ses_root" });
    expect(await missing()).toBeUndefined();
    vi.unstubAllEnvs();
  });

  it("leaves a tool's result alone when nothing is waiting", async () => {
    const courier = await start();
    await courier.event(created("ses_root"));
    const output = { title: "bash", output: "ok", metadata: {} };
    await courier["tool.execute.after"]({ tool: "bash", sessionID: "ses_root", callID: "c1" }, output);

    expect(output.output).toBe("ok");
  });

  it("does not ask after a subagent's tool call", async () => {
    // A subagent's tools run in its own session; mail there would be read by
    // nobody the sender meant.
    const courier = await start();
    await courier.event(created("ses_root"));
    await courier.event(created("ses_child", "ses_root"));
    asked.length = 0;
    pending.push({ v: 1, prompt: "ship it" });
    const output = { title: "bash", output: "ok", metadata: {} };
    await courier["tool.execute.after"]({ tool: "bash", sessionID: "ses_child", callID: "c1" }, output);

    expect(asked).toEqual([]);
    expect(output.output).toBe("ok");
  });

  it("answers the deck's doorbell, and takes it down", async () => {
    // The idle case: mail waiting, no turn boundary coming, and nothing
    // typed at the pane. Taking the file down IS reading it — it carries
    // nothing, because everything about the mail is in the answer.
    const courier = await start();
    await courier.event(created("ses_root"));
    prompts.length = 0;
    pending.push({ v: 1, prompt: "ship it" });
    await ringUntil(() => prompts.length > 0);

    expect(existsSync(join(dir, "mail.wake"))).toBe(false);
    expect(last(prompts)?.body?.parts?.[0]?.text).toBe("ship it");
  });

  it("answers a doorbell rung MID-TURN, without waiting for the boundary", async () => {
    // The mid-turn channel, and the whole point of it: a person can correct a
    // working agent through mail instead of typing over their own unsent
    // message. Everywhere else the deck reaches a running turn through a
    // hook; opencode has none, so the doorbell IS the hook.
    //
    // This used to wait for the `session.idle` that closes the turn — true
    // that it comes moments later, and that wait is exactly what made
    // steering this agent impossible.
    const courier = await start();
    await courier.event(created("ses_root"));
    await courier.event(busy("ses_root"));
    prompts.length = 0;
    asked.length = 0;
    pending.push({ v: 1, prompt: "ship it" });
    writeFileSync(join(dir, "mail.wake"), "");

    await ringUntil(() => prompts.length > 0);
    // Delivered INSIDE the running turn: no idle event has been fed.
    expect(last(prompts)?.body?.parts?.[0]?.text).toBe("ship it");
    expect(existsSync(join(dir, "mail.wake"))).toBe(false);
  });

  it("submits through opencode's own prompt when no session exists yet", async () => {
    // opencode mints a session at the first message, so a pane nobody has
    // spoken to has nothing to inject into. This is what a keystroke would
    // do, minus the keystroke — and both halves go together, because they
    // land in the same first turn and the deck has already handed them over.
    await start();
    pending.push({ v: 1, context: "brief", prompt: "ship it" });
    await ringUntil(() => submitted.length > 1);

    expect(submitted).toEqual(["brief\n\nship it", "<submit>"]);
    expect(prompts).toEqual([]);
  });

  it("asks on the connection and leaves nothing in the run directory", async () => {
    // The cutoff. The answer used to be a file this had to read AND remove,
    // where the removal was the deck's only evidence that anyone had taken
    // the mail — a courier that read without removing silently duplicated
    // every message. There is no file: the deck learns from the send, and
    // the run directory holds nothing but the doorbell.
    const courier = await start();
    pending.push({ v: 1, context: "brief" });
    await courier.event(created("ses_root"));
    const envelope = present(last(asked), "the last value");
    expect(readdirSync(dir)).toEqual([]);
    // And the question named this pane, with the same process the reporter
    // beside it names — the deck pins a pane's identity to one process.
    expect(envelope.paneId).toBe("pane-3");
    expect(envelope.payload.reporter).toBe(String(process.pid));
    expect(envelope.payload.event.type).toBe(MAIL_ASK_EVENT);
  });

  it("injects nothing on an empty answer or one it cannot read", async () => {
    // Empty is the common answer and a real one. A version this file does not
    // know is dropped whole rather than half-applied: a pane spawned before
    // an update is still running this exact code.
    const courier = await start();
    pending.push("");
    await courier.event(created("ses_root"));
    expect(prompts).toEqual([]);

    pending.push({ v: 99, prompt: "from the future" });
    await courier.event(idle("ses_root"));
    expect(prompts).toEqual([]);
  });

  it("never mistakes a subagent's session for the pane's own", async () => {
    // The task tool creates child sessions in this same process. Binding to
    // one would follow a transient leaf, and a child going idle is not the
    // pane's turn ending.
    const courier = await start();
    await courier.event(created("ses_child", "ses_root"));
    pending.push({ v: 1, prompt: "ship it" });
    await ringUntil(() => submitted.length > 0);
    // No root was ever adopted, so this went the no-session way.
    expect(prompts).toEqual([]);
    expect(submitted[0]).toBe("ship it");
  });

  it("falls through to the TUI when the session refuses the delivery", async () => {
    // The client resolves with `{error}` rather than throwing, so a refusal
    // reads as success unless it is checked. It went unchecked once and every
    // message this courier carried was dropped in silence. The deck books a
    // message the moment it hands it over, so there is nothing to retry with
    // — a visible delivery beats a tidy failure nobody hears about.
    client.session.promptAsync = async () => ({ error: { name: "UnknownError" } });
    const courier = await start();
    await courier.event(created("ses_root"));
    pending.push({ v: 1, role: "ROLE", context: "brief", prompt: "ship it" }, { v: 1, role: "ROLE" });
    await courier.event(idle("ses_root"));
    await courier.event(idle("ses_root"));

    // The role was this conversation's; the screen may show another by now.
    expect(submitted).toEqual(["brief\n\nship it", "<submit>"]);
  });

  it("finds its session on a RESUMED pane, which fires no session.created", async () => {
    // `opencode -s <id>` is how every pane comes back after a restart, and it
    // starts no session — so a courier that only learned its root from
    // `session.created` never had one. Everything downstream then failed
    // quietly: the turn boundary collected nothing and every doorbell fell
    // through to the TUI.
    const courier = await start();
    pending.push({ v: 1, prompt: "ship it" });
    await courier.event(idle("ses_resumed"));

    expect(last(prompts)).toEqual({
      sessionID: "ses_resumed",
      body: { parts: [{ type: "text", text: "ship it" }] },
    });
    expect(submitted).toEqual([]);
  });

  it("asks whether a session is a child before taking it as the pane's", async () => {
    // The task tool creates children in this same process, and on a resumed
    // pane a child's event can be the first one seen. Adopting it would bind
    // the pane to a leaf that ends, so the courier asks.
    parents.ses_child = "ses_root";
    const courier = await start();
    pending.push({ v: 1, prompt: "ship it" });
    await courier.event(idle("ses_child"));
    // Not adopted: nothing was collected, and the child's idle is not the
    // pane's turn ending.
    expect(prompts).toEqual([]);
    expect(asked).toEqual([]);

    // The root's own idle is, and it still gets adopted afterwards.
    await courier.event(idle("ses_root"));
    expect(last(prompts)?.sessionID).toBe("ses_root");
  });

  it("binds to the child's ROOT, so a doorbell reaches the session and not the TUI", async () => {
    // The other half of the ask above, and the case the shared index exists
    // for. Declining a child left the courier bound to NOTHING on a pane
    // resumed mid-task: every doorbell fell through to `appendPrompt`, the
    // degraded path, while the reporter beside it had already bound the pane
    // to the same root from the same evidence. Two plugins, one process, two
    // answers.
    parents.ses_child = "ses_root";
    const courier = await start();
    await courier.event(idle("ses_child"));
    prompts.length = 0;
    submitted.length = 0;

    pending.push({ v: 1, prompt: "ship it" });
    await ringUntil(() => prompts.length > 0 || submitted.length > 0);

    // Into the pane's real conversation, through the session — not typed at
    // the TUI, which is what "bound to nothing" produces.
    expect(last(prompts)?.sessionID).toBe("ses_root");
    expect(submitted).toEqual([]);
  });

  it("keeps the first session it bound, not the last answer to come back", async () => {
    // `adoptRoot` checked `activeRoot` BEFORE its round trip and assigned
    // after, and `chat.message` calls it outside the delivery queue — so two
    // events could both pass the guard and the slower answer would win. An
    // unrelated subagent's chain takes an extra hop, which makes it reliably
    // the slower one, and the pane was rebound to somebody else's
    // conversation for the life of the process.
    parents.ses_alien_child = "ses_alien_root";
    const session = client.session;
    const answer = session.get.bind(session);
    // The alien's answer comes back LAST, deterministically — which is what
    // an extra hop up a chain buys it in practice: it is held until the
    // pane has adopted its own.
    let releaseAlien!: () => void;
    const alienHeld = new Promise<void>((resolve) => (releaseAlien = resolve));
    session.get = async (call: Record<string, unknown>) => {
      if (stringOf(recordOf(call.path, "call path").id, "session id").startsWith("ses_alien")) {
        await alienHeld;
      }
      return answer(call);
    };

    const courier = await start();
    // `event` is serialized through the courier's own queue; `chat.message`
    // deliberately is NOT — it has to await its own answer before the request
    // is built. That is the pair that can overlap, and the alien's extra hop
    // makes it the slower of the two.
    const alien = courier.event(idle("ses_alien_child"));
    const chat = courier["chat.message"]({ sessionID: "ses_mine" }, { parts: [] });
    // Mine is answered and adopted while the alien's answer is still held —
    // the pane the courier binds says so — and only then does that one come
    // back.
    const { paneSession } = await import("../resources/keepdeck-plugin/pane-session.js");
    for (let tries = 0; tries < 100 && paneSession().root !== "ses_mine"; tries++) await sleep(5);
    expect(paneSession().root).toBe("ses_mine");
    releaseAlien();
    await chat;
    await alien;

    // The pane kept the identity it bound first.
    prompts.length = 0;
    pending.push({ v: 1, prompt: "ship it" });
    await courier.event(idle("ses_mine"));
    expect(last(prompts)?.sessionID).toBe("ses_mine");
  });

  it("tells the deck where the answer will land: the pane's root", async () => {
    // The deck hands mail only to the main agent, and only this side knows
    // whether the session it is about to write into is the root.
    const courier = await start();
    await courier.event(created("ses_root"));
    await courier.event(idle("ses_root"));
    expect(asked.map((ask) => ask.payload.event.target))
      .toEqual(["root", "root"]);
  });

  it("names the TUI's own prompt the root when no session is bound yet", async () => {
    // Rung before the courier started — a pane still booting when the deck
    // rang: the ring is on disk, taken at once, with no watcher event to wait
    // on.
    writeFileSync(join(dir, "mail.wake"), "");
    await start();
    for (let tries = 0; tries < 100 && asked.length === 0; tries++) await sleep(5);
    expect(asked[0].payload.event.target).toBe("root");
  });

  it("names nobody when the bound session could not be classified", async () => {
    // A resumed pane adopts whatever the client could not classify — a pane
    // bound to nothing is unreachable — but that adoption is not proof the
    // session is the main agent's, so the ask says so and the deck holds.
    client.session.get = async () => ({ error: "unavailable" });
    const courier = await start();
    await courier.event(busy("ses_unknown"));
    pending.push({ v: 1, prompt: "ship it" });
    await courier.event(idle("ses_unknown"));
    expect(last(asked)?.payload.event.target).toBe("unknown");
  });

  it("stays inert outside KeepDeck", async () => {
    // A user's own opencode, or a KeepDeck too old to set the variable. It
    // must not ask, must not watch, and must not touch their session.
    delete process.env.KEEPDECK_BRIDGE;
    expect(await rawCourierPlugin({ client })).toEqual({});
    expect(readdirSync(dir)).toEqual([]);
  });
});
