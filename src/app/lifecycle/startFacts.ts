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
 * while it does not. The handshake brings the first set. A replacement
 * page sends its first set directly, continuing the same machine's sequence.
 */
import type { WorkspaceSettings } from "../../ipc/generated/lifecycle/WorkspaceSettings";
import { membersOf, paneBranch, paneExecutionCwd, paneResumeSessionId, remoteEndpointOf, teamTarget, type DeckState, type Pane, type PaneIdle, type Team, type Workspace } from "../../domain/deck";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { SessionKey } from "../../ipc/generated/lifecycle/SessionKey";
import type { Slot } from "../../ipc/generated/lifecycle/Slot";
import type { StartFacts } from "../../ipc/generated/lifecycle/StartFacts";
import type { StartIdle } from "../../ipc/generated/lifecycle/StartIdle";
import type { StartPane } from "../../ipc/generated/lifecycle/StartPane";
import type { StartTarget } from "../../ipc/generated/lifecycle/StartTarget";
import type { TeamBinding } from "../../ipc/generated/lifecycle/TeamBinding";
import type { PaneSessionState } from "../ptyManager";
import type { DeckStore } from "../deckStore";

/** A value's JSON with every object's keys in order: two values the
 * machine reads as the same write the same, however they were built. */
function canonical(value: unknown): string {
  return JSON.stringify(value, (_key, inner: unknown) =>
    inner !== null && typeof inner === "object" && !Array.isArray(inner)
      ? Object.fromEntries(Object.entries(inner).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)))
      : inner,
  );
}

/** Compare exactly the fields that a workspace edit can replace. */
export function workspaceSettingsOf({ name, mark, cwd, worktreeBaseDir }: Workspace): WorkspaceSettings {
  return { name, mark: mark ?? null, cwd, worktreeBaseDir };
}

/** Whether two facts read the same to the machine. */
export function sameFact(a: unknown, b: unknown): boolean {
  return canonical(a) === canonical(b);
}

/** The folder a team's directory belongs to, without the fields a newer
 * build may have saved beside it. Null while its worktree is being made. */
export function teamBindingOf(ws: Workspace, team: Team): TeamBinding | null {
  const target = teamTarget(ws, team);
  switch (target.kind) {
    case "main":
      return { kind: "main", folderId: target.folderId };
    case "linked": {
      const { folderId, path, registration } = target;
      return { kind: "linked", folderId, path, registration: { checkout: registration.checkout, admin: registration.admin } };
    }
    case "legacy":
      return { kind: "legacy" };
    case "pending":
      return null;
  }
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
  deck: Pick<DeckStore, "getSnapshot" | "revision" | "lifecycleRoots">;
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
  /** The deck carries its own revision. Plans and terminals name their
   * pane. Catalog, plugin and global geometry changes can affect all. */
  subscribe(global: () => void, process: (pane: string) => void, deck: () => void, resize: () => void): () => void;
}

export interface StartFactsOwner extends StartFactsPort {
  /** A replacement page must publish its own roots even if its local
   * counter has not reached the previous page's last set. */
  resumeAfter(taken: number): void;
  /** The newest set: made anew when anything it is made of moved. */
  current(): StartFacts;
  pane(id: string): StartPane | undefined;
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
  // Keep the addressable rows separate from a wire object already
  // handed to a handshake or a send. No full copy on a local read.
  const rows = new Map<string, StartPane>();
  let header: Omit<StartFacts, "panes" | "workspaces" | "seq"> | undefined;
  let previous: DeckState | undefined;
  let made: StartFacts | undefined;
  let seq = 0;
  let global = true;
  let resize = true;
  const processes = new Set<string>();
  const listeners = new Set<() => void>();
  const changed = () => { for (const listener of listeners) listener(); };
  const unsubscribe = sources.subscribe(
    () => { global = true; changed(); },
    (pane) => { processes.add(pane); changed(); },
    changed,
    () => { resize = true; changed(); },
  );

  /** `pane`'s versions as its inputs stand now. */
  function versioned(ws: Workspace, pane: Pane, conversation: SessionKey | null, cwd: string | null, plugin: string, measure: boolean): Versions {
    // The address and the role at that address identify the assignment.
    // Editing its charter affects the next build without invalidating this one.
    const { teamId, role, roleId } = pane.team;
    const built = canonical([
      ws.id, ws.instance, teamId, role, roleId, pane.agentType,
      plugin, pane.yolo ?? null, pane.modelChoice ?? null, remoteEndpointOf(pane),
    ]);
    const restKey = canonical([built, cwd, paneBranch(ws, pane) ?? null]);
    const inputKey = canonical([restKey, conversation]);
    const placeless = canonical([built, conversation]);
    const was = versions.get(pane.id);
    const sizeKey = !was || measure ? sources.sizeKey(ws, pane) : was.sizeKey;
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

  function processOf(id: string) {
    return { plan: sources.planOf(id), slot: slotOf(sources.slot(id), sources.opened(id)) };
  }

  // A new deck only announces a revision. Compare membership once per
  // team, in deck order. A move changes both its old and its new frame.
  function changedFrames(deck: DeckState, ws: Workspace, before: Workspace | undefined) {
    const changed = new Map<string, boolean>();
    const oldView = previous?.viewByWs[ws.id];
    const view = deck.viewByWs[ws.id];
    const layout = oldView?.focus !== view?.focus || oldView?.minimized !== view?.minimized
      || oldView?.suspendedTray !== view?.suspendedTray;
    return (team: string) => {
      if (!before || layout) return true;
      if (before.panes === ws.panes) return false;
      const known = changed.get(team);
      if (known !== undefined) return known;
      const old = membersOf(before, team);
      const now = membersOf(ws, team);
      const moved = old.length !== now.length || old.some((pane, i) => pane.id !== now[i].id);
      changed.set(team, moved);
      return moved;
    };
  }

  function rebuild(all: boolean, resized: boolean, deckRev: number): boolean {
    const deck = sources.deck.getSnapshot();
    const next = { deckRev, active: deck.activeId || null, catalogReady: sources.catalogReady(), contextReady: sources.contextReady() };
    let moved = !header || !sameFact(header, next);
    const agents = sources.agents();
    const plugins = new Map<string, string>();
    const prior = new Map(previous?.workspaces.map((ws) => [ws.id, ws]));
    const retained = new Set<string>();
    for (const ws of deck.workspaces) {
      const before = prior.get(ws.id);
      const measure = changedFrames(deck, ws, before);
      for (const pane of ws.panes) {
        retained.add(pane.id);
        if (!all && !resized && ws === before && !measure(pane.team.teamId) && !processes.has(pane.id)) continue;
        const conversation = conversationOf(pane);
        const cwd = paneExecutionCwd(ws, pane);
        const agent = pane.agentType;
        let plugin = plugins.get(agent);
        if (plugin === undefined) {
          plugin = canonical(sources.planInputs(agent) ?? null);
          plugins.set(agent, plugin);
        }
        const { input, sizeEpoch } = versioned(ws, pane, conversation, cwd, plugin, resized || measure(pane.team.teamId));
        const fact: StartPane = {
          workspace: ws.id, instance: ws.instance, team: pane.team.teamId, agent,
          ...(pane.team.assignmentUuid !== undefined && { assignmentUuid: pane.team.assignmentUuid }),
          available: agents.has(agent), supportsResume: agents.get(agent)?.supportsResume ?? false,
          remote: remoteEndpointOf(pane) !== null, cwd, idle: startIdleOf(pane.idle),
          conversation, bound: pane.session !== undefined, choice: pane.modelChoice ?? null, input, sizeEpoch, ...processOf(pane.id),
        };
        // A changed deck revision alone already advances the set number.
        if (!moved && !sameFact(rows.get(pane.id), fact)) moved = true;
        rows.set(pane.id, fact);
      }
    }
    for (const id of rows.keys()) {
      if (!retained.has(id)) {
        rows.delete(id);
        versions.delete(id);
        clearings.delete(id);
        moved = true;
      }
    }
    previous = deck;
    header = next;
    return moved;
  }

  function refresh(): void {
    const revision = sources.deck.revision();
    let moved = false;
    try {
      if (global || resize || header?.deckRev !== revision) {
        const all = global;
        const resized = resize;
        global = resize = false;
        moved = rebuild(all, resized, revision);
      } else {
        for (const id of processes) {
          const row = rows.get(id);
          if (!row) continue;
          const { plan, slot } = processOf(id);
          if (sameFact(row.plan, plan) && sameFact(row.slot, slot)) continue;
          rows.set(id, { ...row, plan, slot });
          moved = true;
        }
      }
    } catch (error) {
      // Some rows may already have moved. Force a complete publication
      // on retry even if those rows compare equal the second time.
      header = undefined;
      global = resize = true;
      throw error;
    }
    processes.clear();
    if (moved) {
      seq += 1;
      made = undefined;
    }
  }

  function pane(id: string) {
    refresh();
    return rows.get(id);
  }

  return {
    resumeAfter(taken) {
      refresh();
      if (seq > taken) return;
      // StartFacts.seq is a u32 on the wire.
      if (taken >= 0xffff_ffff) throw new RangeError("Lifecycle start facts sequence exhausted");
      seq = taken + 1;
      made = undefined;
      changed();
    },
    current() {
      refresh();
      if (!header) throw new Error("Missing start facts");
      return made ??= {
        ...header,
        seq,
        workspaces: Object.fromEntries(sources.deck.lifecycleRoots()),
        panes: Object.fromEntries(rows),
      };
    },
    pane,
    seq() { refresh(); return seq; },
    names(target) {
      const fact = pane(target.pane);
      return fact !== undefined && fact.workspace === target.workspace && fact.instance === target.instance && fact.input === target.input;
    },
    localCwd(id) {
      const fact = pane(id);
      return fact && !fact.remote ? fact.cwd : null;
    },
    sizeEpoch: (id) => pane(id)?.sizeEpoch ?? null,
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
  /** Begin before the first acknowledgement. A handshake has already
   * sent its set, a page joining a live machine still owes one. */
  first?: { kind: "handshake"; seq: number } | { kind: "resume" };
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

  function retry(waitMs: number) {
    return setTimeout(() => {
      out = null;
      if (!disposed) pass(Math.min(waitMs * 2, backoff.maxMs));
    }, waitMs);
  }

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
        sent.timer = retry(waitMs);
      });
  }

  /** The newest set, out unless the machine took it — one at a time. */
  function pass(waitMs = backoff.firstMs): void {
    queued = false;
    if (disposed) return;
    const taken = deps.taken();
    if (taken === null && !deps.first) return;
    if (out && taken !== null && taken >= out.seq) {
      if (out.timer) clearTimeout(out.timer);
      out = null;
    }
    if (out || flying) return;
    // A snapshot can just acknowledge an earlier send. Reading seq
    // doesn't materialize a new wire payload when nothing moved.
    if (taken === null || deps.facts.seq() > taken) send(deps.facts.current(), waitMs);
  }

  // Changes close together make one set.
  const unsubscribe = deps.subscribe(() => {
    if (queued || disposed) return;
    queued = true;
    queueMicrotask(() => pass());
  });
  if (deps.first?.kind === "handshake") {
    out = { seq: deps.first.seq, timer: retry(backoff.firstMs) };
  }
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
