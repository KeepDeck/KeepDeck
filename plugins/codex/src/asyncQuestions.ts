/**
 * The questions codex asks with `request_user_input_async`: the tool answers
 * "accepted" at once and the turn runs on beside the open question, so
 * neither the rollout's call and output nor the terminal's status says that
 * the user is asked something. The hooks do (read from codex 0.179.0):
 *
 * - `PostToolUse` of the tool comes for an accepted call only, and carries
 *   its questions;
 * - an answer is a prompt of its own envelope, naming what it answers, and
 *   any other prompt drops every open question — both reach
 *   `UserPromptSubmit`, steered into a running turn or not;
 * - a turn's end drops them all.
 *
 * Skipping a question reaches no hook: it stays open here until the next
 * prompt or the turn's end.
 */
import { asNonEmptyString, isJsonRecord } from "@keepdeck/plugin-api";

type HookEvent = Readonly<Record<string, unknown>>;

const TOOL = "request_user_input_async";

export interface AsyncQuestions {
  /** The turn that runs, or ran last — unless no hook has named it. */
  readonly turn?: string;
  readonly ended: boolean;
  /** The open questions, each by the id codex gives it in an answer. */
  readonly open: ReadonlySet<string>;
}

const NOTHING_ASKED: AsyncQuestions = { ended: false, open: new Set() };

export function isAsyncQuestions(value: unknown): value is AsyncQuestions {
  return (
    isJsonRecord(value) &&
    (value.turn === undefined || typeof value.turn === "string") &&
    typeof value.ended === "boolean" &&
    value.open instanceof Set
  );
}

/**
 * Fold one hook of the main agent. Only a prompt and a model request say
 * which turn runs: a tool's hook can arrive after its turn was cut, and must
 * neither open a question nor retire those of the turn that followed.
 */
export function foldAsyncQuestions(
  current: AsyncQuestions | undefined,
  event: HookEvent,
): AsyncQuestions | undefined {
  const turn = asNonEmptyString(event.turn_id);
  switch (event.hook_event_name) {
    case "UserPromptSubmit": {
      if (!current || !runs(current, turn)) return { ...NOTHING_ASKED, turn };
      const answered = answeredQuestions(event.prompt);
      return withOpen(current, answered ? [...current.open].filter((id) => !answered.some(names(id))) : []);
    }
    case "PreModelRequest":
      // A background compaction asks in the name of the turn that began it,
      // and can outlive that turn.
      if (event.kind !== "sampling") return current;
      return turn === undefined || (current && runs(current, turn)) ? current : { ...NOTHING_ASKED, turn };
    case "PostToolUse": {
      const asked = askedQuestions(event);
      if (asked.length === 0) return current;
      const now = current ?? { ...NOTHING_ASKED, turn };
      if (now.ended || (now.turn !== undefined && now.turn !== turn)) return current;
      return withOpen(now, [...now.open, ...asked]);
    }
    default:
      return current;
  }
}

/** The turn ended, however it did: codex drops what it asked. */
export function endAsyncQuestions(current: AsyncQuestions | undefined): AsyncQuestions {
  return { turn: current?.turn, ended: true, open: NOTHING_ASKED.open };
}

/** Whether this prompt answers the running turn's questions — input of that
 * turn, not the start of another. An answer queued past its turn's end
 * starts one. */
export function answersRunningTurn(current: AsyncQuestions | undefined, event: HookEvent): boolean {
  return current !== undefined && runs(current, asNonEmptyString(event.turn_id)) &&
    answeredQuestions(event.prompt) !== null;
}

/** Whether a hook has named the turn that runs, so one will tell its end. */
export function namesRunningTurn(current: AsyncQuestions | undefined): boolean {
  return current?.turn !== undefined && !current.ended;
}

function runs(current: AsyncQuestions, turn: string | undefined): boolean {
  return !current.ended && turn !== undefined && current.turn === turn;
}

/** The same object when nothing moved, so an unrelated hook stays silent. */
function withOpen(current: AsyncQuestions, ids: readonly string[]): AsyncQuestions {
  const open = new Set(ids);
  return open.size === current.open.size && ids.every((id) => current.open.has(id)) ? current : { ...current, open };
}

/** codex's own id of a question: the tool, the call and the index in it. */
const questionId = (call: string, index: number) => JSON.stringify([TOOL, call, index]);

/** Whether an answer names question `id` — by that id or, as older desktop
 * apps do, by its whole call. */
const names = (id: string) => (answered: string) =>
  answered === id || id.startsWith(`${JSON.stringify([TOOL, answered]).slice(0, -1)},`);

function askedQuestions(event: HookEvent): string[] {
  const call = asNonEmptyString(event.tool_use_id);
  const input = event.tool_input;
  if (event.tool_name !== TOOL || !call || !isJsonRecord(input) || !Array.isArray(input.questions)) return [];
  return input.questions.map((_, index) => questionId(call, index));
}

const REPLY_START = "<send_user_message_question_reply>";
const REPLY_END = "</send_user_message_question_reply>";
const IDE_CONTEXT = "# Context from my IDE setup:\n";
const IDE_REQUEST = "\n## My request for Codex:\n";

/** The ids a prompt answers, or null when it is no answer. Read as codex's
 * TUI reads it: the whole prompt is one envelope, after the IDE's context if
 * there is any, holding one answer or a list. */
function answeredQuestions(prompt: unknown): string[] | null {
  if (typeof prompt !== "string") return null;
  let text = prompt.trim();
  if (text.startsWith(IDE_CONTEXT)) text = text.slice(text.lastIndexOf(IDE_REQUEST) + IDE_REQUEST.length).trim();
  if (!text.startsWith(REPLY_START) || !text.endsWith(REPLY_END)) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(text.slice(REPLY_START.length, -REPLY_END.length));
  } catch {
    return null;
  }
  const ids = (Array.isArray(parsed) ? parsed : [parsed])
    .map((answer) => (isJsonRecord(answer) ? asNonEmptyString(answer.questionItemId) : undefined));
  return ids.length > 0 && ids.every((id) => id !== undefined) ? ids : null;
}
