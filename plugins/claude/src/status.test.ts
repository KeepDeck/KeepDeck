import { describe, expect, it } from "vitest";
import {
  attributeClaudeEvent,
  claudeProgram,
  claudePermissionMode,
  MOD_COMPLETE_EVENT,
  MOD_INTERRUPT_EVENT,
  MOD_PROMPT_ACCEPTED_EVENT,
  normalizeClaudeStatus,
} from "./status";

/** Hook payloads as the reporter wraps them (event verbatim from stdin). */
const wrap = (event: Record<string, unknown>) => ({ agent: "claude", event });

describe("Claude Code terminal records", () => {
  const report = (state: string, previous?: unknown, id: string | null = null) =>
    claudeProgram.normalize({ app: "claude-code", state, reason: null, id, progress: null }, 200, previous);

  it("keeps an authentication dialog distinct from folder trust", () => {
    const dialog = { app: "claude-code", state: "blocked", id: null, reason: "auth", progress: null };
    const result = claudeProgram.normalize(dialog, 100, undefined, { generation: 0 });
    expect(result?.kind === "status-reduction" && result.receipt?.confirmByProgram).toBeUndefined();
  });

  it("leaves the root alone when a background task reports or clears its own result", () => {
    for (const state of ["working", "done", "error", "clear"]) {
      expect(report(state, undefined, "bash/task")).toBeNull();
    }
    expect(report("unknown")).toBeNull();
  });

  it("distinguishes Esc during work from acknowledging a completed answer", () => {
    const start = report("working");
    if (start?.kind !== "status-reduction") throw new Error("Missing terminal checkpoint");
    expect(report("working", start.state)).toMatchObject({ events: [] });
    expect(report("idle", start.state)).toMatchObject({
      events: [{ kind: "interrupted", at: 200, scope: "main" }],
    });
    const result = report("done", start.state);
    if (result?.kind !== "status-reduction") throw new Error("Missing result");
    expect(report("idle", result.state)).toBeNull();
  });
});

/** Join a Stop snapshot to the later main answer, as the tracker does. */
function confirmed(stop: unknown, at: number) {
  const snapshot = normalizeClaudeStatus(stop, at - 1);
  if (snapshot?.kind !== "status-reduction") throw new Error("Missing Stop snapshot");
  const result = normalizeClaudeStatus(wrap({ hook_event_name: MOD_COMPLETE_EVENT }), at, {
    state: snapshot.state,
  });
  if (result?.kind !== "status-reduction") throw new Error("Stop was not consumed");
  expect(result.events).toHaveLength(1);
  return result.events[0];
}

describe("the mode claude says it runs in", () => {
  it("maps claude's names onto the host's: only bypass is YOLO", () => {
    expect(claudePermissionMode("bypassPermissions")).toBe("yolo");
    // Neither ever puts a prompt to the user: `dontAsk` refuses instead.
    for (const name of ["auto", "dontAsk"]) expect(claudePermissionMode(name), name).toBe("auto");
    for (const name of ["default", "manual", "acceptEdits", "plan"]) {
      expect(claudePermissionMode(name), name).toBe("ask");
    }
    for (const unknown of ["somethingNew", undefined, 3]) expect(claudePermissionMode(unknown)).toBeNull();
  });

  it("reports the main agent's mode beside the turn edge its hook carries", () => {
    // The launch asked for bypass, settings disabled it: claude says "auto"
    // on its very first prompt, and that is what the pane must show.
    expect(
      normalizeClaudeStatus(
        wrap({ hook_event_name: "UserPromptSubmit", session_id: "s", permission_mode: "auto" }),
        100,
      ),
    ).toEqual({
      kind: "status-reduction",
      state: undefined,
      events: [
        { kind: "turn-start", at: 100 },
        { kind: "permission-mode", at: 100, mode: "auto" },
      ],
    });
  });

  it("reports the mode alone from a hook that carries no turn edge", () => {
    expect(
      normalizeClaudeStatus(
        wrap({ hook_event_name: "PostToolBatch", session_id: "s", permission_mode: "bypassPermissions" }),
        100,
      ),
    ).toEqual({ kind: "status-reduction", state: undefined, events: [{ kind: "permission-mode", at: 100, mode: "yolo" }] });
  });

  it("never takes a subagent's mode for the pane's", () => {
    expect(
      normalizeClaudeStatus(
        wrap({ hook_event_name: "PostToolUse", session_id: "s", agent_id: "a-1", permission_mode: "default" }),
        100,
      ),
    ).toEqual({ kind: "resumed", at: 100 });
  });
});

describe("normalizeClaudeStatus", () => {
  it("keeps every Stop provisional, even when the mail reply is empty or lost", () => {
    const stop = wrap({ hook_event_name: "Stop" });
    for (const reply of [undefined, "", "{", '{"decision":"block","reason":"continue"}',
      '{"hookSpecificOutput":{"hookEventName":"Stop","additionalContext":"continue"}}',
    ]) {
      expect(normalizeClaudeStatus(stop, 200, { reply })).toMatchObject({
        kind: "status-reduction", events: [{ kind: "resumed", at: 200 }],
      });
    }
  });

  it("maps the turn boundaries", () => {
    expect(
      normalizeClaudeStatus(wrap({ hook_event_name: "UserPromptSubmit" }), 100),
    ).toEqual({ kind: "turn-start", at: 100 });
    expect(
      confirmed(wrap({ hook_event_name: "Stop" }), 200),
    ).toEqual({ kind: "turn-end", at: 200 });
    // The approval-resolution stand-in: claude has no reply hook, but an
    // approved tool's completion proves the wait resolved.
    expect(
      normalizeClaudeStatus(wrap({ hook_event_name: "PostToolUse" }), 250),
    ).toEqual({ kind: "resumed", at: 250 });
  });

  it("only attributes a late failure to the matching main prompt and conversation", () => {
    const start = normalizeClaudeStatus(wrap({
      hook_event_name: "UserPromptSubmit", session_id: "main", prompt_id: "p2",
    }), 100);
    if (start?.kind !== "status-reduction") throw new Error("Missing prompt");
    const fail = (extra: Record<string, unknown>) => normalizeClaudeStatus(wrap({
      hook_event_name: "StopFailure", session_id: "main", prompt_id: "p2", error: "billing_error", ...extra,
    }), 200, { state: start.state, conversation: "main" });
    expect(fail({ prompt_id: "p1" })).toMatchObject({ events: [], diagnostic: "unmatched-failure" });
    expect(fail({ session_id: "retired" })).toMatchObject({ events: [], diagnostic: "unmatched-failure" });
    expect(fail({ agent_id: "child" })).toBeNull();
    expect(fail({})).toEqual({ kind: "turn-failed", at: 200, error: "billing_error" });
  });

  it("maps StopFailure with claude's typed reason and prose", () => {
    expect(
      normalizeClaudeStatus(
        wrap({
          hook_event_name: "StopFailure",
          error: "rate_limit",
          error_details: "Weekly limit reached",
        }),
        300,
      ),
    ).toEqual({
      kind: "turn-failed",
      at: 300,
      error: "rate_limit",
      detail: "Weekly limit reached",
    });
    // No detail key when claude sent none.
    const failed = normalizeClaudeStatus(
      wrap({ hook_event_name: "StopFailure", error: "overloaded" }),
      300,
    );
    expect(failed).toEqual({ kind: "turn-failed", at: 300, error: "overloaded" });
    expect(failed && "detail" in failed).toBe(false);
    // A malformed error field degrades to "unknown", never to a crash.
    expect(
      normalizeClaudeStatus(wrap({ hook_event_name: "StopFailure" }), 300),
    ).toEqual({ kind: "turn-failed", at: 300, error: "unknown" });
  });

  it("reports no failure when the session merely outgrew its window", () => {
    // The real 400, verbatim from the pane that reported this (2.1.226):
    // claude compacted and carried on, so nothing about the turn ended. What
    // is still reported is the bracket release `turn-failed` used to carry —
    // it ends nothing, and folds to an identity at a pane holding none.
    for (const details of [
      '400 {"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 1001633 tokens > 1000000 maximum"}}',
      "400 input is too long for requested model",
    ]) {
      expect(
        normalizeClaudeStatus(
          wrap({
            hook_event_name: "StopFailure",
            error: "invalid_request",
            error_details: details,
          }),
          300,
        ),
      ).toEqual({ kind: "agent-turns-cleared", at: 300 });
    }
  });

  it("still fails an invalid request it cannot read as an overflow", () => {
    // The reason alone must not swallow a failure: a genuinely malformed
    // request carries the same `invalid_request`, and a payload the reporter
    // truncated past its size cap arrives with no prose at all. Reading
    // neither as "the context filled up" is the whole point of the narrow
    // signature — an unread failure has to reach the user.
    for (const event of [
      {
        hook_event_name: "StopFailure",
        error: "invalid_request",
        error_details: "400 tools.0.custom.name: string too long",
      },
      { hook_event_name: "StopFailure", error: "invalid_request" },
      {
        hook_event_name: "StopFailure",
        error: "invalid_request",
        error_details: { message: "prompt is too long" },
      },
    ]) {
      expect(normalizeClaudeStatus(wrap(event), 300)).toMatchObject({
        kind: "turn-failed",
        error: "invalid_request",
      });
    }
  });

  it("reads SessionStart as a rebuild or as a conversation opened at the prompt", () => {
    // `source` is a closed enum in claude's own hook schema (2.1.222):
    // startup / resume / clear / compact / fork. The rebuild may run inside
    // a turn, so it is only ever a compaction; the other four open a
    // conversation with nothing running — ready.
    expect(
      normalizeClaudeStatus(
        wrap({ hook_event_name: "SessionStart", source: "compact" }),
        400,
      ),
    ).toEqual({ kind: "context-compacted", at: 400 });

    for (const source of ["startup", "resume", "clear", "fork"]) {
      expect(
        normalizeClaudeStatus(
          wrap({ hook_event_name: "SessionStart", source }),
          400,
        ),
        source,
      ).toEqual({ kind: "ready", at: 400 });
    }
    // A source the enum grows past us, or one a reporter could not fill,
    // claims nothing — the direction that adds no state.
    for (const source of [undefined, "reload"]) {
      expect(
        normalizeClaudeStatus(wrap({ hook_event_name: "SessionStart", source }), 400),
        String(source),
      ).toBeNull();
    }
  });

  it.each([
    { source: "compact", session_id: "s" },
    { source: "startup", session_id: "s", agent_id: "child" },
  ])("requires the main startup hook to dismiss a launch dialog ($source, $session_id)", (fields) => {
    const dialog = { app: "claude-code", state: "blocked", id: null, reason: "permission", progress: null };
    const wait = claudeProgram.normalize(dialog, 90, undefined, { generation: 0 });
    const result = normalizeClaudeStatus(wrap({ hook_event_name: "SessionStart", ...fields }), 100, {
      observation: { generation: 0, checkpoint: wait?.kind === "status-reduction" ? wait.receipt?.state : undefined, program: dialog },
    });
    expect(result?.kind === "status-reduction" ? result.retract : undefined).toBeUndefined();
  });

  it("parks the turn while claude reports background work in flight", () => {
    // The probe-verified shape (2.1.220): the main thread replied, and a
    // background agent it launched is still running behind it.
    expect(
      confirmed(
        wrap({
          hook_event_name: "Stop",
          last_assistant_message: "LAUNCHED",
          background_tasks: [
            {
              id: "acb5bea0d1b3101fd",
              type: "subagent",
              status: "running",
              description: "Sleep then report",
              agent_type: "general-purpose",
            },
          ],
        }),
        600,
      ),
    ).toEqual({ kind: "parked", at: 600 });
    // Entry STATUS is never read: claude lists only in-flight work. Pinned
    // so a future "helpful" filter on `status` has to break a test rather
    // than the contract.
    expect(
      confirmed(
        wrap({
          hook_event_name: "Stop",
          background_tasks: [{ id: "q1", type: "subagent", status: "pending" }],
        }),
        660,
      ),
    ).toEqual({ kind: "parked", at: 660 });
    // The rest of the allowlist. `workflow` is published; `MCP task` is not
    // — it is one of the six kinds the shipped mapper emits beyond the
    // documented enum, and the only one of those six that is genuinely work
    // this pane is waiting on. Note the SPACE: it is a display-ish string,
    // not an identifier, so it is pinned literally.
    for (const task of [
      { id: "w1", type: "workflow", status: "running" },
      { id: "m1", type: "MCP task", status: "running", server: "gh", tool: "x" },
      // A monitor parks only when it names a SERVER — see below.
      { id: "m2", type: "monitor", status: "running", server: "gh", tool: "y" },
    ]) {
      expect(
        confirmed(
          wrap({ hook_event_name: "Stop", background_tasks: [task] }),
          670,
        ),
      ).toEqual({ kind: "parked", at: 670 });
    }
  });

  it("waits for an MCP monitor but not for a WebSocket one", () => {
    // The wire collapses claude's two monitor kinds into one string, and
    // for this question they are opposites: an MCP monitor is a tool call
    // that returns, a WebSocket monitor can watch a stream that never
    // fires — and parking on one that never fires is the unrecoverable
    // failure the allowlist exists to prevent. The mapper attaches
    // `server`/`tool` to the MCP kind and nothing to the other, so the
    // presence of `server` IS the discriminator.
    expect(
      confirmed(
        wrap({
          hook_event_name: "Stop",
          background_tasks: [{ id: "ws", type: "monitor", status: "running" }],
        }),
        680,
      ),
    ).toEqual({ kind: "turn-end", at: 680 });
    // A non-string `server` is not a server, and neither is an empty one —
    // a blank string NAMES nothing, so reading it as a name would park on
    // exactly the monitor this check exists to exclude.
    for (const server of [7, null, {}, ""]) {
      expect(
        confirmed(
          wrap({
            hook_event_name: "Stop",
            background_tasks: [
              { id: "ws", type: "monitor", status: "running", server },
            ],
          }),
          680,
        ),
        String(server),
      ).toEqual({ kind: "turn-end", at: 680 });
    }
  });

  it("holds the turn open for no OTHER kind the shipped mapper emits", () => {
    // Every kind claude 2.1.220 can put on the wire that is not on the
    // allowlist, each excluded for its own reason:
    //
    // - shell: the user parked it deliberately — a dev server, a watcher, a
    //   tail. It may never finish, and nothing wakes the session when it
    //   does (the agent polls it with BashOutput inside a turn). Treating it
    //   as parking meant one `npm run dev` made EVERY later turn park.
    // - teammate: an IDLE teammate is indistinguishable from a busy one
    //   here. It keeps status "running", its `isIdle` flag never reaches the
    //   payload, and the entry outlives its idleness — claude evicts only
    //   TERMINAL tasks. Parking on it would strand the pane on "Working" for
    //   the whole life of the team.
    // - cloud session: a detached `--bg` run that `claude agents` owns; it
    //   does not wake this session.
    // - dream / auto-mode scan: ambient housekeeping, not the turn.
    // - an unknown kind: of the six kinds beyond the published enum, five
    //   were not work, so silence is the better prior. A record with NO type
    //   at all is the same case.
    for (const task of [
      { id: "by2qgl1uz", type: "shell", status: "running", command: "npm run dev" },
      { id: "t1", type: "teammate", status: "running", description: "Reviewer" },
      { id: "c1", type: "cloud session", status: "running" },
      { id: "d1", type: "dream", status: "running" },
      { id: "a2", type: "auto-mode scan", status: "running" },
      { id: "u1", type: "telepathy", status: "running" },
      { id: "n1", status: "running" },
    ]) {
      expect(
        confirmed(
          wrap({ hook_event_name: "Stop", background_tasks: [task] }),
          650,
        ),
      ).toEqual({ kind: "turn-end", at: 650 });
    }
    // A subagent running ALONGSIDE one still parks — the excluded entry is
    // ignored, not the whole list.
    expect(
      confirmed(
        wrap({
          hook_event_name: "Stop",
          background_tasks: [
            { id: "s1", type: "shell", status: "running", command: "npm run dev" },
            { id: "a1", type: "subagent", status: "running" },
          ],
        }),
        655,
      ),
    ).toEqual({ kind: "parked", at: 655 });
    // The wake's own Stop — nothing left in flight — ends the turn for real.
    expect(
      confirmed(
        wrap({ hook_event_name: "Stop", background_tasks: [] }),
        700,
      ),
    ).toEqual({ kind: "turn-end", at: 700, liveAgentIds: [] });
  });

  it("ends the turn when the background list is absent or unreadable", () => {
    // Absent on an older build, and every shape that is not a list. Ending
    // the turn is the recoverable mistake — the next prompt opens a new one,
    // while a turn wrongly held open strands the pane on "Working".
    for (const background_tasks of [undefined, null, {}, "running", 3, true]) {
      expect(
        confirmed(
          wrap({ hook_event_name: "Stop", background_tasks }),
          800,
        ),
      ).toEqual({ kind: "turn-end", at: 800 });
    }
    // A scheduled wakeup rides the same payload but is NOT in-flight work:
    // a cron an hour out is a genuinely idle session.
    expect(
      confirmed(
        wrap({
          hook_event_name: "Stop",
          background_tasks: [],
          session_crons: [{ id: "c1", cron: "0 9 * * 1-5" }],
        }),
        800,
      ),
    ).toEqual({ kind: "turn-end", at: 800, liveAgentIds: [] });
  });

  it("brackets one helper's turn from the agent-loop hooks", () => {
    // Probe-verified on 2.1.220: the pair carries the SAME agent_id, and
    // that id is also the entry id in the Stop payload's task list. Both a
    // background subagent and a teammate run through this one agent loop,
    // which is why the bracket can answer what the task list cannot — a
    // teammate stays listed as "running" for as long as the team lives.
    expect(
      normalizeClaudeStatus(
        wrap({
          hook_event_name: "SubagentStart",
          agent_id: "af40aa53702b05b1b",
          agent_type: "general-purpose",
        }),
        400,
      ),
    ).toEqual({ kind: "agent-turn-start", at: 400, id: "af40aa53702b05b1b" });
    expect(
      normalizeClaudeStatus(
        wrap({
          hook_event_name: "SubagentStop",
          agent_id: "af40aa53702b05b1b",
          agent_type: "general-purpose",
        }),
        460,
      ),
    ).toEqual({ kind: "agent-turn-end", at: 460, id: "af40aa53702b05b1b" });
  });

  it("drops an unpairable start, and a nameless close clears instead", () => {
    // A start with no usable id would open a bracket nothing can close, and
    // an open bracket holds the turn open forever — the exact failure this
    // whole mechanism exists to avoid. Ending a turn early is repaired by
    // the next wake; a stuck "Working" is repaired by nothing.
    for (const agent_id of [undefined, "", 7, null]) {
      expect(
        normalizeClaudeStatus(
          wrap({ hook_event_name: "SubagentStart", agent_id }),
          400,
        ),
      ).toBeNull();
    }
    // The close still lands, as its OWN kind. An oversized payload is
    // reduced to its event name alone, so the id is the first thing to go —
    // and "I cannot name what closed" is a different fact from "this one
    // closed", not the same edge with a field left off.
    for (const agent_id of [undefined, "", 7, null]) {
      // STRICT: `toEqual` would accept an `id: undefined` own key, and the
      // distinction between an absent key and an undefined one survives a
      // structured-clone boundary even though it does not survive JSON.
      expect(
        normalizeClaudeStatus(
          wrap({ hook_event_name: "SubagentStop", agent_id }),
          460,
        ),
      ).toStrictEqual({ kind: "agent-turns-cleared", at: 460 });
    }
  });

  it("resolves a wait on any tool completion, a subagent's included", () => {
    // Filtering subagent edges on `agent_id` was tried and reverted: a wait
    // records nothing about WHO raised it, so dropping them also drops the
    // completion that actually answered it — and a synchronous Task blocks
    // the main thread from sending any, stranding an answered approval on
    // amber for the whole subagent run. Clearing early self-corrects; a
    // stuck amber does not.
    for (const event of [
      { hook_event_name: "PostToolUse", tool_name: "Edit" },
      {
        hook_event_name: "PostToolUse",
        tool_name: "Bash",
        agent_id: "acb5bea0d1b3101fd",
        agent_type: "general-purpose",
      },
      // A tool the user APPROVED and that then failed resolves the wait
      // just as well; claude routes those to their own event, and arming
      // only the happy path left the amber standing until the turn ended.
      { hook_event_name: "PostToolUseFailure", tool_name: "Bash" },
    ]) {
      expect(normalizeClaudeStatus(wrap(event), 500)).toEqual({
        kind: "resumed",
        at: 500,
      });
    }
  });

  it("fails a turn that died even with background work still running", () => {
    expect(
      normalizeClaudeStatus(
        wrap({
          hook_event_name: "StopFailure",
          error: "rate_limit",
          background_tasks: [{ id: "x", type: "subagent", status: "running" }],
        }),
        900,
      ),
    ).toEqual({ kind: "turn-failed", at: 900, error: "rate_limit" });
  });

  it("maps only the two waiting notification types", () => {
    expect(
      normalizeClaudeStatus(
        wrap({
          hook_event_name: "Notification",
          notification_type: "permission_prompt",
        }),
        400,
      ),
    ).toEqual({ kind: "waiting", at: 400, reason: "permission" });
    expect(
      normalizeClaudeStatus(
        wrap({
          hook_event_name: "Notification",
          notification_type: "agent_needs_input",
        }),
        400,
      ),
    ).toEqual({ kind: "waiting", at: 400, reason: "question" });
    // idle_prompt is not a turn state.
    expect(
      normalizeClaudeStatus(
        wrap({
          hook_event_name: "Notification",
          notification_type: "idle_prompt",
        }),
        400,
      ),
    ).toBeNull();
  });

  it("reads the carried record itself, rather than the host's word for it", () => {
    // The host no longer decides what a transcript line means. It carried
    // this record because THIS plugin's watch named it, comparing two keys
    // and copying three fields; the meaning is applied here.
    const record = {
      type: "user",
      interruptedMessageId: "msg_1",
      timestamp: "2026-08-01T10:00:00Z",
    };
    expect(
      normalizeClaudeStatus({ agent: "claude", kind: "store.record", record }, 500),
    ).toEqual({ kind: "interrupted", at: Date.parse("2026-08-01T10:00:00Z"), scope: "main" });

    // The record's OWN instant, never receipt: the tail polls, so receipt
    // runs up to an interval late, and a marker stamped honestly is one the
    // tracker can drop when it predates the turn it would end. An undatable
    // marker is therefore no marker at all — there is nothing to place it
    // against.
    expect(
      normalizeClaudeStatus(
        { agent: "claude", kind: "store.record", record: { ...record, timestamp: "" } },
        500,
      ),
    ).toBeNull();
    expect(
      normalizeClaudeStatus({ agent: "claude", kind: "store.record" }, 500),
    ).toBeNull();
  });

  it("drops untracked events and garbage", () => {
    expect(
      normalizeClaudeStatus(wrap({ hook_event_name: "SessionStart" }), 100),
    ).toBeNull();
    expect(normalizeClaudeStatus({ agent: "claude" }, 100)).toBeNull();
    expect(normalizeClaudeStatus("garbage", 100)).toBeNull();
    expect(normalizeClaudeStatus(null, 100)).toBeNull();
  });
});

describe("the Mod's status reports", () => {
  it("attributes the transcript equivalents to the main agent", () => {
    expect(normalizeClaudeStatus(wrap({ hook_event_name: MOD_INTERRUPT_EVENT }), 300))
      .toEqual({ kind: "interrupted", at: 300, scope: "main" });
    expect(normalizeClaudeStatus(wrap({ hook_event_name: MOD_PROMPT_ACCEPTED_EVENT }), 310))
      .toEqual({ kind: "turn-observed", at: 310 });
    for (const name of [MOD_INTERRUPT_EVENT, MOD_PROMPT_ACCEPTED_EVENT, MOD_COMPLETE_EVENT]) {
      expect(attributeClaudeEvent(wrap({ hook_event_name: name })))
        .toEqual({ event: name, actor: "main", status: true });
    }
  });
});

describe("attributeClaudeEvent", () => {
  it("reads a hook with the session's own fields and no agent_id as the main agent's", () => {
    expect(attributeClaudeEvent(wrap({ hook_event_name: "Stop", session_id: "s1" }))).toEqual({
      event: "Stop", actor: "main", status: true,
    });
  });

  it("reads agent_id as a subagent's — whose events still move the pane", () => {
    // A subagent's tool use clears an approval wait nobody can tag with its
    // raiser, and SubagentStart/Stop bracket its turn: the normalizer reads
    // those for what they are.
    expect(attributeClaudeEvent(wrap({ hook_event_name: "PostToolBatch", session_id: "s1", agent_id: "a1" })))
      .toEqual({ event: "PostToolBatch", actor: "child", status: true });
  });

  it("names nobody without a session id, or once the reporter reduced the payload", () => {
    expect(attributeClaudeEvent(wrap({ hook_event_name: "Stop" }))).toMatchObject({ actor: "unknown" });
    expect(attributeClaudeEvent({ agent: "claude", reduced: true, event: { hook_event_name: "Stop", session_id: "s1" } }))
      .toMatchObject({ actor: "unknown", status: true });
  });
});
