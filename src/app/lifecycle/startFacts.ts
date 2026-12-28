/**
 * StartFacts: what the page knows of bringing its panes up, as the lifecycle
 * machine decides starts on it — one whole set, read in one breath from the
 * deck, the catalog, the launch context and policy, the plan cache, the
 * session slots and what first sizes are measured from. A set is numbered
 * only when it differs from the last one made, its number aside; so the
 * same facts never make a second set.
 *
 * Two versions per pane move on their own: `input`, with what its plan is
 * built from — its agent, seat, where it runs, its conversation, its mode, and
 * what of its agent's plugin the plan reads — and not with its slot, its
 * plan being ready, its marker, the machine's own clearing of its
 * conversation, or the folder of a pane that had none coming in; and
 * `sizeEpoch`, with whatever its first size is measured from.
 *
 * The sender hands the machine each newer set, one at a time: none while
 * the last is on its way, the latest one held until the machine's snapshot
 * says it took it, sent again after a wait — from its landing — that grows
 * while it does not. It sends nothing while the machine holds no facts of
 * the page — the handshake brings the first set.
 */
import { paneBranch, paneExecutionCwd, paneResumeSessionId, remoteEndpointOf, type DeckState, type Pane, type PaneIdle, type Workspace } from "../../domain/deck";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { SessionKey } from "../../ipc/generated/lifecycle/SessionKey";
import type { Slot } from "../../ipc/generated/lifecycle/Slot";
import type { StartFacts } from "../../ipc/generated/lifecycle/StartFacts";
import type { StartIdle } from "../../ipc/generated/lifecycle/StartIdle";
import type { StartPane } from "../../ipc/generated/lifecycle/StartPane";
import type { StartTarget } from "../../ipc/generated/lifecycle/StartTarget";
import type { PaneSessionState } from "../ptyManager";

/** A value's JSON with every object's keys in order: two values the
 * machine reads as the same write the same, however they were built. */
function canonical(value: unknown): string {
  return JSON.stringify(value, (_key, inner: unknown) =>
    inner !== null && typeof inner === "object" && !Array.isArray(inner)
      ? Object.fromEntries(Object.entries(inner).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)))
      : inner,
  );
}

/** Whether two facts read the same to the machine. */
export function sameFact(a: unknown, b: unknown): boolean {
  return canonical(a) === canonical(b);
}

/** A pane's marker, as the machine reads it. */
export function startIdleOf(idle: PaneIdle | undefined): StartIdle {
  if (!idle) return { kind: "ready" };
  switch (idle.reason) {
    case "parked":
      return { kind: "parked" };
    case "suspended":
      return { kind: "suspended", at: idle.at };
    case "waking":
      return { kind: "waking", origin: idle.origin, from: idle.from ? (idle.from.reason === "parked" ? { kind: "parked" } : { kind: "suspended", at: idle.from.at }) : null };
  }
}

/** The conversation a pane would come back to, as the machine names it. */
export function conversationOf(pane: Pane): SessionKey | null {
  const session = paneResumeSessionId(pane);
  return session === null ? null : { agent: pane.agentType, session };
}

/** A pane's slot as the machine reads it: a process of a launch the machine
 * opened, named by that open. One the machine did not open is no launch of
 * its own — whether it still runs, the machine's sessions say. */
export function slotOf(state: PaneSessionState, open: CommandId | null): Slot {
  if (open === null) return { kind: "empty" };
  switch (state.kind) {
    case "none":
      return { kind: "empty" };
    case "starting":
      return { kind: "starting", open };
    case "live":
      return { kind: "live", open, session: state.session };
    case "exited":
      return { kind: "exited", open, session: state.session };
    case "failed":
      return { kind: "failed", open };
  }
}

/** The page's facts of its panes, as the newest set made of them. */
export interface StartFactsPort {
  /** The newest set's number. */
  seq(): number;
  /** `target` still names its pane as the newest set shows it: the same
   * workspace life, and the same inputs its plan is built from. */
  names(target: StartTarget): boolean;
  /** What the pane's first size is measured from, as the newest set shows
   * it; none for a pane it does not show. */
  sizeEpoch(pane: string): number | null;
  localCwd(pane: string): string | null;
}

/** A start step's answer when it is not to go on — stale, as of the newest
 * facts: its command is not the machine's any more, or its target is not
 * the pane the facts show. None while it goes on. */
export function staleStep(facts: Pick<StartFactsPort, "names" | "seq">, due: boolean, target: StartTarget): Outcome | null {
  return due && facts.names(target) ? null : { kind: "start", result: { kind: "stale", seq: facts.seq() } };
}

export interface StartFactsSources {
  deck: { getSnapshot(): DeckState; revision(): number };
  /** The agent catalog has loaded. */
  catalogReady(): boolean;
  /** The agents the catalog has. */
  agents(): ReadonlyMap<string, { supportsResume: boolean }>;
  /** The launch context plans are built in is known. */
  contextReady(): boolean;
  /** What of `agent`'s plugin a plan is built from besides the deck, as a
   * value that moves when it does. */
  planInputs(agent: string): unknown;
  /** What `pane`'s first size is measured from: a key that moves when it
   * does. */
  sizeKey(ws: Workspace, pane: Pane): string;
  /** The machine's command the pane's plan was built for, while it stands. */
  planOf(pane: string): CommandId | null;
  slot(pane: string): PaneSessionState;
  /** The machine's command that opened the pane's process. */
  opened(pane: string): CommandId | null;
  /** Be told each time anything a set is made of may have moved. */
  subscribe(listener: () => void): () => void;
}

export interface StartFactsOwner extends StartFactsPort {
  /** The newest set: made anew when anything it is made of moved. */
  current(): StartFacts;
  dispose(): void;
  /** The machine's own clearing of `conversation` from `pane` is about to
   * be written: not a move of what its plan is built from. */
  clearing(pane: string, conversation: SessionKey): void;
  /** Be told each time the newest set may have moved. */
  subscribe(listener: () => void): () => void;
}

/** One pane's versions, and the keys they move with. */
interface Versions {
  inputKey: string;
  /** The same inputs, the conversation aside. */
  restKey: string;
  /** The same inputs, where it runs aside. */
  placeless: string;
  /** It has a folder to run in. */
  placed: boolean;
  input: number;
  sizeKey: string;
  sizeEpoch: number;
}

export function createStartFacts(sources: StartFactsSources): StartFactsOwner {
  const versions = new Map<string, Versions>();
  /** The conversation the machine is clearing of each pane. */
  const clearings = new Map<string, SessionKey>();
  let made: { key: string; facts: StartFacts } | null = null;
  let seq = 0;
  let dirty = true;
  const listeners = new Set<() => void>();
  const unsubscribe = sources.subscribe(() => {
    dirty = true;
    for (const listener of listeners) listener();
  });

  /** `pane`'s versions as its inputs stand now. */
  function versioned(ws: Workspace, pane: Pane, conversation: SessionKey | null): Versions {
    const cwd = paneExecutionCwd(ws, pane);
    // The address and the role at that address identify the assignment.
    // Editing its charter affects the next build without invalidating this one.
    const { teamId, role, roleId } = pane.team;
    const built = canonical([
      ws.id, ws.instance, teamId, role, roleId, pane.agentType,
      sources.planInputs(pane.agentType) ?? null, pane.yolo ?? null, remoteEndpointOf(pane),
    ]);
    const restKey = canonical([built, cwd, paneBranch(ws, pane) ?? null]);
    const inputKey = canonical([restKey, conversation]);
    const placeless = canonical([built, conversation]);
    const sizeKey = sources.sizeKey(ws, pane);
    const was = versions.get(pane.id);
    let input = was?.input ?? 0;
    if (was && was.inputKey !== inputKey) {
      // The machine clearing the conversation it decided to is not a move
      // of what the plan is built from; nor is the folder of a pane that had
      // none coming in, its team made: no plan of its own is built before
      // it, and a fork's or a continued conversation's was made for that
      // folder, or for where the conversation was recorded, all along.
      // Anything else is.
      const cleared = clearings.get(pane.id);
      const own = cleared !== undefined && conversation === null && was.restKey === restKey && was.inputKey === canonical([restKey, cleared]);
      const arrived = !was.placed && cwd !== null && was.placeless === placeless;
      if (!own && !arrived) input += 1;
    }
    if (conversation === null) clearings.delete(pane.id);
    const sizeEpoch = was && was.sizeKey !== sizeKey ? was.sizeEpoch + 1 : (was?.sizeEpoch ?? 0);
    const next = { inputKey, restKey, placeless, placed: cwd !== null, input, sizeKey, sizeEpoch };
    versions.set(pane.id, next);
    return next;
  }

  function current(): StartFacts {
    // A deck dispatch is synchronous. Earlier subscribers can read this
    // owner before it has heard the dispatch itself.
    if (!dirty && made && made.facts.deckRev === sources.deck.revision()) return made.facts;
    dirty = false;
    try {
      return rebuild();
    } catch (error) {
      dirty = true;
      throw error;
    }
  }

  function rebuild(): StartFacts {
    const deck = sources.deck.getSnapshot();
    const agents = sources.agents();
    const panes: Record<string, StartPane> = {};
    for (const ws of deck.workspaces) {
      for (const pane of ws.panes) {
        const conversation = conversationOf(pane);
        const { input, sizeEpoch } = versioned(ws, pane, conversation);
        panes[pane.id] = {
          workspace: ws.id,
          instance: ws.instance,
          team: pane.team.teamId,
          agent: pane.agentType,
          available: agents.has(pane.agentType),
          supportsResume: agents.get(pane.agentType)?.supportsResume ?? false,
          remote: remoteEndpointOf(pane) !== null,
          cwd: paneExecutionCwd(ws, pane),
          idle: startIdleOf(pane.idle),
          conversation,
          bound: pane.session !== undefined,
          input,
          sizeEpoch,
          plan: sources.planOf(pane.id),
          slot: slotOf(sources.slot(pane.id), sources.opened(pane.id)),
        };
      }
    }
    for (const pane of versions.keys()) {
      if (!(pane in panes)) {
        versions.delete(pane);
        clearings.delete(pane);
      }
    }
    const body = {
      deckRev: sources.deck.revision(),
      active: deck.activeId || null,
      catalogReady: sources.catalogReady(),
      contextReady: sources.contextReady(),
      panes,
    };
    // Compared as the set it is: its panes in any order, its number aside.
    const key = canonical(body);
    if (made?.key !== key) {
      seq += 1;
      made = { key, facts: { seq, ...body } };
    }
    return made.facts;
  }

  return {
    current,
    seq: () => current().seq,
    names(target) {
      const pane = current().panes[target.pane];
      return pane !== undefined && pane.workspace === target.workspace && pane.instance === target.instance && pane.input === target.input;
    },
    localCwd(pane) {
      const fact = current().panes[pane];
      return fact && !fact.remote ? fact.cwd : null;
    },
    sizeEpoch: (pane) => current().panes[pane]?.sizeEpoch ?? null,
    clearing(pane, conversation) {
      clearings.set(pane, conversation);
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispose() {
      unsubscribe();
      listeners.clear();
    },
  };
}

export interface StartFactsSenderDeps {
  facts: Pick<StartFactsOwner, "seq" | "current">;
  /** Hand the machine a set. */
  send(facts: StartFacts): Promise<void>;
  /** The number of the set the machine took, as its newest snapshot says;
   * none while it holds no facts of the page. */
  taken(): number | null;
  /** Be told each time anything a set is made of, or the machine's
   * snapshot, may have moved. */
  subscribe(listener: () => void): () => void;
  warn(message: string): void;
  /** The wait before a set not taken is sent again: the first, doubled each
   * time up to the last. */
  backoff?: { firstMs: number; maxMs: number };
}

export interface StartFactsSender {
  /** No set is sent any more, and no timer is left to send one. */
  dispose(): void;
}

const BACKOFF = { firstMs: 1_000, maxMs: 30_000 };

export function createStartFactsSender(deps: StartFactsSenderDeps): StartFactsSender {
  const backoff = deps.backoff ?? BACKOFF;
  /** The set out, and — once it landed — when it is sent again if not
   * taken by then. */
  let out: { seq: number; timer: ReturnType<typeof setTimeout> | null } | null = null;
  /** A set is on its way: the next waits for it to land. */
  let flying = false;
  let queued = false;
  let disposed = false;

  function send(facts: StartFacts, waitMs: number): void {
    const sent: { seq: number; timer: ReturnType<typeof setTimeout> | null } = { seq: facts.seq, timer: null };
    out = sent;
    flying = true;
    void deps
      .send(facts)
      .catch((error: unknown) => deps.warn(`lifecycle: sending the start facts failed — ${String(error)}`))
      .then(() => {
        flying = false;
        if (disposed) return;
        // Taken while it flew: the newest goes now, if the machine lacks it.
        if (out !== sent) {
          pass();
          return;
        }
        sent.timer = setTimeout(() => {
          out = null;
          if (!disposed) pass(Math.min(waitMs * 2, backoff.maxMs));
        }, waitMs);
      });
  }

  /** The newest set, out unless the machine took it — one at a time. */
  function pass(waitMs = backoff.firstMs): void {
    queued = false;
    if (disposed) return;
    const taken = deps.taken();
    if (taken === null) return;
    if (out && taken >= out.seq) {
      if (out.timer) clearTimeout(out.timer);
      out = null;
    }
    if (out || flying) return;
    // A snapshot can just acknowledge an earlier send. Reading seq
    // doesn't materialize a new wire payload when nothing moved.
    if (deps.facts.seq() > taken) send(deps.facts.current(), waitMs);
  }

  // Changes close together make one set.
  const unsubscribe = deps.subscribe(() => {
    if (queued || disposed) return;
    queued = true;
    queueMicrotask(() => pass());
  });
  pass();

  return {
    dispose() {
      disposed = true;
      unsubscribe();
      if (out?.timer) clearTimeout(out.timer);
      out = null;
    },
  };
}
