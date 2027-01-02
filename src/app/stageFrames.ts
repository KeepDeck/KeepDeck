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
 *   of every project on the stage are filled in one call of the door —
 *   and again on each deck change or snapshot, for whatever the deck shows
 *   that is not in yet: a deck written past the writers (a hydrate) is
 *   filled before it is shown, and a fill that failed is asked again.
 *   Switching the project on screen is therefore a synchronous read.
 * - A writer of the deck prepares the deck it is about to write: the frames
 *   of every project on the stage in it, in one call for those not in
 *   yet, before the write. A write that asks no frame the deck shown does
 *   not ask — no key of its own, no team renewed — leaves the stage as it
 *   was, and waits for none: what the deck shown lacks, the fill brings.
 * - An answer is laid in by the keys of its own asks. A key nobody waits
 *   for any more is not laid in, and neither is a frame of a state older
 *   than the one held: a late answer never lays over a newer one.
 * - A frame does not outlive the shape it was laid in. A writer that
 *   changed a team's shape at the machine's state `rev` renews the team
 *   (Renew): its frames of an older state are stale from then on. A stale
 *   frame is still shown until a newer one is laid by the same key — the
 *   stage never shows a hole — but it is not in for a prepare, nor for a
 *   fill: both ask it again, and again while an answer comes below.
 */
import type { DeckState, Project, ProjectView } from "../domain/deck";
import type { arrangementFrame, FrameFault } from "../ipc/arrangement";
import type { Framed } from "../ipc/generated/arrangement/Framed";
import { log } from "../ipc/log";
import { askOf, frameKey, stageAsks, type StageAsk, type StageFrame } from "../presentation/stage/frameKey";
import type { ArrangementFeed } from "./arrangementFeed";
import type { DeckWatch } from "./deckStore";
import { stageReply } from "./stageReply";

/** Log that `what` was not done because the frames failed, with the
 *  door's code — one line, the same for every asker of the frames. */
export function logFrameFault(what: string, fault: FrameFault): void {
  log.warn("web:stage", `${what}, the frames failed: ${JSON.stringify(fault)}`);
}

/** Whether a deck may be written as its frames stand: every frame it adds
 *  in, or the door's fault. */
export type Prepared = { kind: "ready" } | { kind: "failed"; fault: FrameFault };

/** A team whose shape changed at the machine's state `rev`: a frame of it
 *  laid on an older state is stale. */
export interface Renew {
  team: string;
  rev: number;
}

export interface StageFrames {
  /** Fill the frames of the deck on the stage, once the machine took this
   *  page's deck, and keep filling what a change of it lacks. */
  start(): void;
  /** Bring in the frames of `next`, a deck about to be written: ready at
   *  once when every one is in, or when every one that is not is the deck
   *  shown's as well, else after one call for those that are not — or the
   *  fault of the door. With `renew`, the team's frames of a state
   *  older than its `rev` are stale from now on, and are not in until one
   *  of that state or a newer one is laid. */
  prepare(next: DeckState, renew?: Renew): Promise<Prepared>;
  /** The frame `project`'s stage shows in `view`, if it is in; null at the cards
   *  level too. */
  of(project: Project, view: ProjectView | undefined): StageFrame | null;
  /** Whether the frame of every project on the stage is in. */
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

/** A key can take any answer since it was requested, until it is pruned
 * or a later call supplies a frame. The current call bounds the wait. */
interface FrameRequest {
  acceptFrom: number;
  waiting?: Call;
}

export function createStageFrames({ deck, door, feed }: StageFramesDeps): StageFrames {
  const cache = new Map<string, Held>();
  /** Each renewed team's floor: the state its frames are laid on at the
   *  least, not to be stale. It only rises. */
  const floors = new Map<string, number>();
  let restoredFloor = 0;
  const floorOf = (team: string) => Math.max(restoredFloor, floors.get(team) ?? 0);
  const requests = new Map<string, FrameRequest>();
  let lastCall = 0;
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

  /** The asks of `asks` whose frame is not in — none held, or one held of a
   *  state below its team's floor — each key once. */
  const lacking = (asks: readonly StageAsk[]): StageAsk[] => {
    const out = new Map<string, StageAsk>();
    for (const one of asks) {
      const held = cache.get(one.key);
      if (held === undefined || held.rev < floorOf(one.ask.team)) out.set(one.key, one);
    }
    return [...out.values()];
  };

  /** Lay in `framed` — the answer to `asks`, a frame per ask in their
   *  order — by their keys: a key no longer waited for is passed over, and
   *  so is a frame of an older state than the one held, or than its team's
   *  floor — a shape since taken back would show between two of the
   *  frames that stand. */
  const lay = (asks: readonly StageAsk[], framed: Framed, callId: number) => {
    let changed = false;
    asks.forEach(({ key, ask }, at) => {
      const frame = framed.frames[at];
      const request = requests.get(key);
      if (frame === undefined || request === undefined || callId < request.acceptFrom) return;
      if (framed.rev < floorOf(ask.team)) return;
      const held = cache.get(key);
      if (held !== undefined && held.rev > framed.rev) return;
      request.acceptFrom = callId;
      cache.set(key, { rev: framed.rev, shown: { ask, frame } });
      changed = true;
    });
    if (changed) notify();
  };

  /** One call of the door for `asks`, whose keys no call asks now. */
  const ask = (asks: readonly StageAsk[]): Call => {
    const callId = ++lastCall;
    const floorAtRequest = restoredFloor;
    const received = door(asks.map(({ ask: one }) => one)).then((answer) => {
      if (answer.kind === "framed") lay(asks, answer.framed, callId);
      return answer;
    });
    const call: Call = stageReply(received).then<FrameFault | null>((answer) => {
      if (answer === null) return { kind: "unreachable" };
      return answer.kind === "fault" ? answer.fault : null;
    }).finally(() => {
      for (const { key } of asks) {
        const request = requests.get(key);
        if (request?.waiting === call) delete request.waiting;
      }
      // Recovery could not refill keys still waiting for this call.
      if (restoredFloor > floorAtRequest) fill();
    });
    for (const { key } of asks) {
      requests.set(key, { acceptFrom: requests.get(key)?.acceptFrom ?? callId, waiting: call });
    }
    return call;
  };

  /** Every frame of `asks` in: ask missing keys in one call and use any
   *  frame that lands. Null once all are in, or the fault of a call waited
   *  for if frames are still missing. A key that left while its call was out,
   *  or whose answer came below its team's floor, is asked again if needed. */
  const bring = async (asks: readonly StageAsk[]): Promise<FrameFault | null> => {
    for (;;) {
      const lack = lacking(asks);
      if (lack.length === 0) return null;
      const calls = new Set<Call>();
      for (const { key } of lack) {
        const call = requests.get(key)?.waiting;
        if (call !== undefined) calls.add(call);
      }
      const fresh = lack.filter(({ key }) => !requests.get(key)?.waiting);
      if (fresh.length > 0) calls.add(ask(fresh));

      let onFrames!: () => void;
      const ready = new Promise<null>((resolve) => {
        onFrames = () => {
          if (lacking(asks).length === 0) resolve(null);
        };
        listeners.add(onFrames);
      });
      try {
        const replies = Promise.all(calls).then((faults) => faults.find((fault) => fault !== null) ?? null);
        const fault = await Promise.race([ready, replies]);
        if (fault !== null && lacking(asks).length > 0) return fault;
      } finally {
        listeners.delete(onFrames);
      }
    }
  };

  /** The frames the deck shown lacks — stale ones too — and no call asks,
   *  in one call, once the gate is open. A fault is logged; the next deck
   *  change or snapshot asks again. */
  const fill = () => {
    if (!open || disposed) return;
    const fresh = lacking(stageAsks(deck.getSnapshot())).filter(({ key }) => !requests.get(key)?.waiting);
    if (fresh.length === 0) return;
    void ask(fresh).then((fault) => {
      if (fault !== null) logFrameFault("the stage's frames were not filled", fault);
    });
  };

  /** Hold only the frames of `keep`, and wait for nothing else. */
  const prune = (keep: Set<string>) => {
    let changed = false;
    for (const key of [...cache.keys()]) {
      if (keep.has(key)) continue;
      cache.delete(key);
      changed = true;
    }
    for (const key of requests.keys()) if (!keep.has(key)) requests.delete(key);
    if (changed) notify();
  };

  return {
    start() {
      if (started || disposed) return;
      started = true;
      stops = [deck.subscribe(fill), feed.subscribe((restoredAt) => {
        if (restoredAt !== undefined) restoredFloor = restoredAt;
        fill();
      })];
      void feed.taken().then(() => {
        open = true;
        fill();
      });
    },
    async prepare(next, renew) {
      if (renew !== undefined) floors.set(renew.team, Math.max(renew.rev, floors.get(renew.team) ?? renew.rev));
      const asks = stageAsks(next);
      const shown = stageAsks(deck.getSnapshot());
      prune(new Set([...shown, ...asks].map(({ key }) => key)));
      const held = new Set(shown.map(({ key }) => key));
      if (lacking(asks).every(({ key, ask }) => held.has(key) && ask.team !== renew?.team)) return { kind: "ready" };
      await feed.taken();
      const fault = await bring(asks);
      return fault === null ? { kind: "ready" } : { kind: "failed", fault };
    },
    of(project, view) {
      const ask = askOf(project, view);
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
      requests.clear();
      listeners.clear();
    },
  };
}
