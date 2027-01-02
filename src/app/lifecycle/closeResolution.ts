/**
 * The page's side of the closes the lifecycle machine could not finish: it
 * shows what the snapshot says and sends the person's choice. Which of them
 * may be resolved, and what resolving means, is the machine's alone.
 */
import type { CloseAction } from "../../ipc/generated/lifecycle/CloseAction";
import type { CloseFailure } from "../../ipc/generated/lifecycle/CloseFailure";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { Snapshot } from "../../ipc/generated/lifecycle/Snapshot";
import type { IntentOutcome } from "../../domain/lifecycle";
import type { LifecycleSnapshot } from "../lifecycleSnapshot";
import { intentOutcomeOf } from "./outcome";

export interface UnfinishedClose {
  /** One attempt of one close: a new attempt is a new question. */
  key: string;
  failure: CloseFailure;
  /** A choice is on its way, or taken and not yet shown by the machine. */
  sending: boolean;
  /** What the last choice for this attempt was refused for. */
  refused: Exclude<IntentOutcome, { kind: "accepted" }> | null;
}

export interface CloseResolution {
  current(): readonly UnfinishedClose[];
  subscribe(listener: () => void): () => void;
  resolve(failure: CloseFailure, action: CloseAction): void;
}

function closeAttemptKey({ workspace, op, attempt }: CloseFailure): string {
  return `${workspace}:${op}:${attempt}`;
}

export function createCloseResolution(deps: {
  snapshot: { current(): Pick<Snapshot, "closeFailures"> | null } & Pick<LifecycleSnapshot, "subscribe">;
  send(intent: Intent): Promise<Reply>;
}): CloseResolution {
  const sending = new Set<string>();
  const refused = new Map<string, NonNullable<UnfinishedClose["refused"]>>();
  const listeners = new Set<() => void>();
  let seen: readonly CloseFailure[] | undefined;
  let view: readonly UnfinishedClose[] = [];
  let stale = false;

  function current() {
    const failures = deps.snapshot.current()?.closeFailures;
    if (stale || failures !== seen) {
      seen = failures;
      stale = false;
      view = (failures ?? []).map((failure) => {
        const key = closeAttemptKey(failure);
        return { key, failure, sending: sending.has(key), refused: refused.get(key) ?? null };
      });
    }
    return view;
  }

  function changed() {
    stale = true;
    for (const listener of listeners) listener();
  }

  return {
    current,
    subscribe(listener) {
      listeners.add(listener);
      const stop = deps.snapshot.subscribe(listener);
      return () => {
        listeners.delete(listener);
        stop();
      };
    },
    resolve(failure, action) {
      const { workspace, op, attempt } = failure;
      const key = closeAttemptKey(failure);
      if (sending.has(key)) return;
      sending.add(key);
      refused.delete(key);
      changed();
      void deps.send({ kind: "resolveClose", workspace, op, attempt, action })
        .then(intentOutcomeOf, (): IntentOutcome => ({ kind: "unanswered", reply: { kind: "unknown" } }))
        .then((outcome) => {
          // A taken choice stays marked until the machine stops asking.
          if (outcome.kind === "accepted") return;
          sending.delete(key);
          refused.set(key, outcome);
          changed();
        });
    },
  };
}
