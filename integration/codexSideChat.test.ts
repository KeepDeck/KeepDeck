import { expect, it } from "vitest";
import type { ProgramStatus } from "@keepdeck/plugin-api";
import { attributeCodexEvent, normalizeCodexProgram, normalizeCodexStatus } from "../plugins/codex/src/status";
import { createAgentStatusTracker } from "../src/app/agentStatusTracker";

/** Codex's `/side`: the terminal describes the chat on screen, so while the
 * main turn runs its "idle" and "done" can be a side chat's. The shared
 * server and the main chat's own hooks say what became of the main turn. */

class Program {
  readonly agent = "codex";
  constructor(readonly record: ProgramStatus) {}
}

const ASK = {
  tool_name: "request_user_input_async", tool_use_id: "one", tool_input: { questions: [{ title: "Which one?" }] },
};

type Step =
  /** The terminal's root record. */
  | "working" | "idle" | "done" | "error" | "clear" | "approval"
  /** What the shared server says of the main chat. */
  | "active" | "inactive" | "unknown"
  /** The same with a goal under way: in a turn, and between two. */
  | "goal" | "goal between"
  /** It met an error, which need not have ended the turn. */
  | "system error"
  /** The main chat's hooks and rollout. */
  | "prompt" | "sampling" | "Stop" | "Interrupt" | "ask" | "aborted" | "failed" | "next sampling" | "mail";

/** Every state the pane shows over `steps`, in order. */
function shown(steps: readonly Step[], conversation: string | null | undefined = "main"): string[] {
  const tracker = createAgentStatusTracker();
  tracker.registerNormalizer("codex", (payload, at, context) => payload instanceof Program
    ? normalizeCodexProgram(payload.record, at, context?.state)
    : normalizeCodexStatus(payload, at, context));
  const states: string[] = [];
  tracker.subscribe(() => {
    const now = tracker.getSnapshot().panes.get("pane");
    states.push(now?.state === "waiting" ? now.reason : now?.state === "done" && now.interrupted ? "interrupted" : now?.state ?? "none");
  });
  let at = Date.parse("2026-12-29T10:00:00Z");
  const send = (payload: unknown, reply?: string) => tracker.prepare("pane", payload, at, conversation).finish(reply);
  let turn = "t1";
  const hook = (hook_event_name: string, fields: object = {}, reply?: string) =>
    send({ agent: "codex", event: { hook_event_name, session_id: "main", turn_id: turn, ...fields } }, reply);
  const record = (fields: object) => send({
    agent: "codex", kind: "store.record",
    record: { timestamp: new Date(at).toISOString(), type: "event_msg", "payload.turn_id": turn, ...fields },
  });
  const server = (active: boolean | null, more: object = {}) =>
    send({ agent: "codex", kind: "service.status", session: "main", active, attention: null, ...more });
  for (const step of steps) {
    at += 10;
    switch (step) {
      case "active": server(true); break;
      case "inactive": server(false); break;
      case "unknown": server(null); break;
      case "goal": server(true, { goalActive: true }); break;
      case "goal between": server(false, { goalActive: true }); break;
      case "system error": server(false, { systemError: true }); break;
      case "prompt": hook("UserPromptSubmit", { prompt: "build it" }); break;
      case "sampling": hook("PreModelRequest", { kind: "sampling" }); break;
      case "next sampling": turn = "t2"; hook("PreModelRequest", { kind: "sampling" }); break;
      case "ask": hook("PostToolUse", ASK); break;
      case "Stop": case "Interrupt": hook(step); break;
      case "mail": hook("Stop", {}, JSON.stringify({ decision: "block", reason: "mail" })); break;
      case "aborted": record({ "payload.type": "turn_aborted" }); break;
      case "failed": record({ "payload.type": "task_complete", "payload.error": { codex_error_info: "usage_limit_exceeded" } }); break;
      default:
        send(new Program({
          app: step === "clear" ? null : "codex", id: null, progress: null,
          state: step === "approval" ? "blocked" : step, reason: step === "approval" ? "permission" : null,
        }));
    }
  }
  return states;
}

it.each<[string, Step[], string[]]>([
  ["an empty side chat, there and back", ["working", "prompt", "active", "idle", "working"], ["working"]],
  ["a side chat that answers", ["working", "prompt", "active", "idle", "working", "done", "working"], ["working"]],
  ["a side chat that fails", ["working", "prompt", "active", "idle", "working", "error", "idle", "working"], ["working"]],
  ["a question beside the turn", ["working", "prompt", "active", "ask", "idle", "working", "done", "working"], ["working", "question"]],
  ["the same without a server, by the hooks alone", ["working", "ask", "idle", "working"], ["working", "question"]],
  ["an approval left for a side chat, and shown again", ["working", "prompt", "active", "approval", "idle", "approval", "working"],
    ["working", "permission", "working", "permission", "working"]],
])("keeps the main turn through %s", (_, steps, states) => {
  expect(shown(steps)).toEqual(states);
});

it.each<[string, Step[], string[]]>([
  // The main chat on screen: the server usually speaks before the terminal.
  ["done, the server late", ["working", "prompt", "active", "Stop", "done", "inactive"], ["working", "done"]],
  ["done and seen at once", ["working", "prompt", "active", "Stop", "idle", "inactive"], ["working", "done"]],
  // Codex runs no Stop for a prompt that a hook of the user's refused.
  ["refused, the server late, after a turn left for a side chat",
    ["working", "prompt", "active", "idle", "Stop", "inactive", "prompt", "working", "active", "done", "idle", "inactive"],
    ["working", "done", "working", "done"]],
  ["Esc whose hook never comes", ["working", "prompt", "active", "inactive", "idle"], ["working", "interrupted"]],
  ["Esc, the hook last", ["working", "prompt", "active", "idle", "inactive", "Interrupt"], ["working", "interrupted"]],
  ["Esc known only from the rollout", ["working", "prompt", "idle", "aborted"], ["working", "interrupted"]],
  ["failed, the server late", ["working", "prompt", "active", "error", "inactive", "failed"], ["working", "failed", "failed"]],
  // Behind a side chat.
  ["done behind an idle side chat", ["working", "prompt", "active", "idle", "Stop", "inactive", "done"], ["working", "done"]],
  ["done behind a working one", ["working", "prompt", "active", "idle", "working", "Stop", "inactive", "done"], ["working", "done"]],
  ["done behind one the user cuts", ["working", "prompt", "active", "idle", "working", "Stop", "inactive", "idle"], ["working", "done"]],
  ["failed behind one", ["working", "prompt", "active", "idle", "inactive", "failed"], ["working", "failed"]],
  ["failed behind one that answered", ["working", "prompt", "active", "idle", "sampling", "working", "done", "inactive", "failed"],
    ["working", "failed"]],
  // A side chat opened with a message: its first word is its answer's.
  ["done behind one that failed at once", ["working", "prompt", "active", "error", "Stop", "inactive"], ["working", "done"]],
  ["failed behind one that answered at once", ["working", "prompt", "active", "done", "system error", "failed", "error"],
    ["working", "failed"]],
  // A turn no hook speaks of, such as the user's own shell command.
  ["done behind one, with no hook to say so", ["working", "active", "idle", "inactive"], ["working", "done"]],
  ["failed, with no hook to say so", ["working", "active", "error", "system error"], ["working", "failed"]],
  ["Esc, with neither hooks nor a server", ["working", "idle"], ["working", "interrupted"]],
])("ends the main turn once: %s", (_, steps, states) => {
  expect(shown(steps)).toEqual(states);
});

it("keeps a goal working between its turns, and a turn that mail continues", () => {
  const goal: Step[] = ["working", "prompt", "active", "Stop", "inactive", "next sampling", "active", "idle", "working"];
  const mail: Step[] = ["working", "prompt", "active", "mail", "idle", "working"];
  for (const steps of [goal, mail]) {
    expect(shown(steps)).toEqual(["working"]);
    // Neither Stop was the end, so Esc is not taken for one that was.
    expect(shown([...steps, "inactive", "idle"])).toEqual(["working", "interrupted"]);
  }
});

it.each<[string, Step[], string[]]>([
  ["complete", ["active", "Stop", "inactive"], ["working", "done"]],
  ["stopped by its budget after the turn", ["Stop", "goal between", "inactive"], ["working", "done"]],
  ["cut by Esc", ["active", "Interrupt", "inactive"], ["working", "interrupted"]],
  ["failed", ["working", "done", "inactive", "failed"], ["working", "failed"]],
])("keeps a goal working behind a side chat until it is %s", (_, ending, states) => {
  const behind: Step[] = ["working", "prompt", "goal", "idle", "Stop", "goal between", "goal", "next sampling"];
  expect(shown(behind)).toEqual(["working"]);
  // A side chat opened between two of its turns.
  expect(shown(["working", "prompt", "goal", "Stop", "goal between", "idle", "working", "done"])).toEqual(["working"]);
  expect(shown([...behind, ...ending])).toEqual(states);
});

it("is ready for its user when a chat with a goal opens at rest", () => {
  expect(shown(["goal between", "idle"])).toEqual(["ready"]);
});

it("keeps a turn that got over an error through an empty side chat", () => {
  expect(shown(["working", "prompt", "active", "system error", "idle", "working"])).toEqual(["working"]);
});

it("forgets what the server said once it no longer knows", () => {
  expect(shown(["working", "active", "unknown", "done"])).toEqual(["working", "done"]);
});

it("takes the server's word for the pane's own conversation only", () => {
  const report = { agent: "codex", kind: "service.status", session: "main", active: true, attention: "permission" };
  expect(attributeCodexEvent(report)).toEqual({ event: null, actor: "main", status: true });
  expect(attributeCodexEvent({ ...report, session: "" })).toBeNull();
  expect(attributeCodexEvent({ ...report, active: "yes" })).toBeNull();
  expect(normalizeCodexStatus(report, 100, { conversation: "other" })).toBeNull();
  // An approval behind a side chat is not what the pane has on screen.
  expect(normalizeCodexStatus(report, 100, { conversation: "main" })).toMatchObject({ events: [] });
});
