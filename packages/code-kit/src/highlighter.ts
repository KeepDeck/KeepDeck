/**
 * The main thread's side of highlighting: a client of the highlight worker
 * (worker.ts), which owns the one Shiki instance this bundle has. Nothing here
 * compiles or tokenizes — a grammar's cold compile is one uninterruptible task
 * of up to ~650 ms, and on the main thread that is a frozen UI however it is
 * scheduled. The main thread sends text and receives colored runs.
 *
 * One worker per bundle, spawned on first use. A realm without workers gets
 * no highlighting — the text renders plain, as for an unknown language.
 *
 * A worker that fails — it crashed, or it left a request unanswered past
 * `REPLY_DEADLINE_MS` (the engine runs with no per-line time limit, so a
 * pathological input could hold it forever and every request queued behind
 * it) — is dropped with everything waiting on it, and the next request
 * spawns a fresh one. After `MAX_FAILURES` failures in a row with no answer
 * between them, highlighting stays off for the session: a document that
 * kills every worker would otherwise respawn one per render.
 */
import HighlightWorker from "./worker?worker&inline";
import { isHighlightReply, type HighlightRequest } from "./protocol";
import type { LineTokens } from "./tokens";

/** How long a tokenize may go unanswered. Far past any real document under
 * limits.ts — a whole cold file compiles in well under a second. */
export const REPLY_DEADLINE_MS = 30_000;

/** Failed workers in a row before highlighting gives up for the session. */
export const MAX_FAILURES = 3;

interface Pending {
  request: HighlightRequest;
  resolve: (lines: LineTokens[] | null) => void;
  reject: (cause: Error) => void;
}

let worker: Worker | null = null;
const visible = new Set<Pending>();
const warming = new Set<Pending>();
let active: { job: Pending; deadline: ReturnType<typeof setTimeout> } | null = null;
let nextId = 0;
let failures = 0;

/** Only the running job is on the other side of the worker boundary. */
function dispatch(target: Worker): void {
  if (active || worker !== target) return;
  const queue = visible.size ? visible : warming;
  const job = queue.values().next().value;
  if (!job) return;
  queue.delete(job);
  const deadline = setTimeout(
    () => fail(target, `no answer in ${REPLY_DEADLINE_MS / 1000}s`),
    REPLY_DEADLINE_MS,
  );
  active = { job, deadline };
  try {
    target.postMessage(job.request);
  } catch (cause) {
    fail(target, String(cause));
  }
}

/** Drop `failed` and everything waiting on it. */
function fail(failed: Worker, reason: string): void {
  if (worker !== failed) return;
  worker = null;
  failures++;
  failed.terminate();
  const error = new Error(`highlight worker failed: ${reason}`);
  if (active) {
    clearTimeout(active.deadline);
    active.job.reject(error);
    active = null;
  }
  for (const job of visible) job.reject(error);
  visible.clear();
  for (const job of warming) job.reject(error);
  warming.clear();
}

/** The worker, spawned on first use — none in a realm without workers, or
 * once too many have failed. */
function getWorker(): Worker | null {
  if (typeof Worker === "undefined" || failures >= MAX_FAILURES) return null;
  if (worker) return worker;
  let spawned: Worker;
  try {
    spawned = new HighlightWorker();
  } catch {
    failures++;
    return null;
  }
  spawned.addEventListener("message", (event: MessageEvent<unknown>) => {
    const reply = event.data;
    if (worker !== spawned || !active || !isHighlightReply(reply)) return;
    const { job, deadline } = active;
    if (reply.id !== job.request.id) return;
    clearTimeout(deadline);
    active = null;
    if (job.request.kind === "tokenize") failures = 0;
    if ("error" in reply) job.reject(new Error(reply.error));
    else job.resolve(reply.lines);
    dispatch(spawned);
  });
  spawned.addEventListener("error", (event) => {
    event.preventDefault();
    fail(spawned, event.message);
  });
  worker = spawned;
  return spawned;
}

function enqueue(request: HighlightRequest) {
  const target = getWorker();
  const queue = request.kind === "tokenize" ? visible : warming;
  let cancelQueued = () => false;
  const result = new Promise<LineTokens[] | null>((resolve, reject) => {
    if (!target) {
      resolve(null);
      return;
    }
    const job = { request, resolve, reject };
    queue.add(job);
    cancelQueued = () => {
      if (!queue.delete(job)) return false;
      resolve(null);
      return true;
    };
    dispatch(target);
  });
  return { result, cancelQueued };
}

/** A successful cancellation invalidates the cache entry synchronously.
 * Running and completed jobs have already left the queue. */
export function scheduleHighlight(text: string, lang: string) {
  return enqueue({ kind: "tokenize", id: nextId++, text, lang });
}

/**
 * Tokenize `text` into per-line colored runs, aligned to `text.split("\n")`
 * (see tokens.ts for the alignment guarantees). `lang` may be a canonical id
 * (what `langFor` emits) or any grammar alias — "bash", "ts", "py" — which is
 * what a Markdown fence names. Return null for an unavailable language or
 * worker, or when aborted before dispatch. Running work can still complete.
 */
export function tokenizeLines(text: string, lang: string): Promise<LineTokens[] | null> {
  return scheduleHighlight(text, lang).result;
}

/** A foreground request waits for at most one running warm-up. */
export function warmLanguage(lang: string | null): void {
  if (active?.job.request.kind === "warm" && active.job.request.lang === lang) return;
  for (const job of warming) if (job.request.lang === lang) return;
  enqueue({ kind: "warm", id: nextId++, lang }).result.catch((cause: unknown) => {
    console.warn(`code-kit: warming ${lang ?? "the highlighter"} failed:`, cause);
  });
}
