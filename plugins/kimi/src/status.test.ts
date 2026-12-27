import { describe, expect, it } from "vitest";
import { admittedNormalizer } from "@keepdeck/plugin-api";
import {
  attributeKimiEvent,
  KIMI_MAIL_CHANNELS,
  kimiRoleContext,
  normalizeKimiStatus as normalize,
  renderKimiMail,
} from "./status";

const normalizeKimiStatus = (...args: Parameters<typeof normalize>) => {
  const result = normalize(...args);
  if (result?.kind !== "status-reduction") return result;
  expect(result.events.length).toBeLessThanOrEqual(1);
  return result.events[0] ?? null;
};

const wrap = (event: Record<string, unknown>) => ({ agent: "kimi", event });

describe("renderKimiMail", () => {
  const render = (hook_event_name: string) =>
    renderKimiMail({
      event: { hook_event_name },
      messages: [
        { id: "mail-3", kind: "task", body: "take the parser", from: "lead" },
      ],
      cliVersion: null,
    });

  it("appends to a prompt through the ONE key kimi reads", () => {
    // kimi's parser takes `message` and `hookSpecificOutput` and nothing
    // else — and it is a loose object, so the claude-shaped answer this
    // used to send validated fine and meant nothing. Not one message ever
    // reached kimi through this channel.
    expect(JSON.parse(render("UserPromptSubmit") ?? "null")).toEqual({
      message: expect.stringContaining("take the parser"),
    });
  });

  it("adds to a starting session's context, under the event's own name", () => {
    // kimi reads nothing else from this event: a root `message`, which a
    // prompt takes, is dropped here without a word.
    expect(JSON.parse(render("SessionStart") ?? "null")).toEqual({
      hookSpecificOutput: {
        hookEventName: "SessionStart",
        additionalContext: expect.stringContaining("take the parser"),
      },
    });
  });

  it("carries nothing on the events that carry nothing", () => {
    // Stop among them: it is not a mail channel (see KIMI_MAIL_CHANNELS).
    for (const name of ["Stop", "Interrupt", "PermissionRequest"]) {
      expect(render(name), name).toBeNull();
    }
  });
});

describe("the role on kimi's hooks", () => {
  const session_id = "session_1";
  const renderRole = (hook_event_name: string, cliVersion: string | null, body?: string) =>
    renderKimiMail({
      event: { hook_event_name, session_id },
      messages: body ? [{ id: "mail-3", kind: "task", body, from: "lead" }] : [],
      role: "<role>",
      cliVersion,
    });

  it("goes to the named main conversation, on the two events that reach its context", () => {
    for (const hook_event_name of ["SessionStart", "UserPromptSubmit"]) {
      expect(kimiRoleContext({ hook_event_name, session_id })).toEqual({ conversation: session_id, compacted: false });
      expect(kimiRoleContext({ hook_event_name })).toBeNull();
    }
    // Stop can be a subagent's; kimi drops what the others answer.
    for (const hook_event_name of ["Stop", "PostToolUse", "PostCompact", "SubagentStart"]) {
      expect(kimiRoleContext({ hook_event_name, session_id })).toBeNull();
    }
  });

  it("stands alone or before the mail, in the key each event reads", () => {
    expect(JSON.parse(renderRole("UserPromptSubmit", "2.11.0") ?? "null")).toEqual({ message: "<role>" });
    expect(JSON.parse(renderRole("SessionStart", "2.11.0") ?? "null").hookSpecificOutput.additionalContext).toBe("<role>");
    expect(JSON.parse(renderRole("UserPromptSubmit", "2.11.0", "take the parser") ?? "null").message)
      .toMatch(/^<role>\n<teammate-message>[^]*take the parser/);
  });

  it("is refused at a session start kimi would not read, and left for the prompt", () => {
    expect(renderRole("SessionStart", "2.8.1")).toBeNull();
    // Mail without a role is lost there just the same.
    expect(renderKimiMail({
      event: { hook_event_name: "SessionStart", session_id },
      messages: [{ id: "mail-3", kind: "team", body: "the brief", from: "KeepDeck" }],
      cliVersion: "2.8.1",
    })).toBeNull();
    expect(renderRole("SessionStart", null)).not.toBeNull();
    expect(renderRole("UserPromptSubmit", "2.8.1")).not.toBeNull();
  });
});

describe("normalizeKimiStatus", () => {
  it("maps the turn boundaries and both permission edges", () => {
    expect(
      normalizeKimiStatus(wrap({ hook_event_name: "UserPromptSubmit" }), 100),
    ).toEqual({ kind: "turn-start", at: 100 });
    expect(normalizeKimiStatus(wrap({ hook_event_name: "Stop" }), 200)).toBeNull();
    expect(
      normalizeKimiStatus(wrap({ hook_event_name: "PermissionRequest", agent_id: "main" }), 300),
    ).toEqual({ kind: "waiting", at: 300, reason: "permission" });
    expect(
      normalizeKimiStatus(wrap({ hook_event_name: "PermissionResult", agent_id: "main" }), 400),
    ).toEqual({ kind: "resumed", at: 400, reason: "permission" });
  });

  it.each(["Stop", "Interrupt", "StopFailure"])("does not attribute an ambiguous %s to the main agent", (hook_event_name) => {
    expect(normalizeKimiStatus(wrap({ hook_event_name, session_id: "shared", error_type: "rate_limit" }), 500)).toBeNull();
  });

  it.each(["PermissionRequest", "PermissionResult"])("ignores child and unidentifiable %s", (hook_event_name) => {
    // Through the admission the host runs: the attribution is what says the
    // report is not the main agent's.
    const admitted = admittedNormalizer({ normalize, attribute: attributeKimiEvent });
    for (const agent_id of [undefined, "agent-1"]) {
      expect(admitted(wrap({ hook_event_name, agent_id }), 500)).toBeNull();
    }
    expect(admitted(wrap({ hook_event_name, agent_id: "main" }), 500)).not.toBeNull();
  });

  it("reads a root session opened at the prompt as ready, through the admission the host runs", () => {
    // `--session` resume and `/sessions` say `resume`; `/new`, `/clear` and
    // a fresh launch's first message say `startup` (2.5.1, task-618).
    const admitted = admittedNormalizer({ normalize, attribute: attributeKimiEvent });
    const edgeOf = (payload: unknown) => {
      const result = admitted(payload, 100);
      return result?.kind === "status-reduction" ? (result.events[0] ?? null) : result;
    };
    for (const source of ["startup", "resume"]) {
      expect(edgeOf(wrap({ hook_event_name: "SessionStart", source, session_id: "s" })), source)
        .toEqual({ kind: "ready", at: 100 });
    }
    // A source kimi does not send today claims nothing.
    expect(edgeOf(wrap({ hook_event_name: "SessionStart", source: "compact" }))).toBeNull();
    // Cut down past the bridge's limit, it can no longer say whose it is.
    expect(edgeOf({ ...wrap({ hook_event_name: "SessionStart", source: "resume" }), reduced: true }))
      .toBeNull();
  });

  it("drops untracked events and garbage", () => {
    expect(
      normalizeKimiStatus(wrap({ hook_event_name: "SessionStart" }), 100),
    ).toBeNull();
    expect(
      normalizeKimiStatus(wrap({ hook_event_name: "Notification" }), 100),
    ).toBeNull();
    expect(normalizeKimiStatus({ agent: "kimi" }, 100)).toBeNull();
    expect(normalizeKimiStatus(undefined, 100)).toBeNull();
  });
});

describe("attributeKimiEvent", () => {
  it("reads UserPromptSubmit as the main agent's: it runs only for user prompts", () => {
    expect(attributeKimiEvent(wrap({ hook_event_name: "UserPromptSubmit" }))).toEqual({
      event: "UserPromptSubmit", actor: "main", status: true,
    });
  });

  it("names nobody for the hooks that carry no agent identity", () => {
    // Verified live on 2.2.0: Stop fires for a subagent's turn with no agent
    // field at all.
    for (const name of ["Stop", "Interrupt", "StopFailure"]) {
      expect(attributeKimiEvent(wrap({ hook_event_name: name }))).toEqual({
        event: name, actor: "unknown", status: false,
      });
    }
  });

  it("reads the permission pair by its agent_id", () => {
    expect(attributeKimiEvent(wrap({ hook_event_name: "PermissionRequest", agent_id: "main" })))
      .toMatchObject({ actor: "main", status: true });
    expect(attributeKimiEvent(wrap({ hook_event_name: "PermissionRequest", agent_id: "agent-1" })))
      .toMatchObject({ actor: "child", status: false });
  });

  it("names nobody once the reporter reduced the payload", () => {
    expect(attributeKimiEvent({ agent: "kimi", reduced: true, event: { hook_event_name: "UserPromptSubmit" } }))
      .toMatchObject({ actor: "unknown" });
  });
});

describe("KIMI_MAIL_CHANNELS", () => {
  it("is the manifest's own --ask events: a session start outside any turn, a prompt, none at turn end", () => {
    // Work handed to a session start would sit read in a context no turn
    // acts on: only standing context goes there.
    expect(KIMI_MAIL_CHANNELS).toEqual([
      { event: "SessionStart", atTurnEnd: false, outsideTurn: true },
      { event: "UserPromptSubmit", atTurnEnd: false, outsideTurn: false },
    ]);
  });
});

it("requires a preceding main wire prompt for a Kimi provider failure", () => {
  const wire = (type: string, time: number, state?: unknown, agentId = "main") => normalize({
    agent: "kimi", kind: "store.record",
    record: { type, time, agentId, reason: "failed", "error.name": "provider_error" },
  }, 500, { state });
  expect(wire("turn.ended", 200)).toMatchObject({ events: [] });
  const start = wire("turn.prompt", 100);
  if (start?.kind !== "status-reduction") throw new Error("Missing main prompt");
  expect(wire("turn.ended", 90, start.state)).toMatchObject({ events: [] });
  expect(wire("turn.ended", 200, start.state, "child")).toMatchObject({ events: [] });
  expect(wire("turn.ended", 200, start.state)).toMatchObject({
    events: [{ kind: "turn-failed", error: "provider_error" }],
  });
});
