import { beforeEach, expect, it } from "vitest";
import type { ProgramStatus } from "@keepdeck/plugin-api";
import { watchMatches, watchProject } from "@keepdeck/plugin-api/testing";
import { attributeCodexEvent, normalizeCodexProgram, normalizeCodexStatus } from "../plugins/codex/src/status";
import { codexRecords } from "../plugins/codex/src/tail";
import { createAgentStatusTracker } from "../src/app/agentStatusTracker";

/** Codex's `request_user_input_async`: the turn runs on beside the question,
 * and the pane still says it needs its user — until the question is closed.
 * Payload shapes are codex 0.179.0's own hook inputs. */

const TOOL = "request_user_input_async";
const id = (call: string, index = 0) => JSON.stringify([TOOL, call, index]);
const envelope = (...ids: string[]) =>
  `<send_user_message_question_reply>\n${JSON.stringify(ids.map((questionItemId) => ({
    questionItemId, question: "Which one?", answer: "This one",
  })))}\n</send_user_message_question_reply>`;

/** What the terminal says of its root program, as the deck hands it over. */
class Program {
  readonly agent = "codex";
  constructor(readonly record: ProgramStatus) {}
}

let clock = 0;
let deck: ReturnType<typeof setup>;
beforeEach(() => {
  clock = 100;
  deck = setup();
});

function setup() {
  const tracker = createAgentStatusTracker();
  tracker.registerNormalizer("codex", (payload, at, context) => payload instanceof Program
    ? normalizeCodexProgram(payload.record, at, context?.state)
    : normalizeCodexStatus(payload, at, context));
  const waits: string[] = [];
  const activity = () => tracker.getSnapshot().panes.get("pane");
  tracker.subscribe(() => {
    const now = activity();
    waits.push(now?.state === "waiting" ? now.reason : now?.state ?? "none");
  });
  const hook = (name: string, turn: string | undefined, fields: Record<string, unknown> = {}) =>
    tracker.report("pane", { agent: "codex", event: { hook_event_name: name, turn_id: turn, ...fields } }, clock += 10);
  return {
    tracker,
    /** Every state the pane has shown, in order. */
    shown: waits,
    state: () => {
      const now = activity();
      return now?.state === "waiting" ? now.reason : now?.state;
    },
    hook,
    program: (state: string, reason: string | null = null) =>
      tracker.report("pane", new Program({ app: "codex", id: null, progress: null, state, reason }), clock += 10),
    prompt: (turn: string | undefined, prompt?: unknown) => hook("UserPromptSubmit", turn, { prompt }),
    ask: (turn: string, call: string, questions = 1) => hook("PostToolUse", turn, {
      tool_name: TOOL, tool_use_id: call, tool_response: { accepted: true },
      tool_input: { questions: Array.from({ length: questions }, () => ({ title: "Which one?" })) },
    }),
    tool: (turn: string) => hook("PostToolUse", turn, { tool_name: "Bash", tool_use_id: "bash", tool_input: { command: "ls" } }),
    record: (row: Record<string, unknown>) => {
      const full = { timestamp: new Date(clock += 10).toISOString(), ...row };
      const watch = codexRecords.watches.find((candidate) => watchMatches(candidate, full));
      if (watch) tracker.report("pane", { agent: "codex", kind: "store.record", record: watchProject(watch, full) }, clock);
    },
  };
}

it("needs its user while a question is open, and works on once it is answered", () => {
  deck.prompt("t1", "build it");
  deck.ask("t1", "one");
  expect(deck.state()).toBe("question");
  // The turn runs on: its tools, the call's own output in the rollout and
  // the user's typing answer nothing.
  deck.record({ type: "response_item", payload: { type: "function_call_output", call_id: "one", output: "{\"accepted\":true}" } });
  deck.tool("t1");
  deck.hook("PreModelRequest", "t1", { kind: "sampling" });
  deck.tracker.answered("pane", clock += 10);
  expect(deck.state()).toBe("question");
  deck.prompt("t1", envelope(id("one")));
  expect(deck.state()).toBe("working");
  // One wait, announced once.
  expect(deck.shown).toEqual(["working", "question", "working"]);
});

it("closes each question by its own answer", () => {
  deck.prompt("t1", "build it");
  deck.ask("t1", "one", 2);
  deck.ask("t1", "two");
  deck.prompt("t1", envelope(id("one", 1)));
  deck.prompt("t1", envelope(id("unknown")));
  expect(deck.state()).toBe("question");
  deck.prompt("t1", envelope(id("one", 0), id("two")));
  expect(deck.shown).toEqual(["working", "question", "working"]);
});

it("takes an older desktop's answer, which names the whole call, and one behind the IDE's context", () => {
  deck.prompt("t1", "build it");
  deck.ask("t1", "one", 2);
  deck.ask("t1", "one-more");
  deck.prompt("t1", envelope("one"));
  expect(deck.state()).toBe("question");
  deck.prompt("t1", `# Context from my IDE setup:\nfile.ts\n## My request for Codex:\n${envelope(id("one-more"))}`);
  expect(deck.state()).toBe("working");
});

it.each([
  ["an ordinary message", "never mind, go on"],
  ["a message that only quotes an answer", `see ${envelope(id("one"))}`],
  ["an unreadable envelope", "<send_user_message_question_reply>{</send_user_message_question_reply>"],
  ["a prompt too large to be carried", undefined],
])("%s drops every open question, as in codex", (_, prompt) => {
  deck.prompt("t1", "build it");
  deck.ask("t1", "one", 2);
  deck.prompt("t1", prompt);
  expect(deck.state()).toBe("working");
});

it.each([
  ["Stop", "done"],
  ["Interrupt", "done"],
])("%s ends the wait, and the cut turn's late hook asks nothing", (ending, state) => {
  deck.prompt("t1", "build it");
  deck.ask("t1", "one");
  deck.hook(ending, "t1");
  expect(deck.state()).toBe(state);
  deck.ask("t1", "late");
  expect(deck.state()).toBe(state);
  deck.prompt("t2", "again");
  deck.ask("t1", "later");
  expect(deck.state()).toBe("working");
  // Nor does it take away what the new turn asks.
  deck.ask("t2", "two");
  deck.tool("t1");
  expect(deck.state()).toBe("question");
});

it("a compaction left running by the last turn does not take the new turn's question away", () => {
  deck.prompt("t1", "build it");
  deck.hook("Interrupt", "t1");
  deck.prompt("t2", "again");
  deck.ask("t2", "one");
  deck.hook("PreModelRequest", "t1", { kind: "background_compaction" });
  expect(deck.state()).toBe("question");
});

it("an answer sent after its turn ended starts a turn", () => {
  deck.prompt("t1", "build it");
  deck.ask("t1", "one");
  deck.hook("Stop", "t1");
  deck.prompt("t2", envelope(id("one")));
  expect(deck.state()).toBe("working");
});

it("a turn mail continues keeps its question", () => {
  deck.prompt("t1", "build it");
  deck.ask("t1", "one");
  const stop = deck.tracker.prepare("pane", { agent: "codex", event: { hook_event_name: "Stop", turn_id: "t1" } }, clock += 10);
  stop.finish(JSON.stringify({ decision: "block", reason: "mail" }));
  // The same wait, not a new one to announce.
  expect(deck.shown).toEqual(["working", "question"]);
});

it("announces a question once, though the terminal reports one of its own over it", () => {
  deck.program("working");
  deck.prompt("t1", "plan it");
  deck.ask("t1", "one");
  deck.program("blocked", "question");
  deck.program("working");
  expect(deck.shown).toEqual(["working", "question"]);
  deck.prompt("t1", envelope(id("one")));
  expect(deck.state()).toBe("working");
});

it("shows an approval over the question, and the question again however the approval ends", () => {
  deck.prompt("t1", "build it");
  deck.ask("t1", "one");
  deck.hook("PermissionRequest", "t1");
  deck.tool("t1");
  expect(deck.shown).toEqual(["working", "question", "permission", "question"]);
  // By the user's key, which only the deck sees: the next hook puts it right.
  deck.hook("PermissionRequest", "t1");
  deck.tracker.answered("pane", clock += 10);
  expect(deck.state()).toBe("working");
  deck.tool("t1");
  expect(deck.state()).toBe("question");
});

it("keeps a blocking Plan question apart from the ones beside it", () => {
  deck.prompt("t1", "plan it");
  deck.record({ type: "turn_context", payload: { collaboration_mode: { mode: "plan" } } });
  deck.ask("t1", "beside");
  deck.record({ type: "response_item", payload: { type: "function_call", name: "request_user_input", call_id: "blocking" } });
  deck.prompt("t1", envelope(id("beside")));
  expect(deck.state()).toBe("question");
  deck.record({ type: "response_item", payload: { type: "function_call_output", call_id: "blocking" } });
  expect(deck.state()).toBe("working");
});

it("a subagent's hooks are not the pane's", () => {
  const child = { agent: "codex", event: { hook_event_name: "PostToolUse", tool_name: TOOL, agent_id: "child" } };
  expect(attributeCodexEvent(child)?.status).toBe(false);
});

it("without a readable call or questions, asks nothing", () => {
  deck.prompt("t1", "build it");
  deck.hook("PostToolUse", "t1", { tool_name: TOOL, tool_input: { questions: [{}] } });
  deck.hook("PostToolUse", "t1", { tool_name: TOOL, tool_use_id: "one", tool_input: "questions" });
  deck.hook("PostToolUse", "t1", { tool_name: TOOL, tool_use_id: "one" });
  expect(deck.state()).toBe("working");
});

it("keeps the terminal's prompt over the question, and brings the question back when it is gone", () => {
  deck.program("working");
  deck.prompt("t1", "build it");
  deck.ask("t1", "one");
  expect(deck.state()).toBe("question");
  deck.program("blocked", "permission");
  // Part of the answers comes in while the prompt stands.
  deck.ask("t1", "two");
  deck.program("blocked", "permission");
  deck.prompt("t1", envelope(id("two")));
  expect(deck.state()).toBe("permission");
  deck.program("working");
  expect(deck.state()).toBe("question");
  // All of them do: the prompt's end leaves nothing to ask.
  deck.program("blocked", "permission");
  deck.prompt("t1", envelope(id("one")));
  expect(deck.state()).toBe("permission");
  deck.program("working");
  expect(deck.state()).toBe("working");
});

it("a goal's next turn retires the last one's question, though the terminal says working throughout", () => {
  deck.program("working");
  deck.prompt("t1", "build it");
  deck.ask("t1", "one");
  deck.hook("Stop", "t1");
  expect(deck.state()).toBe("question");
  deck.hook("PreModelRequest", "t2", { kind: "sampling" });
  expect(deck.state()).toBe("working");
});

it.each(["done", "idle"])("the terminal's %s ends the wait", (word) => {
  deck.program("working");
  deck.prompt("t1", "build it");
  deck.ask("t1", "one");
  deck.program(word);
  expect(deck.state()).toBe("done");
});
