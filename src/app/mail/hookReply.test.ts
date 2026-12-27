import { describe, expect, it, vi } from "vitest";
import type { AgentStatus, EventAttribution, MailChannel, MailReplyRenderer } from "@keepdeck/plugin-api";
import { log } from "../../ipc/log";
import type { MailSender } from "../../domain/mail";
import type { PaneActivity } from "../../domain/status";
import { createHookReplies } from "./hookReply";
import { createMailManager, type MailManager } from "./mailManager";
import { maybeRecord } from "../../testing/values.test-support";

const A: MailSender = { paneId: "pane-1", workspaceId: "ws-1", label: "Agent 1", role: "lead", team: { id: "team-1" } };
const WORKING: PaneActivity = { state: "working", since: 1 };

/**
 * A renderer that puts the WHOLE `DeliverableMail` in its output, not just
 * the body.
 *
 * Deliberate: this fake stands in for every CLI plugin, and the host→plugin
 * mapping (`standing`, `from` as the role rather than the pane's title,
 * `replyTo`) is exactly the kind of field a body-only fake leaves unasserted
 * — which is how a delivery that silently dropped every message once passed
 * a full green suite.
 */
const RENDER: MailReplyRenderer = ({ messages }) =>
  JSON.stringify({
    decision: "block",
    reason: messages
      .map(
        (m) =>
          `${m.id}/${m.kind}/${m.from}/${m.standing ? "standing" : "traffic"}${
            m.replyTo ? `/re:${m.replyTo}` : ""
          }: ${m.body}`,
      )
      .join("|"),
  });

/** The asks this fake agent declares — the events of the tests below. */
const CHANNELS: MailChannel[] = [
  { event: "SessionStart", atTurnEnd: false, outsideTurn: true },
  { event: "UserPromptSubmit", atTurnEnd: false },
  { event: "PostToolUse", atTurnEnd: false },
  { event: "Stop", atTurnEnd: true },
];

/** A claude-shaped attribution: `agent_id` marks a subagent, its absence the
 * main agent. The rule that follows from it is plugin-api's (admitMail). */
const attribute = (payload: unknown): EventAttribution | null => {
  const event = maybeRecord(maybeRecord(payload)?.event);
  if (!event || typeof event.hook_event_name !== "string") return null;
  return {
    event: event.hook_event_name,
    actor: typeof event.agent_id === "string" ? "child" : "main",
    status: true,
  };
};

function setup(
  options: {
    render?: MailReplyRenderer | undefined;
    off?: boolean;
    cliVersion?: string;
    /** The answer reaches nobody — the hook timed out, or its process died. */
    lost?: boolean;
    /** What the pane is doing. Default is a running turn; a permission
     * prompt is the one state a hand-over refuses. */
    activity?: PaneActivity;
  } = {},
) {
  const manager: MailManager = createMailManager({
    activityOf: () => options.activity ?? WORKING,
    subscribeActivity: () => () => {},
    subscribeChannels: () => () => {},
    wake: () => true,
    asksAtTurnEnd: () => true,
    now: () => 1_000,
    schedule: () => () => {},
  });
  const replies: { paneId: string; id: string; body: string }[] = [];
  const deps = {
    mail: () => (options.off ? null : manager),
    statusFor: (): AgentStatus => {
      const render = "render" in options ? options.render : RENDER;
      return {
        normalize: () => null,
        attribute,
        ...(render ? { mail: { channels: CHANNELS, render } } : {}),
      };
    },
    versionOf: () => options.cliVersion ?? null,
    reply: (paneId: string, id: string, body: string) => {
      replies.push({ paneId, id, body });
      // Delivered unless a test says otherwise: the transport answers this,
      // and answering it is what replaced the memory that used to guess.
      return Promise.resolve(options.lost !== true);
    },
    // No reader here stands on a team the deck still holds: the address
    // rule is the domain's (message.test), and what this channel owes is
    // passing the reader on.
    teamOf: () => null,
  };
  const channel = createHookReplies(deps);
  return { manager, replies, deps, channel };
}

describe("a sender's address, relative to the reader", () => {
  const LEAD_ON_API: MailSender = { ...A, role: "lead", team: { id: "team-1" } };

  it("names a sender from another team as role@team, and a teammate by the bare role", async () => {
    // RENDER prints `from` verbatim, so what a CLI's frame would carry is
    // what is asserted. The rule is the domain's (message.test); what this
    // channel owes is asking the reader's team and passing it on.
    const h = setup();
    const outside = createHookReplies({ ...h.deps, teamOf: () => "team-2" });
    h.manager.send({ roleId: null, team: [], from:LEAD_ON_API, toPaneId: "pane-2", kind: "question", body: "which port?" });
    await outside.answer("pane-2", asking());
    expect(h.replies[0].body).toContain("/lead@team-1/");

    const inside = createHookReplies({ ...h.deps, teamOf: () => "team-1" });
    h.manager.send({ roleId: null, team: [], from:LEAD_ON_API, toPaneId: "pane-3", kind: "question", body: "and yours?" });
    await inside.answer("pane-3", asking());
    expect(h.replies[1].body).toContain("/lead/");
  });
});

function asking(extra: Record<string, unknown> = {}) {
  return {
    agent: "claude",
    reply: "askABC",
    event: { hook_event_name: "Stop" },
    ...extra,
  };
}

describe("answerMailAsk", () => {
  it("hands over what is waiting, rendered by the agent's own plugin", () => {
    const h = setup();
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    // Held, not pushed: a running turn is worth waiting out, and nothing has
    // left the queue for it.
    expect(h.manager.waiting("pane-2")).toBe(1);

    h.channel.answer("pane-2", asking());
    // The whole mapping, not just the body: the sender arrives as a name the
    // receiver can reply TO, and a message is marked standing or traffic by
    // the host so no plugin re-derives it from `kind`.
    expect(h.replies).toEqual([
      {
        paneId: "pane-2",
        id: "askABC",
        body: JSON.stringify({
          decision: "block",
          // The reader stands on no team the deck holds, so the sender is
          // shown in the form that reaches back across teams.
          reason: "mail-1/task/lead@team-1/traffic: take the parser",
        }),
      },
    ]);
    // Booked as handed to the hook, so nothing is left to give out twice.
    expect(h.manager.takeAtTurnEnd("pane-2")).toEqual([]);
  });

  it("hands a hook outside any turn the briefing, and keeps the work for a turn to act on", () => {
    // claude compacting an idle session: its SessionStart takes what it is
    // handed into a context no turn may read. The briefing belongs there;
    // a task booked read there was a task nobody did (task-589).
    const info = vi.spyOn(log, "info");
    const idle: PaneActivity = { state: "done", at: 1, interrupted: false };
    const h = setup({ activity: idle });
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    h.manager.announce("pane-2", "team", "you are analyst-1");
    h.channel.answer("pane-2", asking({ event: { hook_event_name: "SessionStart" } }));
    const body = h.replies[0]?.body ?? "";
    expect(body).toContain("standing: you are analyst-1");
    expect(body).not.toContain("take the parser");
    // Still the deck's, so it is nudged for and its sender told it waits.
    expect(h.manager.waiting("pane-2")).toBe(1);
    expect(info.mock.calls.some(([, line]) => line.includes("1 left for a turn"))).toBe(true);
    // The turn's own hook then hands it over.
    h.channel.answer("pane-2", asking({ reply: "askDEF", event: { hook_event_name: "UserPromptSubmit" } }));
    expect(h.replies[1]?.body).toContain("take the parser");
    info.mockRestore();
  });

  it("calls a briefing a prompt held by its name at a hook outside any turn — not one left for a turn", () => {
    // A session start while the pane is parked on a permission prompt: the
    // briefing waits for the prompt, and only work waits for a turn.
    const info = vi.spyOn(log, "info");
    const approving: PaneActivity = { state: "waiting", since: 1, reason: "permission" };
    const h = setup({ activity: approving });
    h.manager.announce("pane-2", "team", "you are analyst-1");
    h.channel.answer("pane-2", asking({ event: { hook_event_name: "SessionStart" } }));
    const lines = info.mock.calls.map(([, line]) => line);
    expect(lines.some((line) => line.includes("1 held — the pane is at a prompt"))).toBe(true);
    expect(lines.some((line) => line.includes("left for a turn"))).toBe(false);
    info.mockRestore();
  });

  it("hands work through a hook outside any turn while a turn is running through it", () => {
    // Compacted mid-turn: the turn carries on with what it was handed.
    const h = setup({ activity: WORKING });
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    h.channel.answer("pane-2", asking({ event: { hook_event_name: "SessionStart" } }));
    expect(h.replies[0]?.body).toContain("take the parser");
    expect(h.manager.waiting("pane-2")).toBe(0);
  });

  it("answers with nothing rather than leaving the hook to time out", () => {
    // The common case by far. A hook that gets no file waits out its whole
    // timeout, and paying that on every turn end would tax every pane for
    // the sake of the rare one with mail.
    const h = setup();
    h.channel.answer("pane-2",asking());
    expect(h.replies).toEqual([
      { paneId: "pane-2", id: "askABC", body: "" },
    ]);
  });

  it("says nothing at all to a report that asked nothing", () => {
    const h = setup();
    h.channel.answer("pane-2",{ agent: "claude", event: { hook_event_name: "Stop" } });
    expect(h.replies).toEqual([]);
  });

  it("gives mail back when the event cannot carry it after all", () => {
    // An armed event whose renderer declines — the message must survive to
    // be handed over at an event that can, or at a later ask.
    const h = setup({ render: () => null });
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "note", body: "careful" });
    h.channel.answer("pane-2",asking());
    expect(h.replies).toEqual([
      { paneId: "pane-2", id: "askABC", body: "" },
    ]);
    const back = h.manager.takeAtTurnEnd("pane-2");
    expect(back.map((mail) => mail.body)).toEqual(["careful"]);
  });

  it("treats an empty rendering as no rendering at all", () => {
    // The transport arms its collection watchdog only for an answer WITH
    // content, because an empty one carries nothing to lose. So handing
    // messages over and then writing "" books them against a reply nobody
    // watches: they age out of the hand-over memory in thirty seconds with
    // every sender told they were delivered. Nothing in tree returns "" —
    // it takes one third-party renderer, which is the whole point of a
    // contract having a stated behaviour for it.
    const h = setup({ render: () => "" });
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "note", body: "careful" });
    h.channel.answer("pane-2", asking());

    expect(h.replies).toEqual([{ paneId: "pane-2", id: "askABC", body: "" }]);
    // Back in the queue, not booked against an unwatched reply.
    expect(h.manager.takeAtTurnEnd("pane-2").map((mail) => mail.body)).toEqual([
      "careful",
    ]);
  });

  it("puts back a message nobody rendered, to be given out exactly once more", () => {
    // Withdrawing the journal entry is what makes that possible: booked as
    // delivered, it would be a message the agent was never handed and can
    // never be handed again.
    const h = setup({ render: () => null });
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "note", body: "careful" });
    h.channel.answer("pane-2", asking());
    expect(h.manager.inbox("pane-2").messages.map((mail) => mail.body)).toEqual(["careful"]);
    expect(h.manager.inbox("pane-2").messages).toEqual([]);
  });

  it("answers nothing when the feature is switched off mid-flight", () => {
    // The toggle can flip between two hook invocations, and a hook already
    // waiting still deserves an answer.
    const h = setup({ off: true });
    h.channel.answer("pane-2",asking());
    expect(h.replies).toEqual([
      { paneId: "pane-2", id: "askABC", body: "" },
    ]);
  });

  it("answers nothing when the agent's plugin renders no mail", () => {
    const h = setup({ render: undefined });
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "note", body: "careful" });
    h.channel.answer("pane-2",asking());
    expect(h.replies).toEqual([
      { paneId: "pane-2", id: "askABC", body: "" },
    ]);
    // And the message is untouched, still in the queue for a later ask.
    expect(h.manager.takeAtTurnEnd("pane-2")).toHaveLength(1);
  });

  it("treats an envelope with no correlation as one that only reports", () => {
    // Most envelopes are this: a reporter states a fact and asks nothing.
    // Nothing is taken from the queue and nothing is answered.
    //
    // The shapes below were REFUSED until the cutoff, by a permit-list
    // mirroring what the transport could turn into a filename. There is no
    // filename any more, so a correlation is an opaque token and the deck's
    // contract is the transport's: non-empty. What made the old gate worth
    // removing rather than keeping is that it had become the only way to
    // lose a turn — an ask the transport would have carried got no answer
    // and the pane simply never heard back.
    const h = setup();
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    for (const empty of ["", 7, null, undefined]) {
      h.channel.answer("pane-2", asking({ reply: empty }));
    }
    expect(h.replies).toEqual([]);
    // And the message is untouched, still in the queue for a later ask.
    expect(h.manager.takeAtTurnEnd("pane-2")).toHaveLength(1);
  });

  it("answers on a correlation no filename could have held", () => {
    // The other half, and the reason the gate went: these reach the deck
    // now instead of being turned away by a rule about names.
    const h = setup();
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    h.channel.answer("pane-2", asking({ reply: "a b/../x".padEnd(70, "!") }));
    expect(h.replies).toHaveLength(1);
    expect(h.replies[0].id).toBe("a b/../x".padEnd(70, "!"));
    expect(h.replies[0].body).toContain("take the parser");
  });

  it("does not call a refused hand-over an empty inbox", () => {
    // The one place this lane lied about itself. A pane parked on a
    // permission prompt is refused at the door, so the hook goes away with
    // nothing — and the log said "nothing waiting", which is the opposite of
    // what happened: the queue is full and the pane is stuck.
    //
    // Asserted as the ABSENCE of the false phrase rather than the presence of
    // a new one: what must never come back is the lie, not the wording that
    // replaced it.
    const h = setup({ activity: { state: "waiting", since: 1, reason: "permission" } });
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    expect(h.manager.waiting("pane-2")).toBe(1);

    const lines: string[] = [];
    const spy = vi
      .spyOn(log, "info")
      .mockImplementation((_scope, message) => lines.push(message));
    h.channel.answer("pane-2", asking());
    spy.mockRestore();

    // Nothing was handed over, and the message is still queued.
    expect(h.replies).toEqual([{ paneId: "pane-2", id: "askABC", body: "" }]);
    expect(h.manager.waiting("pane-2")).toBe(1);
    expect(lines.join("\n")).not.toContain("nothing waiting");
  });

  it("keeps an agent's own words out of the log line about it", () => {
    // The event name comes out of an envelope, so it is whatever the pane's
    // process wrote. A newline in it forges a second log entry — the one
    // window onto this channel, and the pane can write in it.
    const h = setup();
    const lines: string[] = [];
    const spy = vi
      .spyOn(log, "info")
      .mockImplementation((_scope, message) => lines.push(message));
    h.channel.answer(
      "pane-2",
      asking({ event: { hook_event_name: "Stop\n[web:mail] pane-9 asked on Stop" } }),
    );
    spy.mockRestore();
    expect(lines).toHaveLength(1);
    expect(lines[0]).not.toContain("\n");
    expect(lines[0]).toContain("an unreadable event");
  });

  it("never hands a subagent the pane's mail, and takes nothing from the queue", async () => {
    // codex 0.163, verified live: a subagent's UserPromptSubmit and
    // PostToolUse reach the pane's reporter, and the deck used to answer them
    // — the message landed in the subagent and was booked delivered.
    const h = setup();
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    const take = vi.spyOn(h.manager, "takeAtTurnEnd");
    for (const event of ["UserPromptSubmit", "PostToolUse", "Stop"]) {
      await h.channel.answer("pane-2", asking({ event: { hook_event_name: event, agent_id: "019f-child" } }));
    }
    expect(h.replies.map((reply) => reply.body)).toEqual(["", "", ""]);
    expect(take).not.toHaveBeenCalled();
    expect(h.manager.waiting("pane-2")).toBe(1);
  });

  it("refuses a payload the reporter reduced, whoever raised it", async () => {
    const h = setup();
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    await h.channel.answer("pane-2", asking({ reduced: true }));
    expect(h.replies[0].body).toBe("");
    expect(h.manager.waiting("pane-2")).toBe(1);
  });

  it("refuses an event the agent did not declare as a mail channel", async () => {
    const h = setup();
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    await h.channel.answer("pane-2", asking({ event: { hook_event_name: "PermissionRequest" } }));
    expect(h.replies[0].body).toBe("");
    expect(h.manager.waiting("pane-2")).toBe(1);
  });

  it("still hands the main agent its mail on a declared channel", async () => {
    const h = setup();
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    await h.channel.answer("pane-2", asking());
    expect(h.replies[0].body).toContain("take the parser");
    expect(h.manager.waiting("pane-2")).toBe(0);
  });

  it("puts the messages back when the answer reached nobody", async () => {
    // The messages left the queue to travel in that answer. If it reaches
    // nobody — the hook timed out, the process died — they are gone and
    // nobody is told. The transport used to guess at this by waiting out a
    // window; it now says so, and this is what the deck does about it.
    const h = setup({ lost: true });
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    expect(await h.channel.answer("pane-2", asking())).toBeUndefined();
    expect(h.replies).toHaveLength(1);
    const back = h.manager.takeAtTurnEnd("pane-2");
    expect(back.map((mail) => mail.body)).toEqual(["take the parser"]);
  });

  it("keeps the messages taken when the answer landed", async () => {
    // The other half, and the one that must NOT put anything back: a
    // delivered answer means the hook has them.
    const h = setup();
    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    expect(await h.channel.answer("pane-2", asking())).toBe(h.replies[0].body);
    expect(h.manager.takeAtTurnEnd("pane-2")).toEqual([]);
  });

  it("puts messages back into the queue they came from, not into a later one", async () => {
    // The answer resolves a moment after the hand-over, and the feature can
    // be switched off in between — which destroys the queues. Restoring into
    // whatever manager is live NOW would put messages into a fresh queue the
    // user had deliberately cleared.
    const h = setup({ lost: true });
    const replaced = createMailManager({
      activityOf: () => WORKING,
      subscribeActivity: () => () => {},
      subscribeChannels: () => () => {},
      wake: () => true,
      asksAtTurnEnd: () => true,
      now: () => 1_000,
      schedule: () => () => {},
    });
    let live: MailManager = h.manager;
    const channel = createHookReplies({ ...h.deps, mail: () => live });

    h.manager.send({ roleId: null, team: [], from:A, toPaneId: "pane-2", kind: "task", body: "take the parser" });
    const pending = channel.answer("pane-2", asking());
    live = replaced; // the toggle went off and on again

    await pending;
    expect(replaced.takeAtTurnEnd("pane-2")).toEqual([]);
    expect(h.manager.takeAtTurnEnd("pane-2").map((mail) => mail.body)).toEqual(["take the parser"]);
  });
});

describe("an independent role on the same response", () => {
  function withRoles(lost = false, render?: MailReplyRenderer, broken = false) {
    const h = setup({ lost, render: ({ role, messages }) => [role, ...messages.map((m) => m.body)].join(" ") });
    const replied = vi.fn(async (_delivered: boolean) => {});
    const offer = vi.fn(async () => ({ text: "role", replied }));
    const status = h.deps.statusFor();
    const channel = createHookReplies({
      ...h.deps,
      roles: { offer },
      statusFor: () => ({
        ...status,
        mail: {
          channels: CHANNELS, render: render ?? status.mail?.render ?? RENDER,
          roleContext: () => {
            if (broken) throw new Error("malformed");
            return { conversation: "s", compacted: false };
          },
        },
      }),
    });
    return { ...h, channel, offer, replied };
  }
  const ask = asking({ event: { hook_event_name: "PostToolUse" } });

  it("replies with just the role when mail is empty", async () => {
    const h = withRoles();
    await h.channel.answer("p", ask, WORKING, 7);
    expect(h.offer).toHaveBeenCalledWith("p", 7, { conversation: "s", compacted: false });
    expect(h.replies[0].body).toBe("role");
    expect(h.replied).toHaveBeenCalledWith(true);
  });

  it("keeps all mail when the renderer can only fit the role", async () => {
    const h = withRoles(false, ({ role, messages, waiting }) => messages.length ? null : `${role} ${waiting}`);
    h.manager.send({ roleId: null, team: [], from: A, toPaneId: "p", kind: "note", body: "long" });
    await h.channel.answer("p", ask, WORKING, 7);
    expect(h.replies[0].body).toBe("role 1");
    expect(h.replied).toHaveBeenCalledWith(true);
    expect(h.manager.waiting("p")).toBe(1);
  });

  it("delivers mail without acknowledging an oversized role", async () => {
    const h = withRoles(false, (input) => input.role ? null : RENDER(input));
    h.manager.send({ roleId: null, team: [], from: A, toPaneId: "p", kind: "note", body: "alive" });
    await h.channel.answer("p", ask, WORKING, 7);
    expect(h.replies[0].body).toContain("alive");
    expect(h.manager.waiting("p")).toBe(0);
    expect(h.replied).toHaveBeenCalledWith(false);
  });

  it("still answers ordinary mail when the optional role decoder throws", async () => {
    const h = withRoles(false, RENDER, true);
    h.manager.send({ roleId: null, team: [], from: A, toPaneId: "p", kind: "note", body: "text" });
    await h.channel.answer("p", ask, WORKING, 7);
    expect(h.replies[0].body).toContain("text");
    expect(h.offer).not.toHaveBeenCalled();
  });

  it("returns both parts when the hook has gone", async () => {
    const h = withRoles(true);
    h.manager.send({ roleId: null, team: [], from: A, toPaneId: "p", kind: "question", body: "here?" });
    await h.channel.answer("p", ask, WORKING, 7);
    expect(h.replies[0].body).toBe("role here?");
    expect(h.replied).toHaveBeenCalledWith(false);
    expect(h.manager.waiting("p")).toBe(1);
  });

  it("lets neither a child nor an unidentified terminal claim a role", async () => {
    const h = withRoles();
    await h.channel.answer("p", asking({ event: { ...ask.event, agent_id: "child" } }), WORKING, 7);
    await h.channel.answer("p", ask, WORKING);
    expect(h.offer).not.toHaveBeenCalled();
  });
});
