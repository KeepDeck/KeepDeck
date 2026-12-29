/**
 * The page's connection to the lifecycle machine: the subscription first,
 * then — once the deck has loaded — the boot handshake with the deck as it
 * loaded, and the page's first facts about its panes, which turn the
 * machine's starts on. The barrier comes down on the handshake; until then
 * the snapshot says it is up, and whatever waits on it waits silently. The
 * app runs one machine for its whole life. A replacement page joins that
 * machine and continues the sequence of facts it has already taken.
 *
 * The order is the rule this owner exists for: a snapshot the machine
 * sends in answer to the handshake must find the subscription already
 * registered, or the commands it carries reach nobody until the next one.
 */
import { deckFactsOf, type DeckFacts, type DeckLoad } from "../../domain/lifecycle";
import type { Workspace } from "../../domain/deck";
import type { Heard } from "../../ipc/generated/lifecycle/Heard";
import type { Reply } from "../../ipc/generated/lifecycle/Reply";
import type { StartFacts } from "../../ipc/generated/lifecycle/StartFacts";
import type { LifecycleSnapshot } from "../lifecycleSnapshot";

export interface LifecycleConnectionPorts {
  subscribe(onHeard: (heard: Heard) => void): Promise<void>;
  handshake(deck: DeckFacts, load: DeckLoad, starts: StartFacts): Promise<Reply>;
}

export interface LifecycleConnectionDeps {
  ports: LifecycleConnectionPorts;
  snapshot: Pick<LifecycleSnapshot, "receive" | "current" | "startDelivery" | "dispose">;
  /** The deck as it loaded, and how — null while it is still loading. */
  loaded(): { workspaces: readonly Workspace[]; load: DeckLoad } | null;
  /** Be told when the load settles. */
  subscribeLoaded(listener: () => void): () => void;
  /** The page's facts about its panes as they stand: read beside the deck
   * as it loaded. */
  starts(): StartFacts;
  /** Number this page's facts above the last set from a previous page. */
  resumeStarts(taken: number): void;
  /** The machine is up and this page can publish facts. */
  booted(): void;
  /** The machine the page listens to stopped: nothing starts or closes
   * until KeepDeck restarts. */
  stopped(): void;
  warn(message: string): void;
}

export interface LifecycleConnection {
  /** The latest acknowledgement, withheld until this page is connected. */
  taken(): number | null;
  failed(): boolean;
  subscribe(listener: () => void): () => void;
  dispose(): void;
}

export function connectLifecycle(deps: LifecycleConnectionDeps): LifecycleConnection {
  let ready = false;
  let ended = false;
  let disposed = false;
  let taken: number | null = null;
  let confirmBoot: (() => void) | undefined;
  const stops: (() => void)[] = [];
  const listeners = new Set<() => void>();

  function hasBoot() {
    const snapshot = deps.snapshot.current();
    return !!(snapshot?.open || snapshot?.starts);
  }

  function acknowledge() {
    if (!ready || ended) return;
    const seq = deps.snapshot.current()?.starts?.seq ?? null;
    if (taken === seq) return;
    taken = seq;
    for (const listener of listeners) listener();
  }

  function end() {
    if (ended) return;
    ended = true;
    taken = null;
    confirmBoot?.();
    for (const stop of stops.splice(0)) stop();
    for (const listener of listeners) listener();
    listeners.clear();
  }

  function fail(message: string) {
    if (ended) return;
    end();
    deps.warn(message);
  }

  /** The deck as it loaded, once it has. */
  function whenLoaded(): Promise<{ workspaces: readonly Workspace[]; load: DeckLoad }> {
    const now = deps.loaded();
    if (now) return Promise.resolve(now);
    return new Promise((resolve) => {
      const stop = deps.subscribeLoaded(() => {
        const settled = deps.loaded();
        if (!settled) return;
        stop();
        resolve(settled);
      });
      stops.push(stop);
    });
  }

  async function connect(): Promise<void> {
    await deps.ports.subscribe((heard) => {
      // Keep hearing the machine's state and final stop even if boot fails.
      // Taking a version does not yet let an owner write the loading deck.
      if (disposed) return;
      if (heard.kind === "stopped") {
        disposed = true;
        deps.snapshot.dispose();
        end();
        deps.stopped();
        return;
      }
      deps.snapshot.receive(heard.versioned);
      if (confirmBoot && hasBoot()) confirmBoot();
      acknowledge();
    });
    if (ended) return;
    const { workspaces, load } = await whenLoaded();
    if (ended) return;
    let reconnect = hasBoot();
    if (!reconnect) {
      const reply = await deps.ports.handshake(deckFactsOf(workspaces), load, deps.starts());
      if (ended) return;
      if (reply.kind !== "answered") return fail(`lifecycle: the boot handshake got no answer (${reply.kind})`);
      if (reply.answer.kind === "refused") {
        const reason = reply.answer.refusal.kind;
        if (reason !== "busy") return fail(`lifecycle: the boot handshake was refused (${reason})`);
        reconnect = true;
      } else if (reply.answer.kind !== "booted") {
        return fail(`lifecycle: unexpected handshake answer ${reply.answer.kind}`);
      } else if (load !== "loaded" && load !== "quarantined") {
        // The machine records the failed load and answers Booted with its barrier still up.
        return fail(`lifecycle: cannot boot with deck load ${load}`);
      }
    }
    if (reconnect) {
      // Busy can beat the subscription's first snapshot. An earlier
      // closed barrier is not evidence that the machine took any facts.
      if (load !== "loaded") return fail(`lifecycle: cannot resume with deck load ${load}`);
      if (!hasBoot()) {
        await new Promise<void>(resolve => { confirmBoot = resolve; });
        confirmBoot = undefined;
      }
      if (ended) return;
      const snapshot = deps.snapshot.current();
      if (!snapshot?.open || !snapshot.starts) return fail("lifecycle: no active start facts to resume");
      deps.resumeStarts(snapshot.starts.seq);
    }
    ready = true;
    deps.booted();
    deps.snapshot.startDelivery();
    acknowledge();
  }

  void connect().catch((error: unknown) => fail(`lifecycle: connecting failed — ${String(error)}`));

  return {
    taken: () => taken,
    failed: () => ended,
    subscribe(listener) {
      if (!ended) listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    dispose() {
      disposed = true;
      deps.snapshot.dispose();
      end();
    },
  };
}
