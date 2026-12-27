import { describe, expect, it } from "vitest";
import {
  attributeCodexEvent,
  CODEX_MAIL_CHANNELS,
  normalizeCodexStatus as normalize,
  normalizeCodexProgram,
  codexRoleContext,
  renderCodexMail,
} from "./status";

const ASKS_FOR_MAIL = CODEX_MAIL_CHANNELS.map((channel) => channel.event);

const wrap = (event: Record<string, unknown>) => ({ agent: "codex", event });
// These single-fact cases assert edges; question sequences below the plugin
// boundary are exercised with committed decoder state in questionWaits.test.ts.
const normalizeCodexStatus = (...args: Parameters<typeof normalize>) => {
  const result = normalize(...args);
  if (result?.kind !== "status-reduction") return result;
  expect(result.events.length).toBeLessThanOrEqual(1);
  return result.events[0] ?? null;
};

it("does not treat malformed output or non-blocking context as a Stop continuation", () => {
  for (const reply of ["", "{", "null", "[]", "{}",
    '{"decision":"block","reason":""}', '{"should_block":true}',
    '{"continue":false,"decision":"block","reason":"continue"}',
    '{"hookSpecificOutput":{"hookEventName":"Stop","additionalContext":"context"}}',
  ]) {
    expect(normalizeCodexStatus(wrap({ hook_event_name: "Stop" }), 200, { reply }))
      .toEqual({ kind: "turn-end", at: 200 });
  }
});

describe("renderCodexMail", () => {
  const messages = [
    { id: "mail-3", kind: "task" as const, body: "take the parser", from: "lead" },
  ];
  const render = (hook_event_name: string, cliVersion: string | null = "0.147.0") =>
    renderCodexMail({ event: { hook_event_name }, messages, cliVersion });

  it("delivers instructions once before quoted traffic and even without mail", () => {
    const role = "<keepdeck_role>work</keepdeck_role>";
    for (const name of ["SessionStart", "UserPromptSubmit", "PostToolUse"]) {
      const event = { hook_event_name: name, session_id: "main", source: "compact" };
      expect(codexRoleContext(event)).toEqual({ conversation: "main", compacted: name === "SessionStart" });
      for (const letters of [[], messages]) {
        const output = renderCodexMail({ role, event, messages: letters, cliVersion: "0.180.0" });
        const text = JSON.parse(output ?? "null").hookSpecificOutput.additionalContext;
        expect(text.split(role)).toHaveLength(2);
        expect(text.startsWith(role)).toBe(true);
        if (!letters.length) expect(text).toBe(role);
        else expect(text).toContain("take the parser");
      }
    }
  });

  it("withholds the role from children, anonymous reports and Stop", () => {
    const event = { hook_event_name: "SessionStart", session_id: "main" };
    expect(codexRoleContext({ ...event, agent_type: "child" })).toBeNull();
    expect(codexRoleContext({ ...event, agent_id: "child" })).toBeNull();
    expect(codexRoleContext({ ...event, session_id: "" })).toBeNull();
    expect(codexRoleContext({ ...event, hook_event_name: "Stop" })).toBeNull();
    expect(codexRoleContext(event)?.compacted).toBe(false);
  });

  it("answers a turn end in the shape codex's own wire structs name", () => {
    // These field names are read out of the shipped 0.147 binary
    // (`StopCommandOutputWire`, `BlockDecisionWire`), not out of a doc. The
    // names this file used before — should_block, block_reason,
    // continuation_fragments — appear NOWHERE in that binary, so every
    // answer was rejected and the teammate learnt nothing.
    const answer = JSON.parse(render("Stop") ?? "null");
    expect(answer).toEqual({ decision: "block", reason: expect.any(String) });
    // codex refuses `decision: block` with an empty reason, and the reason
    // IS the delivery — it is what the model reads next.
    expect(answer.reason).toContain("take the parser");
    expect(answer.reason).toContain("lead");
  });

  it("appends to a prompt through hookSpecificOutput, camelCase and named", () => {
    // A bare `additionalContext` at the root does not validate; it has to sit
    // under hookSpecificOutput WITH its hookEventName.
    expect(JSON.parse(render("UserPromptSubmit") ?? "null")).toEqual({
      hookSpecificOutput: {
        hookEventName: "UserPromptSubmit",
        additionalContext: expect.stringContaining("take the parser"),
      },
    });
  });

  it("carries nothing on the events that can carry nothing", () => {
    // Printing on these leaves a history cell in codex's transcript for no
    // effect at all.
    expect(render("PermissionRequest")).toBeNull();
  });

  it("reaches a RUNNING turn through PostToolUse", () => {
    // The mid-turn door, and the point of the whole feature: a person can
    // correct a working agent through mail instead of typing over their own
    // half-written message.
    //
    // This event used to be refused here, on the belief that it read nothing
    // back. codex's own generated schema for it allows exactly this pair,
    // and its source calls what comes back "model-facing hook feedback".
    expect(JSON.parse(render("PostToolUse") ?? "null")).toEqual({
      hookSpecificOutput: {
        hookEventName: "PostToolUse",
        additionalContext: expect.stringContaining("take the parser"),
      },
    });
  });

  it("carries the briefing a compaction re-states as SessionStart context", () => {
    // codex's generated session-start output schema allows exactly this
    // pair under its own event name.
    expect(JSON.parse(render("SessionStart") ?? "null")).toEqual({
      hookSpecificOutput: {
        hookEventName: "SessionStart",
        additionalContext: expect.stringContaining("take the parser"),
      },
    });
  });

  it("speaks the pre-0.147 schema to a pre-0.147 install", () => {
    // The schema belongs to the RELEASE. An install that has not updated
    // still wants the names the current binary no longer has.
    expect(JSON.parse(render("Stop", "0.146.0") ?? "null")).toEqual({
      should_block: true,
      block_reason: expect.any(String),
      continuation_fragments: [{ text: expect.stringContaining("take the parser") }],
    });
    expect(JSON.parse(render("UserPromptSubmit", "0.146.0") ?? "null")).toEqual({
      additional_context: expect.stringContaining("take the parser"),
    });
  });

  it("treats the changeover release itself as new, and an unknown version too", () => {
    // The boundary is inclusive: 0.147.0 IS the release that changed.
    expect(JSON.parse(render("Stop", "0.147.0") ?? "null")).toHaveProperty("decision");
    // A two-component version compares as if the third were zero, so 0.147
    // must not rank below 0.147.0 and fall back to a retired protocol.
    expect(JSON.parse(render("Stop", "0.147") ?? "null")).toHaveProperty("decision");
    expect(JSON.parse(render("Stop", "1.0.0") ?? "null")).toHaveProperty("decision");
    // And no version at all reads as "assume current": a probe can fail for
    // reasons that have nothing to do with the release, and guessing old
    // would break every install that works.
    expect(JSON.parse(render("Stop", null) ?? "null")).toHaveProperty("decision");
    expect(JSON.parse(render("Stop", "not-a-version") ?? "null")).toHaveProperty("decision");
  });
});

describe("normalizeCodexStatus", () => {
  it("maps the turn boundaries and the permission wait", () => {
    expect(
      normalizeCodexStatus(wrap({ hook_event_name: "UserPromptSubmit" }), 100),
    ).toEqual({ kind: "turn-start", at: 100 });
    expect(
      normalizeCodexStatus(wrap({ hook_event_name: "Stop" }), 200),
    ).toEqual({ kind: "turn-end", at: 200 });
    // The approval-resolution stand-in: an approved tool's completion is
    // the first post-approval hook codex offers.
    expect(
      normalizeCodexStatus(wrap({ hook_event_name: "PostToolUse" }), 250),
    ).toEqual({ kind: "resumed", at: 250, reason: "permission" });
    expect(
      normalizeCodexStatus(wrap({ hook_event_name: "PermissionRequest" }), 300),
    ).toEqual({ kind: "waiting", at: 300, reason: "permission" });
  });

  it("follows a goal into a new request and refines the terminal error only for that request", () => {
    let state: unknown;
    const root = (word: string, at: number) => {
      const result = normalizeCodexProgram({ app: "codex", state: word, id: null, reason: null, progress: null }, at, state);
      if (result?.kind !== "status-reduction") throw new Error("Missing root");
      state = result.state;
    };
    root("working", 100);
    for (const turn_id of ["first", "first", "second"]) {
      const result = normalize(wrap({ hook_event_name: "PreModelRequest", turn_id, kind: "sampling" }), 150, { state });
      if (result?.kind !== "status-reduction") throw new Error("Missing sampling state");
      expect(result.events).toEqual([]);
      state = result.state;
    }
    root("error", 300);
    const finish = (id: string) => normalize({
      agent: "codex", kind: "store.record", record: {
        timestamp: "2026-08-01T10:00:00Z", "payload.type": "task_complete", "payload.turn_id": id,
        "payload.error": { codex_error_info: "model_not_found" },
      },
    }, 400, { state });
    expect(finish("first")).toMatchObject({ diagnostic: "unmatched-failure", events: [] });
    expect(finish("second")).toMatchObject({ events: [{ kind: "turn-failed", error: "model_not_found" }] });
    root("working", 500);
    expect(finish("second")).toMatchObject({ diagnostic: "unmatched-failure", events: [] });
  });

  it("pairs terminal records with a prompt before disturbing the current wait", () => {
    const start = normalize(wrap({ hook_event_name: "UserPromptSubmit", turn_id: "current" }), 100);
    if (start?.kind !== "status-reduction") throw new Error("Missing prompt");
    const finish = (type: string, turn: string | undefined) => normalize({
      agent: "codex", kind: "store.record", record: {
        timestamp: "2026-08-01T10:00:00Z", "payload.type": type, "payload.turn_id": turn,
        "payload.error": { codex_error_info: "usage_limit_exceeded" },
      },
    }, 400, { state: start.state });
    expect(finish("task_complete", "old")).toMatchObject({ events: [], diagnostic: "unmatched-failure" });
    expect(finish("task_complete", undefined)).toMatchObject({ events: [], diagnostic: "unmatched-failure" });
    expect(finish("turn_aborted", "old")).toBeNull();
    expect(finish("turn_aborted", "current")).toMatchObject({ events: [{ kind: "interrupted" }] });
    expect(finish("task_complete", "current")).toMatchObject({
      events: [{ kind: "turn-failed", providerCode: "usage_limit_exceeded" }],
    });
  });

  it("reads the carried rollout record itself, not the host's word for it", () => {
    // The host carried this because THIS plugin's watch named it — two
    // clauses, one of them a level down — and copied two fields. What it
    // means is decided here.
    const carried = (extra: Record<string, unknown> = {}) => ({
      agent: "codex",
      kind: "store.record",
      record: {
        timestamp: "2026-08-01T10:00:00Z",
        "payload.type": "turn_aborted",
        ...extra,
      },
    });
    expect(normalizeCodexStatus(carried(), 400)).toEqual({
      kind: "interrupted",
      at: Date.parse("2026-08-01T10:00:00Z"),
    });

    // A non-Esc abort did not COMPLETE either — "Done" would announce a
    // finish nobody got; the quiet "Interrupted" is the smaller lie. The
    // reason is not even carried now, because every one reads the same.
    expect(
      normalizeCodexStatus(carried({ "payload.reason": "budget_exceeded" }), 400),
    ).toEqual({ kind: "interrupted", at: Date.parse("2026-08-01T10:00:00Z") });

    // No usable time is no edge: the guard places this instant against the
    // turn it would end, and one it cannot place would end a running turn.
    expect(
      normalizeCodexStatus(carried({ timestamp: "not a date" }), 400),
    ).toBeNull();
    expect(normalizeCodexStatus({ agent: "codex", kind: "store.record" }, 400)).toBeNull();
  });

  it("drops untracked events and garbage", () => {
    expect(
      normalizeCodexStatus(wrap({ hook_event_name: "SessionStart" }), 100),
    ).toBeNull();
    expect(normalizeCodexStatus({ agent: "codex" }, 100)).toBeNull();
    expect(normalizeCodexStatus(42, 100)).toBeNull();
  });
});

describe("the armed events and the renderer agree", () => {
  it("renders exactly the events that are armed to ask, and nothing else", () => {
    // Same invariant as claude's, and codex names the hazard itself: a drift
    // between the arming and the rendering is silent. Armed but unrendered
    // costs the hook's whole wait on every fire; rendered but unarmed sends
    // that event's mail through a terminal nudge nobody meant to pay for.
    const messages = [
      { id: "mail-1", kind: "task", body: "take the parser", from: "lead" },
    ];
    for (const event of ASKS_FOR_MAIL) {
      expect(
        renderCodexMail({
          event: { hook_event_name: event },
          messages,
          cliVersion: "0.147.0",
        }),
        `${event} is armed to ask but renders nothing`,
      ).not.toBeNull();
    }
    for (const event of ["PermissionRequest"]) {
      expect(
        renderCodexMail({
          event: { hook_event_name: event },
          messages,
          cliVersion: "0.147.0",
        }),
        `${event} renders mail but is not armed to ask`,
      ).toBeNull();
    }
    // The RETIRED schema carries the mid-turn event no further than the
    // boundary ones it already knew: whether it could was never measured,
    // and inventing a shape there is refused wholesale by codex and printed
    // into the pane. An install that old keeps its mail for a turn boundary.
    expect(
      renderCodexMail({
        event: { hook_event_name: "PostToolUse" },
        messages,
        cliVersion: "0.146.0",
      }),
    ).toBeNull();
  });
});

describe("the Interrupt hook", () => {
  it("is the user's Esc, pushed: the same edge the rollout reports later", () => {
    expect(normalizeCodexStatus(wrap({ hook_event_name: "Interrupt", session_id: "s1" }), 300)).toEqual({
      kind: "interrupted",
      at: 300,
    });
  });
});

describe("the PostCompact hook", () => {
  it("reports the context rebuilt, which retires a recorded failure", () => {
    // Verified live on 0.163.0: a manual compaction after a failed turn runs
    // no prompt or stop hook, so this is the only edge that says so.
    expect(normalizeCodexStatus(wrap({ hook_event_name: "PostCompact", session_id: "s1" }), 400)).toEqual({
      kind: "context-compacted",
      at: 400,
    });
  });
});

describe("the SessionStart hook", () => {
  it("reads a compaction as the context rebuilt, so its own ask carries the re-stated briefing", () => {
    // Verified live on 0.163.0: an automatic compaction runs SessionStart
    // with source `compact` before the continuing model request, and its
    // additionalContext reaches that request.
    expect(normalizeCodexStatus(wrap({ hook_event_name: "SessionStart", source: "compact" }), 410)).toEqual({
      kind: "context-compacted",
      at: 410,
    });
  });

  it("mints nothing for a session starting at its prompt", () => {
    for (const source of ["startup", "resume", "clear", "fork"]) {
      expect(normalizeCodexStatus(wrap({ hook_event_name: "SessionStart", source }), 410), source).toBeNull();
    }
  });
});

describe("attributeCodexEvent", () => {
  // Verified live on 0.163.0: a subagent's hook carries agent_id and
  // agent_type beside the root's own session id.
  const root = { session_id: "019f-root", cwd: "/repo" };

  it("reads a hook without agent_id as the main agent's, moving the pane", () => {
    expect(attributeCodexEvent(wrap({ hook_event_name: "Stop", ...root }))).toEqual({
      event: "Stop", actor: "main", status: true,
    });
  });

  it("reads agent_id as a subagent's, which never moves the pane", () => {
    for (const event of ["UserPromptSubmit", "PermissionRequest", "PostToolUse"]) {
      expect(
        attributeCodexEvent(wrap({ hook_event_name: event, ...root, agent_id: "019f-child", agent_type: "default" })),
      ).toEqual({ event, actor: "child", status: false });
    }
  });

  it("names nobody for a reduced payload, but keeps its status edge", () => {
    // A stranded Stop is what the reduction exists to prevent.
    expect(
      attributeCodexEvent({ agent: "codex", reduced: true, event: { hook_event_name: "Stop" } }),
    ).toEqual({ event: "Stop", actor: "unknown", status: true });
  });

  it("reads the main rollout as the main agent's", () => {
    expect(attributeCodexEvent({ agent: "codex", kind: "store.record", record: {} })).toEqual({
      event: null, actor: "main", status: true,
    });
  });

  it("asks for mail on its session start, turn boundaries and tool boundary", () => {
    // The session start runs before any turn: it is handed the briefing, and
    // work waits for the turn that acts on it.
    expect(CODEX_MAIL_CHANNELS).toEqual([
      { event: "SessionStart", atTurnEnd: false, outsideTurn: true },
      { event: "UserPromptSubmit", atTurnEnd: false },
      { event: "PostToolUse", atTurnEnd: false },
      { event: "Stop", atTurnEnd: true },
    ]);
  });
});
