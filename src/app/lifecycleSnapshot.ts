/**
 * The page's one copy of the lifecycle machine's state: the newest snapshot
 * its channel brought, «forgotten» read off it through one accessor, and
 * the commands in it handed to their owners.
 *
 * A command is carried out once per app run, under its exact name: one the
 * machine asks again — a restored operation after the machine started over
 * — gets the answer it already had, not a second carrying-out. The answer
 * is apart from the carrying-out: it is sent, and sent again on its own
 * timer, for as long as its command stays in the snapshot — the machine
 * drops a command once it has its answer (a deck command, once the deck is
 * also saved), so an answer lost on the way is never the end of it. An
 * answer that lands after its command left the snapshot is not kept: the
 * machine took the command back, and the answer speaks of nothing it still
 * asks.
 */
import { isForgotten, type OwnerRefusal, type WriteSource } from "../domain/lifecycle";
import type { CommandId } from "../ipc/generated/lifecycle/CommandId";
import type { Due } from "../ipc/generated/lifecycle/Due";
import type { Outcome } from "../ipc/generated/lifecycle/Outcome";
import type { CARRIED } from "../ipc/generated/lifecycle/carried";
import type { Owner } from "../ipc/generated/lifecycle/Owner";
import type { Snapshot } from "../ipc/generated/lifecycle/Snapshot";
import type { Versioned } from "../ipc/generated/lifecycle/Versioned";

/** A data owner the machine commands: carries one command out with its own
 * actions and says how it went. Idempotent — a command asked again after an
 * app restart finds its work done and says so. A refusal is an outcome
 * (`ownerRefused`, a kind), not a throw. */
export interface CommandOwner {
  carry(due: Due): Promise<Outcome>;
}

export interface WorkspaceCreationReceipt {
  page: number;
  workspace: string;
  command: Readonly<CommandId>;
  kind: "applied" | "unchanged";
  revision: number;
}

export interface WorkspaceCreationObserver {
  /** Ends observation when the caller lets this attempt go. The sent
   * intent keeps its usual outcome. */
  signal: AbortSignal;
  applied(receipt: WorkspaceCreationReceipt): void;
}

/** The owners the page carries the commands of: every owner but those the
 * app carries in Rust (`CARRIED`, written by the app) — the page is not
 * shown their commands. An owner that moves to Rust fails this record's
 * compile where it is still supplied. */
export type CommandOwners = Record<Exclude<Owner, (typeof CARRIED)[number]>, CommandOwner>;

/** An owner's refusal, as the machine carries it back: its kind and data,
 * never words. */
export function ownerRefused(why: OwnerRefusal): Outcome {
  return { kind: "rejected", why };
}

export interface LifecycleSnapshotDeps {
  owners: CommandOwners;
  /** An owner's answer, to the machine. */
  answer(id: CommandId, outcome: Outcome): Promise<void>;
  /** That a fork step's hook call has ended, to the machine. */
  hookEnded(op: number): Promise<void>;
  /** What an owner's carrying-out threw, or a report that failed: for the
   * log, never for the person. */
  warn(message: string): void;
  /** The wait before an answer is sent again: the first, doubled each time
   * up to the last. */
  backoff?: { firstMs: number; maxMs: number };
}

export interface LifecycleSnapshot {
  /** The newest snapshot, or null before the first. */
  current(): Snapshot | null;
  subscribe(listener: () => void): () => void;
  /** Whether a write from `source` is refused now. Nothing is, before the
   * first snapshot: the machine has forgotten nothing it has said. */
  forgotten(source: WriteSource): boolean;
  /** Whether this page may still carry `id`. False until connected. */
  due(id: CommandId): boolean;
  /** Watch the local answer to this attempt's AddWorkspace on this page. */
  watchWorkspaceCreation(workspace: string, observer: WorkspaceCreationObserver): () => void;
  /** A snapshot off the channel; an older one than held is let go. */
  receive(versioned: Versioned): void;
  /** The deck is restored and connected. Deliver the latest snapshot's
   * commands now, even if the machine never sends another version. */
  startDelivery(): void;
  /** A fork step's hook call has ended — its outcome or not: told to the
   * machine, with the operation it was for. */
  hookEnded(op: number): void;
  /** The runtime is going: no command is carried and no answer or report
   * sent any more, and no timer is left to send one. A command's id names a
   * command only in its own machine's life — an answer or a report that
   * outlived the runtime would reach whichever machine runs next and speak
   * of some other command under the same id. */
  dispose(): void;
}

const BACKOFF = { firstMs: 1_000, maxMs: 30_000 };

/** A command's exact name, as a key. */
function nameOf(id: CommandId): string {
  return `${id.op}:${id.index}`;
}

/** Whether `a` names the command `b` does: the same operation's same
 * command. */
export function sameCommand(a: CommandId | null, b: CommandId): boolean {
  return a !== null && a.op === b.op && a.index === b.index;
}

export function createLifecycleSnapshot(deps: LifecycleSnapshotDeps): LifecycleSnapshot {
  /** An owner's carrying-out that threw: the machine hears it failed; what
   * was thrown goes to the log. */
  function failed(command: Due, error: unknown): Outcome {
    deps.warn(`lifecycle: ${command.owner} failed to carry ${command.cmd.kind} out — ${error instanceof Error ? error.message : String(error)}`);
    return ownerRefused({ kind: "failed" });
  }

  const backoff = deps.backoff ?? BACKOFF;
  let held: Versioned | null = null;
  const listeners = new Set<() => void>();
  /** What owners answered, by command name: kept while the machine still
   * shows the command — its repeat gets the same answer — and no longer. */
  const answered = new Map<string, Outcome>();
  const carrying = new Set<string>();
  const workspaceCreations = new Map<string, (receipt?: WorkspaceCreationReceipt) => void>();
  /** The answers being sent, by command name: the next send's timer. */
  const sending = new Map<string, ReturnType<typeof setTimeout>>();
  let disposed = false;
  let delivering = false;

  const pending = new Set<string>();
  const due = (name: string) => !disposed && pending.has(name);

  function send(id: CommandId, outcome: Outcome, waitMs: number): void {
    if (disposed) return;
    const name = nameOf(id);
    deps.answer(id, outcome).catch(() => {
      // The timer below sends it again.
    });
    const timer = setTimeout(() => {
      if (due(name)) send(id, outcome, Math.min(waitMs * 2, backoff.maxMs));
      else sending.delete(name);
    }, waitMs);
    sending.set(name, timer);
  }

  function answer(id: CommandId, outcome: Outcome): boolean {
    const name = nameOf(id);
    if (!due(name)) return false;
    answered.set(name, outcome);
    if (!sending.has(name)) send(id, outcome, backoff.firstMs);
    return true;
  }

  function carry(command: Due): void {
    const name = nameOf(command.id);
    const outcome = answered.get(name);
    if (outcome) {
      answer(command.id, outcome);
      return;
    }
    if (carrying.has(name)) return;
    carrying.add(name);
    let carried: Promise<Outcome>;
    try {
      const reachable: Partial<Record<Owner, CommandOwner>> = deps.owners;
      const owner = reachable[command.owner];
      // Shown a command it does not carry, the page fails it and says so.
      if (owner === undefined) throw new Error("the page carries none of this owner's commands");
      carried = owner.carry(command);
    } catch (error) {
      carried = Promise.resolve(failed(command, error));
    }
    void carried
      .catch((error: unknown) => failed(command, error))
      .then((outcome) => {
        carrying.delete(name);
        const page = held?.snapshot.page;
        if (!answer(command.id, outcome) || command.cmd.kind !== "addWorkspace" || page === undefined) return;
        const workspace = command.cmd.workspace;
        const observer = workspaceCreations.get(workspace);
        if (!observer) return;
        if ((outcome.kind === "applied" || outcome.kind === "unchanged") && outcome.revision !== null) {
          observer({ page, workspace, command: { ...command.id }, kind: outcome.kind, revision: outcome.revision });
        } else {
          observer();
        }
      });
  }

  function deliver(snapshot: Snapshot): void {
    pending.clear();
    const commands = snapshot.open ? snapshot.commands : [];
    for (const command of commands) pending.add(nameOf(command.id));
    for (const [name, timer] of sending) {
      if (!due(name)) {
        clearTimeout(timer);
        sending.delete(name);
      }
    }
    for (const name of answered.keys()) {
      if (!due(name)) answered.delete(name);
    }
    for (const command of commands) {
      if (disposed || held?.snapshot !== snapshot) return;
      carry(command);
    }
  }

  return {
    current: () => held?.snapshot ?? null,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    forgotten: (source) => (held ? isForgotten(held.snapshot.forgotten, source) : false),
    due: (id) => due(nameOf(id)),
    watchWorkspaceCreation(workspace, observer) {
      const { signal } = observer;
      if (disposed || signal.aborted) return () => {};
      function finish(receipt?: WorkspaceCreationReceipt): void {
        if (workspaceCreations.get(workspace) !== finish) return;
        workspaceCreations.delete(workspace);
        signal.removeEventListener("abort", stop);
        if (receipt === undefined || signal.aborted) return;
        try {
          observer.applied(receipt);
        } catch (error) {
          deps.warn(`lifecycle: workspace creation observer failed — ${String(error)}`);
        }
      }
      const stop = () => finish();
      workspaceCreations.set(workspace, finish);
      signal.addEventListener("abort", stop, { once: true });
      return stop;
    },
    receive(versioned) {
      if (disposed || (held && versioned.version <= held.version)) return;
      held = versioned;
      if (delivering) deliver(versioned.snapshot);
      for (const listener of listeners) listener();
    },
    startDelivery() {
      if (disposed || delivering) return;
      delivering = true;
      if (held) deliver(held.snapshot);
    },
    hookEnded(op) {
      if (disposed) return;
      deps.hookEnded(op).catch((error: unknown) => deps.warn(`lifecycle: reporting a fork hook's end failed — ${String(error)}`));
    },
    dispose() {
      disposed = true;
      for (const finish of workspaceCreations.values()) finish();
      for (const timer of sending.values()) clearTimeout(timer);
      sending.clear();
      pending.clear();
    },
  };
}
