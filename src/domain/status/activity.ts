import type { AgentStatusEvent, StatusWaitReason } from "@keepdeck/plugin-api";

/**
 * What a pane's agent is DOING right now — the fold of its turn-lifecycle
 * edges. Deliberately not part of [`PaneBody`]: that one answers "is there
 * a process / what does the body show", this one "what is the live process
 * up to". A rate-limited turn leaves the process alive and the body on
 * `terminal` — conflating the two is the run-vs-stopped mistake again.
 *
 * Runtime-only, like `pane.head`: never serialized. A persisted "working"
 * would resurrect next launch as a claim about a process that no longer
 * exists.
 *
 * Timestamps are unix milliseconds — receipt time for hook edges, the
 * marker's own source time for tail-recovered markers. Staleness is a
 * property of the EDGE STREAM, not of one edge kind, and the guards below
 * come in two flavors, each catching what the other cannot:
 *
 * - The TIME compare (`at < since`) catches only slow-channel edges — a
 *   tail marker trails the hook lane by up to a poll interval and carries
 *   its own honest time. Hook edges are stamped at receipt, by a clock the
 *   tracker keeps from running backwards (the wall clock does step back —
 *   `receivedNow`), so their `at` is monotonic in processing order and the
 *   compare is inert for them; it becomes load-bearing for `waiting` too
 *   the moment any lane mints a wait with a source time.
 * - The STATE absorbs (done/failed stand) catch reordered HOOK envelopes,
 *   which a receipt-stamped time cannot see its own reordering in.
 *
 * Only a fresh `turn-start` wins unconditionally — it is the one edge that
 * says a NEW turn began, so nothing the old one left behind may survive it.
 *
 * Two states have no turn behind them — CALM ([`isCalm`]): the agent is up
 * and nothing is running. They are what a pane reads before its first turn,
 * and again when its agent changes conversations (task-570).
 */
export type PaneActivity =
  /** The pane's agent process is up, and its agent has said nothing yet —
   * no turn, and no word that it sits at its prompt. Minted by the host
   * from what it SEES ([`processStarted`], [`acrossSessionChange`]), never
   * by a plugin, and it claims nothing about the agent: every edge folds
   * over it as over silence. `since` is when the host saw it — the process
   * coming up, or the conversation changing. */
  | { state: "started"; since: number }
  /** The agent said it is at its prompt with nothing running: a
   * conversation began or was taken up (claude's and kimi's SessionStart,
   * opencode's plugin load). `since` is when it said so, and an edge
   * stamped before that belongs to before it. */
  | { state: "ready"; since: number }
  /** A turn is running. `since` is when THIS running phase began — a wait
   * that resolves starts a new phase, so the age answers "how long since
   * you could have walked away". */
  | { state: "working"; since: number }
  /** The turn is blocked on the user. */
  | { state: "waiting"; since: number; reason: StatusWaitReason }
  /** The last turn is over. `interrupted` says whether it ran to the end:
   * false when the turn completed, true when it stopped short — the user's
   * Esc, or a failure retired by a context rebuild. The card reads
   * differently ("Done" vs "Interrupted"). The flag stays a boolean because
   * nothing reads the CAUSE: both surfaces that branch on it want the same
   * answer for every way a turn stops short. */
  | { state: "done"; at: number; interrupted: boolean }
  /** The last turn died on an API error. `error` is the CLI's typed reason
   * (`rate_limit`, `authentication_failed`, …), `detail` its prose. */
  | ({ state: "failed" } & Omit<TurnFailure, "kind">);

type TurnFailure = Extract<AgentStatusEvent, { kind: "turn-failed" }>;

function failedActivity(event: TurnFailure, at = event.at): PaneActivity {
  return {
    state: "failed", at, error: event.error,
    ...(event.providerCode !== undefined ? { providerCode: event.providerCode } : {}),
    ...(event.httpStatus !== undefined ? { httpStatus: event.httpStatus } : {}),
    ...(event.detail !== undefined ? { detail: event.detail } : {}),
  };
}

/**
 * The pane's whole status-lane state: what the agent is DOING, plus the
 * agent turns running alongside the main thread.
 *
 * `openAgentTurns` is bookkeeping, never displayed. It exists because the
 * payload that reports in-flight work cannot answer "is this one busy right
 * now": claude lists a teammate as `running` for as long as the team lives,
 * idle or not. A bracket around each agent's own turn can answer it, and the
 * one question it settles is whether a closing turn is an ENDING.
 *
 * "Nothing known" is the absence of the pane, which the tracker's map
 * already models: no process the deck has seen come up, or an agent with no
 * status voice. A live process whose agent has said nothing is `started` —
 * a fact the host saw, not a report. Keeping "nothing known" unrepresentable
 * is what lets the published snapshot be the full roster rather than a
 * filtered view of one.
 */
export interface PaneStatus {
  /** Lower bound for evidence arriving after the terminal already ended
   * this turn. A wait or resume only changes the phase clock. */
  readonly turnStartedAt?: number;
  readonly activity: PaneActivity;
  /** Agent turns open right now, by the CLI's own agent id. */
  readonly openAgentTurns: ReadonlySet<string>;
  /** When the main turn closed while an agent turn was still open, and so
   * did not end. The outcome is preserved, including a main-only interrupt.
   * Replayed as the ending once the last one closes: without
   * it the close of the final agent turn settles nothing and the pane keeps
   * reporting "working" with no edge left to finish it. */
  readonly heldEnd: Extract<AgentStatusEvent, { kind: "turn-end" | "interrupted" }> | null;
}

const NO_TURNS: ReadonlySet<string> = new Set();

/** The two activities with no turn behind them. */
type CalmActivity = Extract<PaneActivity, { state: "started" | "ready" }>;

/** Whether the agent is up with nothing running — no turn known, and none
 * recorded as just over. The one test for "no phase out of nothing"
 * ([`answerResolves`]) and for "fold as over silence" ([`reduceStatus`]). */
export function isCalm(activity: PaneActivity): activity is CalmActivity {
  return activity.state === "started" || activity.state === "ready";
}

/** A pane holding nothing but a calm state: no brackets, no held ending. */
function calmStatus(activity: CalmActivity): PaneStatus {
  return { activity, openAgentTurns: NO_TURNS, heldEnd: null };
}

/**
 * The pane once the host sees its agent's process come up: `started`, unless
 * the agent already spoke — a hook can beat the spawn's own settling, and
 * the agent's word outranks the host's sighting. The caller asks only for a
 * pane whose agent has a status voice: `started` promises that a turn, when
 * one comes, will say so.
 */
export function processStarted(current: PaneStatus | null, at: number): PaneStatus {
  return current ?? calmStatus({ state: "started", since: at });
}

/**
 * The pane once its agent changes conversations — `/clear`, `/new`, a
 * session picked inside the CLI, a rollout born at a prompt.
 *
 * A conversation changes AT THE PROMPT: claude's and kimi's are local
 * commands, and a rollout born with its first prompt (codex) is a turn that
 * announces itself. So `ready` carries over: it is as true of the new
 * conversation as of the old, and when it raced ahead of the binding it IS
 * the new one's. A pane whose last turn had ended — `done`, `failed` — was
 * at that same prompt, and is `ready` from the change: codex says it is up
 * once per process and never again, so a `/resume` picked while idle would
 * otherwise leave it reading `started` at a live prompt, a pane the deck
 * types nothing into ([`mayWakeFor`]).
 *
 * Everything else was the old conversation's — its turn, its ending, its
 * failure, the brackets of its agents: last generation's telemetry, which
 * must not survive into this one (a `/clear` once left a pane wearing the
 * dead conversation's "Rate limited"). A pane caught in a turn or on a
 * prompt reads `started` until the new conversation speaks.
 *
 * A pane nothing was known about stays unknown: no status voice, no claim.
 */
export function acrossSessionChange(
  current: PaneStatus | null,
  at: number,
): PaneStatus | null {
  if (current === null) return null;
  switch (current.activity.state) {
    case "ready":
      return calmStatus(current.activity);
    case "done":
    case "failed":
      return calmStatus({ state: "ready", since: at });
    default:
      return calmStatus({ state: "started", since: at });
  }
}

/** Whether an edge the agent sent BEFORE it changed conversations, and the
 * deck settled after, may still land — [`acrossSessionChange`]'s rule for a
 * held report: only `ready`, which the change leaves true. */
export function survivesSessionChange(edge: AgentStatusEvent): boolean {
  return edge.kind === "ready";
}

/** The edges that describe the pane's own turn. The agent-turn brackets are
 * NOT among them: they carry no claim about what the pane is doing, and
 * folding them as if they did is how a close would mint a phase out of
 * nothing. [`reduceStatus`] routes them to the set instead, and this type
 * is what keeps that routing from being optional. Not exported — the fold
 * that ships is [`reduceStatus`], and publishing "the inner reducer refuses
 * three members of AgentStatusEvent" would invite a second such alias
 * instead of a fix to the union. */
type ActivityEdge = Exclude<
  AgentStatusEvent,
  | { kind: "agent-turn-start" }
  | { kind: "agent-turn-end" }
  | { kind: "agent-turns-cleared" }
  | { kind: "permission-mode" }
>;

/** Whether an edge is one of the bracket kinds — the routing [`ActivityEdge`]
 * makes mandatory, in the one place that performs it. */
function isAgentTurnEdge(
  event: AgentStatusEvent,
): event is Exclude<AgentStatusEvent, ActivityEdge> {
  return (
    event.kind === "agent-turn-start" ||
    event.kind === "agent-turn-end" ||
    event.kind === "agent-turns-cleared"
  );
}

/** Whether an edge claims the turn is OVER. These are the ones a staleness
 * verdict has to gate, because they are the ones with consequences beyond
 * the activity itself. */
function isEnding(event: AgentStatusEvent): boolean {
  return (
    event.kind === "turn-end" ||
    event.kind === "interrupted" ||
    event.kind === "turn-failed"
  );
}

/** A turn-ending edge must not corrupt the state it lands on. Two
 * orderings, one rule: an edge after the turn already ENDED is the old
 * turn's echo (re-labelling a completed turn would be false), and an edge
 * whose own time predates the current phase belongs to the turn BEFORE
 * that phase — the hook lane is near-instant, so a user who ends a turn
 * and re-prompts within a poll interval has a running turn a trailing
 * marker must not end.
 *
 * The predicate exists so `return current` type-checks non-null in the
 * true branch. CAVEAT for the next editor: TypeScript narrows the FALSE
 * branch to `null` — a lie (a fresh working/waiting reaches it too) —
 * so never read `current` after a false result; mint a new object.
 *
 * SECOND CAVEAT, and the one with reach: `failed` absorbing here is what
 * keeps a failed pane from ever carrying a held ending, because the only
 * edge that arms one is a `turn-end` this block swallows. `reduceHeldEnd`
 * relies on that — it has no `context-compacted` arm, since a compaction
 * reaches it only on a failed pane, where the held ending is already null.
 * Weaken this to `done` alone and the sequence turn-start, agent-turn-start,
 * turn-failed, agent-turn-start, turn-end mints `failed` with a live held
 * ending, which that missing arm would then drop. */
function endedTurnStands(
  current: PaneActivity | null,
  at: number,
): current is PaneActivity {
  if (current?.state === "done" || current?.state === "failed") return true;
  return (
    (current?.state === "working" || current?.state === "waiting") &&
    at < current.since
  );
}

/**
 * Fold one edge into the pane's whole status state — the activity, plus the
 * helper turns open behind it.
 *
 * The one decision this layer owns: **a turn that closes while an agent turn
 * is still open did not end** — it is HELD, and the ending lands when the
 * last one closes. The plugin cannot make that call: its normalizer is pure,
 * it sees one payload at a time, and the payload that ends a turn does not
 * say whether the agents it lists are busy or merely alive. The bracket is a
 * property of the edge STREAM, so it is folded here, the way staleness is.
 *
 * TWO SURFACES ANSWER "IS THIS CLOSE AN ENDING", and they are a disjunction,
 * never a contradiction — whichever says "not yet" wins. The plugin's
 * `SELF_WAKING` reads the CLI's own list of in-flight work and covers the
 * kinds that have no bracket (a workflow, an MCP monitor, and a subagent
 * that is queued but has not started); this covers the kinds the list cannot
 * judge, teammates above all. Their DEFAULTS differ on purpose and each is
 * argued at its own site: an unknown task kind ends the turn, an unclosed
 * bracket holds it. Change one and read the other — see `SELF_WAKING` in
 * plugins/claude/src/status.ts.
 *
 * `turn-start` deliberately does NOT release the brackets: a background agent
 * outlives the turn that spawned it, which is the whole reason this exists.
 * Whole-loop `interrupted` and `turn-failed` DO — a main-only interruption
 * leaves independent work alive. See [`reduceOpenTurns`].
 */
export function reduceStatus(
  current: PaneStatus | null,
  event: AgentStatusEvent,
): PaneStatus | null {
  // The mode an agent runs in says nothing about what it is doing: the
  // edge is the mode's own fold ([`reduceMode`]), never a phase here.
  if (event.kind === "permission-mode") return current;
  // The terminal can report a generic error before the adapter identifies
  // the failed request. Keep the original ending and all bracket bookkeeping.
  if (event.kind === "turn-failed" && event.error !== "unknown" &&
      current?.activity.state === "failed" && current.activity.error === "unknown" &&
      current.turnStartedAt !== undefined && event.at >= current.turnStartedAt) {
    return { ...current, activity: failedActivity(event, current.activity.at) };
  }
  if (current !== null && isCalm(current.activity)) {
    return reduceCalm(current, current.activity, event);
  }
  if (event.kind === "turn-observed" && current !== null) {
    const activity = current.activity;
    const phaseAt = "since" in activity ? activity.since : activity.at;
    const latest = Math.max(phaseAt, current.heldEnd?.at ?? -Infinity);
    // Guard the WHOLE fold: an old observation must not release a held end.
    // Equal millisecond stamps still have file order: a new execution can
    // follow ANY ending in that millisecond, including background work
    // waking its parent after a normal completion. A live phase still wins
    // ties, so a delayed start cannot erase a newer wait.
    const followsEnding = current.heldEnd !== null ||
      activity.state === "done" || activity.state === "failed";
    if (event.at < latest || (event.at === latest && !followsEnding)) return current;
  }
  if (isAgentTurnEdge(event)) {
    const open = reduceOpenTurns(current?.openAgentTurns ?? NO_TURNS, event);
    if (current === null) {
      // Nothing reported for this pane yet — attaching mid-session, or the
      // first edge after a clear. An agent STARTING is honest evidence that
      // the session is working; one ending is evidence of nothing, and a
      // pane that has told us nothing is not thereby done.
      if (open.size === 0) return null;
      return {
        activity: { state: "working", since: event.at },
        openAgentTurns: open,
        heldEnd: null,
      };
    }
    if (open === current.openAgentTurns) return current;
    if (open.size > 0 || current.heldEnd === null) {
      return { ...current, openAgentTurns: open };
    }
    // The last one closed, and the main turn had already closed behind it.
    // Replay that ending NOW rather than at its original instant: the turn
    // is over when the last thing running stopped, which is also the moment
    // the user can act on. Nothing else is coming to settle it.
    return {
      activity: reduceActivity(current.activity, {
        ...current.heldEnd,
        at: event.at,
      }),
      openAgentTurns: open,
      heldEnd: null,
    };
  }

  // An ending the activity fold would ABSORB did not happen, so it changes
  // NOTHING — not the brackets, not the held ending. This has to be asked
  // before any of them is computed, because the two failures it prevents
  // both come from a side effect outliving the edge that caused it:
  //
  // - A stale `interrupted` (the tailer stamps markers with their own time,
  //   so one can arrive after a new turn began) would release every bracket
  //   and drop the held ending while leaving the turn running — and nothing
  //   would be left that could ever finish the pane.
  // - A stale `turn-end` would arm a held ending for a turn that had already
  //   closed, which the next bracket close then replays as a fresh "done"
  //   over a turn still in flight.
  //
  // Absorbing is the fold's own verdict, so it is asked with the fold's own
  // predicate rather than a second copy of the rule.
  if (
    current !== null &&
    isEnding(event) &&
    (endedTurnStands(current.activity, event.at) ||
      (current.heldEnd !== null && event.at < current.heldEnd.at))
  ) {
    return current;
  }

  // A context rebuild retires a recorded FAILURE and touches nothing else.
  // "Nothing else" includes the absence of a status: a pane that has
  // reported nothing is left unheard-of rather than carded, on an edge that
  // makes no claim about a turn. That is the same rule as leaving a running
  // or finished pane alone, so it is written once, here — the fold below
  // cannot spell "no status at all", and splitting the rule across the two
  // would give one decision two homes that can disagree.
  //
  // Position is load-bearing in one direction only: BEFORE the bookkeeping,
  // so an edge that changes nothing cannot disturb the bracket set or the
  // held ending. It is independent of the ending-absorb block above, which
  // gates only `isEnding` kinds.
  //
  // A rebuild older than the failure retires nothing: read from a store, it
  // can arrive after the failure of the request that followed it.
  if (
    event.kind === "context-compacted" &&
    (current?.activity.state !== "failed" || event.at < current.activity.at)
  ) {
    return current;
  }

  const open = reduceOpenTurns(current?.openAgentTurns ?? NO_TURNS, event);
  const holds = open.size > 0 && (
    event.kind === "turn-end" || (event.kind === "interrupted" && event.scope === "main")
  );
  const settled: ActivityEdge = holds ? { kind: "parked", at: event.at } : event;
  const activity = reduceActivity(current?.activity ?? null, settled);
  const heldEnd = reduceHeldEnd(current?.heldEnd ?? null, event, holds);
  if (
    current !== null &&
    activity === current.activity &&
    open === current.openAgentTurns &&
    heldEnd === current.heldEnd
  ) {
    return current;
  }
  const turnStartedAt = event.kind === "turn-start" || event.kind === "turn-observed"
    ? event.at : current?.turnStartedAt;
  return { activity, openAgentTurns: open, heldEnd, turnStartedAt };
}

/**
 * Fold one edge into a pane that is up with nothing running.
 *
 * A calm state contradicts no edge: it says only that no turn is known. So
 * an edge folds as it would over silence — a turn starting is working, a
 * wait is waiting, an agent turn opening is in-flight work, an ending is an
 * ending — and where it settles nothing (an agent turn closing, a
 * compaction) the calm state stands.
 *
 * Two things the silence does not have. A `ready` is a phase the agent
 * itself stated, so an edge stamped before it belongs to before it — a
 * store's late marker of the conversation it left — and only a fresh
 * `turn-start` wins over that, as it wins everywhere. And a `ready` said
 * again keeps its phase start and identity: opencode loads its plugin twice,
 * and the second load is the same prompt, not a new one.
 */
function reduceCalm(
  current: PaneStatus,
  calm: CalmActivity,
  event: AgentStatusEvent,
): PaneStatus {
  if (event.kind === "ready") {
    return calm.state === "ready" ? current : calmStatus({ state: "ready", since: event.at });
  }
  if (calm.state === "ready" && event.kind !== "turn-start" && event.at < calm.since) {
    return current;
  }
  return reduceStatus(null, event) ?? current;
}

/** The open-bracket set. Returns the SAME set when nothing moved, so an
 * edge that changes nothing survives as an identity all the way out. */
function reduceOpenTurns(
  open: ReadonlySet<string>,
  event: AgentStatusEvent,
): ReadonlySet<string> {
  switch (event.kind) {
    case "turn-end": {
      if (!event.liveAgentIds) return open;
      const live = new Set(event.liveAgentIds);
      const next = new Set([...open].filter((id) => live.has(id)));
      return next.size === open.size ? open : next;
    }
    case "agent-turn-start":
      if (open.has(event.id)) return open;
      return new Set(open).add(event.id);
    case "agent-turn-end": {
      if (!open.has(event.id)) return open;
      const next = new Set(open);
      next.delete(event.id);
      return next;
    }
    case "agent-turns-cleared":
    // These end the whole loop or explicitly retire unaccountable brackets.
    // A main-only interruption is different: independently running agents
    // still close on their own lifecycle events (live-verified on Claude).
    case "turn-failed":
      return open.size === 0 ? open : NO_TURNS;
    case "interrupted":
      return event.scope === "main" || open.size === 0 ? open : NO_TURNS;
    default:
      return open;
  }
}

/** The ending an open agent turn is holding back. Set when a `turn-end`
 * lands on open brackets; SURVIVES the edges that neither start nor end a
 * turn, because a wait raised or resolved by the work still running does
 * not un-close the main thread; dropped by anything that starts a new turn
 * or ends this one for real. */
function reduceHeldEnd(
  held: PaneStatus["heldEnd"],
  event: ActivityEdge,
  holds: boolean,
): PaneStatus["heldEnd"] {
  if (holds && (event.kind === "turn-end" || event.kind === "interrupted")) return event;
  switch (event.kind) {
    case "waiting":
    case "resumed":
    case "parked":
    // A ready never lands on the turn a held ending belongs to (the fold
    // absorbs it there); it must not drop the ending on its way through.
    case "ready":
      return held;
    default:
      return null;
  }
}

/**
 * Whether the USER's own answer may be folded into this activity at all.
 *
 * This decides ONE thing the fold below cannot: an answer must not start a
 * phase out of nothing. A `resumed` from an agent's report legitimately does
 * — a tool completed, so something IS running — but at a pane nobody has
 * reported on, a keystroke is just someone typing at a shell, and minting
 * "Working" there would advertise a turn that is not happening. The same
 * holds at a calm pane ([`isCalm`]): an agent up at its prompt is being
 * typed at, and what it is typed is a prompt, which reports itself.
 *
 * A question also refuses keystrokes: only its tool/interaction result says
 * the whole answer was submitted. WHICH activities a resume actually moves stays the fold's own call, so
 * that rule keeps its single home: a wait becomes working, and a running or
 * finished turn absorbs the edge unchanged. Re-stating any of that here
 * would be a second copy to keep in step.
 */
export function answerResolves(activity: PaneActivity | null): boolean {
  // Typing part of a free-text answer is not submitting it. Questions have
  // an authoritative tool/interaction resolution; keep waiting until that.
  return activity !== null && !isCalm(activity) &&
    !(activity.state === "waiting" && activity.reason === "question");
}

/**
 * Fold one edge into the pane's activity — the INNER fold, private to this
 * module: [`reduceStatus`] is the entry point, and reaching past it silently
 * ignores the agent-turn brackets. Pure; ordering discipline for
 * IDENTITY (stale tokens, dead panes, replays) belongs to the tracker
 * feeding this — but ordering discipline for TIME lives here, because
 * edges arrive on two channels (near-instant hooks, a polling tailer) and
 * even one channel can reorder within a tick. Returning `current`
 * UNCHANGED is load-bearing: the tracker drops identical results without
 * an emit, so an absorbed edge never re-renders or re-announces.
 */
function reduceActivity(
  current: PaneActivity | null,
  event: ActivityEdge,
): PaneActivity {
  switch (event.kind) {
    case "turn-observed": // Source-time staleness was checked before bookkeeping.
    case "turn-start":
      // A new turn trumps whatever the old one left behind. NOT only the
      // user's own prompt: a CLI also injects a turn of its own accord —
      // finished background work waking the session, a scheduled fire — and
      // that is a new turn too, so the phase restarts with it. (claude
      // stamps the difference in `UserPromptSubmit.source`, but the field is
      // vendor-internal and absent from the payloads we receive.)
      return { state: "working", since: event.at };
    case "waiting":
      // A wait can only park a RUNNING turn. After done/failed the edge is
      // an echo (claude's idle nudge fires up to seconds late and can
      // trail the Stop that already ended the turn) — a wait it reports
      // has nothing left to resolve it.
      if (current?.state === "done" || current?.state === "failed") {
        return current;
      }
      // The slow-channel time guard, inert for hook waits (receipt-stamped)
      // but armed the day a tail-recovered wait exists — same rule as the
      // ending edges: an edge older than the phase belongs to before it.
      if (
        (current?.state === "working" || current?.state === "waiting") &&
        event.at < current.since
      ) {
        return current;
      }
      // A re-asserted wait is the SAME question: keep the phase start (the
      // tooltip's age must not reset on every nudge) and the identity (no
      // re-announce). A different reason is a new question — fresh phase.
      if (current?.state === "waiting" && current.reason === event.reason) {
        return current;
      }
      return { state: "waiting", since: event.at, reason: event.reason };
    case "resumed":
      if (current?.state === "waiting" && (event.at < current.since ||
        (event.reason !== undefined && event.reason !== current.reason))) return current;
      // A resolution resolves a WAIT. Mid-turn it is a no-op (a tool
      // completing while working proves nothing new), and after done or
      // failed it is the answered prompt's echo — resurrecting a turn the
      // CLI already closed would advertise a run that isn't happening.
      if (current?.state === "waiting" || current === null) {
        return { state: "working", since: event.at };
      }
      return current;
    case "parked":
      // The turn did not end, so nothing about the CURRENT phase changes:
      // a running turn keeps running (and keeps its age — the work never
      // stopped), and a standing wait STANDS, because the thing still
      // running is exactly what may be asking. Parking resolves nothing.
      //
      // KNOWN IMPRECISION, deliberately kept. While the main thread idles
      // behind background work, claude's nudge can re-raise a wait and any
      // agent's tool completion can clear it, so an approval prompt may
      // flicker for the length of the run. Recording the parked stretch and
      // suppressing waits inside it was tried and is WORSE: a
      // `permission_prompt` means claude has a dialog UP that the user CAN
      // answer, and silence there strands the very work the parking
      // protects — with nothing left to end the window. A flicker is
      // recoverable; silence is not. A real fix needs the wait to name its
      // raiser, which needs data claude does not give us.
      //
      // After done/failed it is an echo of a turn already closed, absorbed
      // like every other late edge. The one thing it settles is a pane with
      // no activity yet — attaching mid-session, or the first edge after a
      // clear — where in-flight work is honestly "working".
      return current ?? { state: "working", since: event.at };
    case "turn-end":
      if (endedTurnStands(current, event.at)) return current;
      return { state: "done", at: event.at, interrupted: false };
    case "interrupted":
      if (endedTurnStands(current, event.at)) return current;
      return { state: "done", at: event.at, interrupted: true };
    case "turn-failed":
      if (endedTurnStands(current, event.at)) return current;
      return failedActivity(event);
    case "ready":
      // Reached only over silence or a turn: a calm pane is [`reduceCalm`]'s.
      // A ready never ends a turn — the turn's own ending says when it is
      // over, and opencode's plugin can finish loading after a prompt given
      // at spawn has started one. After a finished turn it is the next
      // conversation's (`/clear` once the turn is done) — or the same one
      // taken up again (kimi's `/reload`, an opencode plugin reload), the
      // agent at its prompt either way, and the turn's notification stands —
      // unless it is stamped before that turn ended.
      if (current === null) return { state: "ready", since: event.at };
      if ((current.state === "done" || current.state === "failed") && event.at >= current.at) {
        return { state: "ready", since: event.at };
      }
      return current;
    case "context-compacted":
      // Reached ONLY for a `failed` activity: [`reduceStatus`] returns the
      // pane untouched for every other state, absence included, so there is
      // no second answer to keep in step here.
      //
      // This is the only escape from `failed` besides a new turn. Like
      // `turn-start`, it does not read WHICH failure it retires — a
      // recorded failure describes a turn that is over, and if its cause is
      // still live the next turn fails again and says so. `interrupted`
      // because the turn ended without completing, which is what happened;
      // the tone is the neutral one, so the pane stops shouting about
      // something the user has already acted on.
      return { state: "done", at: event.at, interrupted: true };
  }
}

/**
 * What one turn-ending edge did to a pane — the question a log line has to
 * answer when a pane keeps saying "working" after its agent finished. Asked
 * of the fold's own result rather than re-deriving its rules: the fold
 * decides, this only names what it decided.
 *
 * - `ended` — the turn is over (or a failure was recorded).
 * - `held` — the main turn closed, but agent turns are still open behind it;
 *   the ending lands when the last one closes.
 * - `refused` — the fold absorbed it, and why: the pane had already ended,
 *   or the edge is older than the running phase (or than an ending already
 *   held), so it belongs to a turn before this one.
 */
export type EndingVerdict =
  | { kind: "ended" }
  | { kind: "held"; open: number }
  | { kind: "refused"; reason: "already-ended" | "older-than-phase" | "older-than-held-end" };

/** `null` for an edge that does not claim the turn is over. */
export function endingVerdict(
  before: PaneStatus | null,
  event: AgentStatusEvent,
  after: PaneStatus | null,
): EndingVerdict | null {
  if (!isEnding(event)) return null;
  if (before !== null && after === before) {
    const activity = before.activity;
    if (activity.state === "done" || activity.state === "failed") {
      return { kind: "refused", reason: "already-ended" };
    }
    if (before.heldEnd !== null && event.at < before.heldEnd.at) {
      return { kind: "refused", reason: "older-than-held-end" };
    }
    return { kind: "refused", reason: "older-than-phase" };
  }
  if (after !== null && after.heldEnd !== null && after.activity === before?.activity) {
    return { kind: "held", open: after.openAgentTurns.size };
  }
  return { kind: "ended" };
}

/** A pane's activity as one word for a log line. */
export function activityWord(activity: PaneActivity | undefined): string {
  if (activity === undefined) return "none";
  if (activity.state === "done") return activity.interrupted ? "done (interrupted)" : "done";
  return activity.state;
}

/**
 * What a RECONCILE may do to a pane: the tail's replay of a store's latest
 * turn boundaries, sent when it armed (or re-read a rotated file) — the
 * only word left about a turn that ended before the deck was looking.
 *
 * It may END the turn the pane shows running, and nothing else:
 *
 * - only a pane that is `working` or `waiting` — a finished or silent pane
 *   is left alone (no "interrupted" badge on a session resumed from
 *   yesterday, no "working" for a turn long over);
 * - only the LAST ending of the batch, and only when nothing started after
 *   it (a turn start, an observed turn, an agent turn) — otherwise the
 *   latest turn the store records is still running;
 * - never a start, of any kind: a replay can end a turn, never begin one.
 *
 * The ending it picks still goes through the fold, whose staleness rule
 * refuses one older than the running phase — so a previous turn's end can
 * never close the turn running now.
 *
 * KNOWN EDGE, kept on purpose: a phase begun by a hook is stamped when the
 * deck RECEIVED it, while a store's ending carries the time the CLI wrote
 * it. A turn that ends within the hook's own delivery latency (a prompt
 * refused in milliseconds) therefore has an ending older than its phase,
 * and the fold refuses it. Matching the store's own prompt to the phase
 * would cover it; it is not done until a log shows it happening.
 */
export type ReconcileVerdict =
  | { kind: "end"; edge: AgentStatusEvent }
  | { kind: "skip"; reason: "pane-not-running" | "started-after" }
  | null;

export function reconcileVerdict(
  current: PaneStatus | null,
  events: readonly AgentStatusEvent[],
): ReconcileVerdict {
  let ending: AgentStatusEvent | null = null;
  let startedAfter = false;
  for (const event of events) {
    if (isEnding(event)) {
      ending = event;
      startedAfter = false;
    } else if (
      event.kind === "turn-start" ||
      event.kind === "turn-observed" ||
      event.kind === "agent-turn-start"
    ) {
      if (ending !== null) startedAfter = true;
    }
  }
  if (ending === null) return null;
  const state = current?.activity.state;
  const refines = state === "failed" && ending.kind === "turn-failed" && reduceStatus(current, ending) !== current;
  if (!refines && state !== "working" && state !== "waiting") return { kind: "skip", reason: "pane-not-running" };
  if (startedAfter) return { kind: "skip", reason: "started-after" };
  return { kind: "end", edge: ending };
}
