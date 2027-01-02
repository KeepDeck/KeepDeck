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
  /** Settles once the machine's answer to the choice has been taken in. */
  resolve(failure: CloseFailure, action: CloseAction): Promise<void>;
}

/** The choice made for one attempt: on its way while nothing refused it. */
interface Choice {
  attempt: number;
  refused: UnfinishedClose["refused"];
}

export function createCloseResolution(deps: {
  snapshot: { current(): Pick<Snapshot, "closeFailures"> | null } & Pick<LifecycleSnapshot, "subscribe">;
  send(intent: Intent): Promise<Reply>;
}): CloseResolution {
  /** By close, and only for the attempts the snapshot still shows. */
  let choices = new Map<string, Choice>();
  const listeners = new Set<() => void>();
  let seen: readonly CloseFailure[] | undefined;
  let view: readonly UnfinishedClose[] = [];
  let stale = false;

  const closeOf = ({ workspace, op }: CloseFailure) => `${workspace}:${op}`;

  function current() {
    const failures = deps.snapshot.current()?.closeFailures;
    if (stale || failures !== seen) {
      seen = failures;
      stale = false;
      const kept = new Map<string, Choice>();
      view = (failures ?? []).map((failure) => {
        const close = closeOf(failure);
        const made = choices.get(close);
        const choice = made?.attempt === failure.attempt ? made : undefined;
        if (choice) kept.set(close, choice);
        return {
          key: `${close}:${failure.attempt}`,
          failure,
          sending: choice?.refused === null,
          refused: choice?.refused ?? null,
        };
      });
      choices = kept;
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
      const close = closeOf(failure);
      const made = choices.get(close);
      if (made?.attempt === attempt && made.refused === null) return Promise.resolve();
      const choice: Choice = { attempt, refused: null };
      choices.set(close, choice);
      changed();
      return deps.send({ kind: "resolveClose", workspace, op, attempt, action })
        .then(intentOutcomeOf, (): IntentOutcome => ({ kind: "unanswered", reply: { kind: "unknown" } }))
        .then((outcome) => {
          // A taken choice stays marked until the machine stops asking; a
          // late answer about an attempt it has left says nothing.
          if (outcome.kind === "accepted" || choices.get(close) !== choice) return;
          choices.set(close, { attempt, refused: outcome });
          changed();
        });
    },
  };
}
