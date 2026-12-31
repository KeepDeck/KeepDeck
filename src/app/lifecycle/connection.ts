/**
 * The page's connection to the lifecycle machine: the subscription first,
 * then — once the deck has loaded — the boot handshake with the deck as it
 * loaded, and the page's first facts about its panes, which turn the
 * machine's starts on. A replacement page joins the same machine and
 * continues the sequence of facts it has already taken. Neither page may
 * carry commands until the machine shows this page's own facts.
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
import { createStartFactsSender, type StartFactsOwner } from "./startFacts";

export interface LifecycleConnectionPorts {
  subscribe(onHeard: (heard: Heard) => void): Promise<void>;
  handshake(deck: DeckFacts, load: DeckLoad, starts: StartFacts): Promise<Reply>;
  sendStartFacts(facts: StartFacts): Promise<void>;
}

export interface LifecycleConnectionDeps {
  page: number;
  ports: LifecycleConnectionPorts;
  snapshot: Pick<LifecycleSnapshot, "receive" | "current" | "startDelivery" | "dispose">;
  /** The deck as it loaded, and how — null while it is still loading. */
  loaded(): { workspaces: readonly Workspace[]; load: DeckLoad } | null;
  /** Be told when the load settles. */
  subscribeLoaded(listener: () => void): () => void;
  /** The page's facts about its panes as they stand: read beside the deck
   * as it loaded. */
  starts: Pick<StartFactsOwner, "current" | "seq" | "resumeAfter" | "subscribe">;
  /** The machine has confirmed this page's first set. */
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
  /** Wait until the machine knows the current workspace lifetimes on this page. */
  published(): Promise<number | null>;
  subscribe(listener: () => void): () => void;
  dispose(): void;
}

export function connectLifecycle(deps: LifecycleConnectionDeps): LifecycleConnection {
  let firstSeq: number | null = null;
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

  function confirmed() {
    const snapshot = deps.snapshot.current();
    if (!snapshot?.open || snapshot.page !== deps.page || snapshot.starts?.page !== deps.page) return null;
    return snapshot.starts.seq;
  }

  /** Busy needs the existing machine. A lost reply needs proof of this
   * particular request. Disposal releases either wait without a timer. */
  async function waitForBoot(ready: () => boolean) {
    if (ended || ready()) return;
    await new Promise<void>((resolve) => {
      confirmBoot = () => { if (ended || ready()) resolve(); };
    });
    confirmBoot = undefined;
  }

  function acknowledge() {
    if (firstSeq === null || ended) return;
    const seq = confirmed();
    if (seq === null || seq < firstSeq || taken === seq) return;
    const first = taken === null;
    taken = seq;
    if (first) {
      deps.booted();
      deps.snapshot.startDelivery();
    }
    for (const listener of listeners) listener();
  }

  function subscribe(listener: () => void) {
    if (!ended) listeners.add(listener);
    return () => { listeners.delete(listener); };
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

  function dispose() {
    disposed = true;
    deps.snapshot.dispose();
    end();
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
        dispose();
        deps.stopped();
        return;
      }
      // Activation is monotonic. A replacement owns even the commands
      // that were outstanding on this page. Stop before handing them over.
      const { page } = heard.versioned.snapshot;
      if (page > deps.page) return dispose();
      if (page !== deps.page) return;
      deps.snapshot.receive(heard.versioned);
      confirmBoot?.();
      acknowledge();
    });
    if (ended) return;
    const { workspaces, load } = await whenLoaded();
    if (ended) return;
    let handshakeSeq: number | null = null;
    if (!hasBoot()) {
      const facts = deps.starts.current();
      const reply = await deps.ports.handshake(deckFactsOf(workspaces), load, facts).catch(async (error: unknown) => {
        if (load !== "loaded" && load !== "quarantined") throw error;
        // A transport failure can precede the snapshot proving the write
        // landed. No second handshake, and no new facts until that proof.
        if (!ended && confirmed() !== facts.seq) {
          deps.warn("lifecycle: waiting for the boot snapshot after a lost reply");
          await waitForBoot(() => confirmed() === facts.seq);
        }
        return null;
      });
      if (ended) return;
      if (reply && reply.kind !== "answered") return fail(`lifecycle: the boot handshake got no answer (${reply.kind})`);
      if (reply?.answer.kind === "refused") {
        const reason = reply.answer.refusal.kind;
        if (reason !== "busy") return fail(`lifecycle: the boot handshake was refused (${reason})`);
      } else if (reply && reply.answer.kind !== "booted") {
        return fail(`lifecycle: unexpected handshake answer ${reply.answer.kind}`);
      } else if (load !== "loaded" && load !== "quarantined") {
        // The machine records the failed load and answers Booted with its barrier still up.
        return fail(`lifecycle: cannot boot with deck load ${load}`);
      } else handshakeSeq = facts.seq;
    }
    if (handshakeSeq === null) {
      // Busy can beat the subscription's first snapshot. An earlier
      // closed barrier is not evidence that the machine took any facts.
      if (load !== "loaded") return fail(`lifecycle: cannot resume with deck load ${load}`);
      await waitForBoot(hasBoot);
      if (ended) return;
      const snapshot = deps.snapshot.current();
      if (!snapshot?.open || !snapshot.starts) return fail("lifecycle: no active start facts to resume");
      deps.starts.resumeAfter(snapshot.starts.seq);
    }
    firstSeq = handshakeSeq ?? deps.starts.seq();
    acknowledge();
    if (ended) return;
    const sender = createStartFactsSender({
      facts: deps.starts,
      first: handshakeSeq === null ? { kind: "resume" } : { kind: "handshake", seq: handshakeSeq },
      send: deps.ports.sendStartFacts,
      taken: () => taken,
      subscribe(listener) {
        const stopFacts = deps.starts.subscribe(listener);
        const stopConnection = subscribe(listener);
        return () => { stopFacts(); stopConnection(); };
      },
      warn: deps.warn,
    });
    if (ended) sender.dispose();
    else stops.push(sender.dispose);
  }

  void connect().catch((error: unknown) => fail(`lifecycle: connecting failed — ${String(error)}`));

  return {
    taken: () => taken,
    failed: () => ended,
    published() {
      const wanted = deps.starts.seq();
      return new Promise((resolve) => {
        function check() {
          if (!ended && (taken === null || taken < wanted)) return;
          stop();
          resolve(ended ? null : deps.page);
        }
        const stop = subscribe(check);
        check();
      });
    },
    subscribe,
    dispose,
  };
}
