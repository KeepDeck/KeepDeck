/**
 * The frames the stage lays its teams in, as the page holds them: the data
 * owner of the arrangement's answers.
 *
 * A frame is the arrangement's answer to an ask (`stage/frameKey.ts`) — a
 * team, its members, the view they are shown in — and is held by the ask's
 * key, with the `rev` of the machine's state it was laid on. The stage
 * reads it synchronously: a frame is in before the deck it is for is shown.
 *
 * - Once the machine took this page's deck (the feed's gate), the frames
 *   of every workspace on the stage are filled in one call of the door —
 *   and again on each deck change or snapshot, for whatever the deck shows
 *   that is not in yet: a deck written past the writers (a hydrate) is
 *   filled before it is shown, and a fill that failed is asked again.
 *   Switching the workspace on screen is therefore a synchronous read.
 * - A writer of the deck prepares the deck it is about to write: the frames
 *   of every workspace on the stage in it, in one call for those not in
 *   yet, before the write.
 * - An answer is laid in by the keys of its own asks. A key nobody waits
 *   for any more is not laid in, and neither is a frame of a state older
 *   than the one held: a late answer never lays over a newer one.
 */
import type { DeckState, Workspace, WorkspaceView } from "../domain/deck";
import type { arrangementFrame, FrameFault } from "../ipc/arrangement";
import type { Framed } from "../ipc/generated/arrangement/Framed";
import { log } from "../ipc/log";
import { askOf, frameKey, stageAsks, type StageAsk, type StageFrame } from "../presentation/stage/frameKey";
import type { ArrangementFeed } from "./arrangementFeed";
import type { DeckWatch } from "./deckStore";

/** Log that `what` was not done because the frames failed, with the
 *  door's code — one line, the same for every asker of the frames. */
export function logFrameFault(what: string, fault: FrameFault): void {
  log.warn("web:stage", `${what}, the frames failed: ${JSON.stringify(fault)}`);
}

/** Whether the frames of a deck are in: every one, or the door's fault. */
export type Prepared = { kind: "ready" } | { kind: "failed"; fault: FrameFault };

export interface StageFrames {
  /** Fill the frames of the deck on the stage, once the machine took this
   *  page's deck, and keep filling what a change of it lacks. */
  start(): void;
  /** Bring in the frames of `next`, a deck about to be written: ready at
   *  once when every one is in, else after one call for those that are not
   *  — or the fault of the door. */
  prepare(next: DeckState): Promise<Prepared>;
  /** The frame `ws`'s stage shows in `view`, if it is in; null at the cards
   *  level too. */
  of(ws: Workspace, view: WorkspaceView | undefined): StageFrame | null;
  /** Whether the frame of every workspace on the stage is in. */
  filled(): boolean;
  /** Be told of each change of the frames held. */
  subscribe(listener: () => void): () => void;
  dispose(): void;
}

export interface StageFramesDeps {
  /** The deck the stage shows. */
  deck: DeckWatch;
  /** The arrangement's frame door. */
  door: typeof arrangementFrame;
  /** The gate — the machine took what this page sent it, its deck on — and
   *  its snapshots. */
  feed: Pick<ArrangementFeed, "taken" | "subscribe">;
}

/** A frame held, with the `rev` of the machine's state it was laid on. */
interface Held {
  rev: number;
  shown: StageFrame;
}

/** What a call of the door settles to once its answer is laid in: the
 *  door's fault, or null. */
type Call = Promise<FrameFault | null>;

/** The asks of `asks` whose frame `cache` lacks, each key once. */
function absentFrom(cache: ReadonlyMap<string, Held>, asks: readonly StageAsk[]): StageAsk[] {
  const absent = new Map<string, StageAsk>();
  for (const ask of asks) if (!cache.has(ask.key)) absent.set(ask.key, ask);
  return [...absent.values()];
}

export function createStageFrames({ deck, door, feed }: StageFramesDeps): StageFrames {
  const cache = new Map<string, Held>();
  /** The call asking each key now: a key one call asks no other asks. */
  const asking = new Map<string, Call>();
  /** The keys waited for: those of the deck shown and of the deck being
   *  prepared, as of the last prepare, and every one asked since. A key
   *  that is not — it left with the deck that had it — is not laid in, nor
   *  held, nor waited for on its call any more. */
  let kept = new Set<string>();
  const listeners = new Set<() => void>();
  /** Whether the machine took this page's deck. */
  let open = false;
  let started = false;
  let disposed = false;
  let stops: (() => void)[] = [];

  const notify = () => {
    if (disposed) return;
    for (const listener of [...listeners]) listener();
  };

  /** Lay in `framed` — the answer to `asks`, a frame per ask in their
   *  order — by their keys: a key no longer waited for is passed over, and
   *  so is a frame of an older state than the one held. */
  const lay = (asks: readonly StageAsk[], framed: Framed) => {
    let changed = false;
    asks.forEach(({ key, ask }, at) => {
      const frame = framed.frames[at];
      if (frame === undefined || !kept.has(key)) return;
      const held = cache.get(key);
      if (held !== undefined && held.rev > framed.rev) return;
      cache.set(key, { rev: framed.rev, shown: { ask, frame } });
      changed = true;
    });
    if (changed) notify();
  };

  /** One call of the door for `asks`, whose keys no call asks now. */
  const ask = (asks: readonly StageAsk[]): Call => {
    for (const { key } of asks) kept.add(key);
    const call: Call = door(asks.map(({ ask: one }) => one)).then((answer) => {
      for (const { key } of asks) if (asking.get(key) === call) asking.delete(key);
      if (answer.kind === "fault") return answer.fault;
      lay(asks, answer.framed);
      return null;
    });
    for (const { key } of asks) asking.set(key, call);
    return call;
  };

  /** Every frame of `asks` in: those a call asks now are waited for on it,
   *  the rest asked in one call. Null once all are in, or the fault of a
   *  call waited for. A key that left while its call was out is asked
   *  again, should it still be lacking. */
  const bring = async (asks: readonly StageAsk[]): Promise<FrameFault | null> => {
    for (;;) {
      const absent = absentFrom(cache, asks);
      if (absent.length === 0) return null;
      const calls = new Set<Call>();
      for (const { key } of absent) {
        const call = asking.get(key);
        if (call !== undefined) calls.add(call);
      }
      const fresh = absent.filter(({ key }) => !asking.has(key));
      if (fresh.length > 0) calls.add(ask(fresh));
      for (const fault of await Promise.all(calls)) if (fault !== null) return fault;
    }
  };

  /** The frames the deck shown lacks and no call asks, in one call — once
   *  the gate is open. A fault is logged; the next deck change or snapshot
   *  asks again. */
  const fill = () => {
    if (!open || disposed) return;
    const fresh = absentFrom(cache, stageAsks(deck.getSnapshot())).filter(({ key }) => !asking.has(key));
    if (fresh.length === 0) return;
    void ask(fresh).then((fault) => {
      if (fault !== null) logFrameFault("the stage's frames were not filled", fault);
    });
  };

  /** Hold only the frames of `keep`, and wait for nothing else. */
  const prune = (keep: Set<string>) => {
    kept = keep;
    let changed = false;
    for (const key of [...cache.keys()]) {
      if (keep.has(key)) continue;
      cache.delete(key);
      changed = true;
    }
    for (const key of [...asking.keys()]) if (!keep.has(key)) asking.delete(key);
    if (changed) notify();
  };

  return {
    start() {
      if (started || disposed) return;
      started = true;
      stops = [deck.subscribe(fill), feed.subscribe(fill)];
      void feed.taken().then(() => {
        open = true;
        fill();
      });
    },
    async prepare(next) {
      const asks = stageAsks(next);
      prune(new Set([...stageAsks(deck.getSnapshot()), ...asks].map(({ key }) => key)));
      if (absentFrom(cache, asks).length === 0) return { kind: "ready" };
      await feed.taken();
      const fault = await bring(asks);
      return fault === null ? { kind: "ready" } : { kind: "failed", fault };
    },
    of(ws, view) {
      const ask = askOf(ws, view);
      return ask === null ? null : (cache.get(frameKey(ask))?.shown ?? null);
    },
    filled: () => stageAsks(deck.getSnapshot()).every(({ key }) => cache.has(key)),
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    dispose() {
      disposed = true;
      for (const stop of stops) stop();
      stops = [];
      listeners.clear();
    },
  };
}
