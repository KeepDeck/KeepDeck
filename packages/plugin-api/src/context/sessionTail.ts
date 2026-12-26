/**
 * What one record of an agent's OWN session store says about its pane, while
 * that store is still being written.
 *
 * The live sibling of [`SessionDialect`], and the split is the same one:
 * the host follows the file — polling it, holding the cursor, noticing it was
 * rewritten rather than appended to — and the plugin says what a record
 * MEANS. Neither half can be written by the other. The host knows transports
 * and has nowhere to name an agent; only the plugin knows that a claude
 * transcript records the user's Esc as a structured field on the record that
 * follows it.
 *
 * WHY THIS IS SEPARATE from the walking dialect rather than the same type:
 * a walk accumulates a conversation, so its step returns transcript entries
 * and its end flushes whatever is still held. Following a live store answers
 * a different question — what just happened to this pane — one record at a
 * time, with nothing to flush. Same principle, different work.
 *
 * WHAT IT IS FOR, today: the turn edges that reach the deck through no hook
 * at all. claude and codex push nothing when the user presses Esc, so their
 * transcript is the only witness — and the pane's whole idea of whether an
 * agent is working rests on that edge arriving. It used to be the HOST that
 * read `interruptedMessageId` out of a claude record and decided it meant an
 * interrupt; a plugin then translated the host's word back into the union
 * below. This lets the plugin read the record instead of the host's
 * paraphrase of it.
 */
import type { AgentStatusEvent } from "./status.ts";
import type { SessionFormat } from "./sessionRead.ts";

/** How to locate a live store and read its status records. */
export interface SessionTailDialect<Req, Item> {
  /** The transport this store speaks, and the record type it yields. */
  readonly format: SessionFormat<Req, Item>;

  /**
   * Which records are worth carrying out of the store at all, said as DATA
   * so the side that reads the bytes can apply it without understanding it.
   *
   * This is what keeps the follower cheap without teaching the reader a
   * format. Measured on real stores, a filter like this passes a few percent
   * of the bytes; without one, following a claude transcript would carry a
   * third of a gigabyte of message content to somebody who wants four
   * fields. The reader compares keys and copies the ones named — it cannot
   * tell an interrupt from a tool result, and does not need to.
   *
   * Deliberately two rules and no more. Equality and presence, joined by
   * "and", with no nesting and no "or": everything past that belongs in
   * [`read`], where a real language already exists. A descriptor that grows
   * conditions is a query language nobody voted for.
   *
   * A LIST, because a store answers with more than one shape: the numbers
   * arrive as one kind of record and the model that qualifies them as
   * another, and joining those into a single condition would need the `or`
   * this deliberately does not have. Tried in order, the FIRST match in
   * each lane carries: one record may qualify both usage and status without
   * either consumer stealing it from the other.
   */
  readonly watches: readonly TailWatch[];

  /**
   * The store to follow for a live pane, or null when this agent has none to
   * follow yet.
   *
   * Topology belongs here because it is the agent's, not the app's: one CLI
   * keeps a root transcript beside a directory of subagent files, another a
   * day-partitioned tree, a third a single wire log. A host that knew those
   * shapes would be a host that names agents, and every new file-fed CLI
   * would be an edit to it.
   *
   * ASYNC because finding a store can mean looking for it. An agent that
   * names its own file answers immediately; one that reports only a session
   * id has to be searched for, and that search is the plugin's — it is the
   * same walk its history browser already does over the same tree.
   */
  follow(pane: TailTarget): Promise<Req | null>;

  /**
   * What this record says about the pane's turn — or null, which is the
   * answer for the overwhelming majority of records in every store.
   *
   * The event is the host's closed union, so a dialect cannot report
   * something the deck has no meaning for, and cannot put a session's
   * contents on the app's bus by mistake: there is no field here to hold
   * them. `at` is the record's OWN instant when it carries one, because a
   * followed store is read up to a poll interval late and a marker stamped
   * with receipt time would outrank the turn it belongs behind.
   */
  read(record: Item): AgentStatusEvent | null;
}

/**
 * One condition on a record's field, named by a dotted path.
 *
 * The path arrived because a second store needed it and could not be
 * expressed without it: codex records an abort as `payload.type`, one level
 * down, so a descriptor that could only see top-level keys would have failed
 * for one of the two agents it exists to serve. It is traversal and nothing
 * more — still equality or presence, still joined by "and", still no `or`.
 * A condition this cannot say belongs in [`read`], where a real language
 * already exists.
 */
export interface RecordMatch {
  /** The field this clause is about: `type`, or `payload.type`. */
  readonly key: string;
  /** The exact string it must hold. Omit to ask only that it is there. */
  readonly equals?: string;
}

/**
 * What to carry out of a store, and what to leave in it.
 *
 * `keep` is the half that matters for more than cost: a record crosses as
 * the named fields and nothing else, so a store's contents cannot ride out
 * of it by accident. A dialect that never names a message field cannot leak
 * a message — not as a rule anyone has to remember, but because the field
 * was never copied.
 */
export interface TailWatch {
  /** Every clause must hold for the record to be carried. */
  readonly match: readonly RecordMatch[];
  /** Top-level keys to copy. Nothing else leaves the store. */
  readonly keep: readonly string[];
  /**
   * Which channel the carried record belongs on.
   *
   * Declared rather than derived, because deriving it would mean reading the
   * record — and the whole point of the descriptor is that the side applying
   * it does not. A store's records answer two different questions: what the
   * turn is doing, and what it cost. Nothing about a record's SHAPE says
   * which, so the dialect that named it says.
   *
   * A `status` record the host reads out of the file as it already was —
   * when it arms, or re-reads a rotated file — reaches the dialect as a
   * RECONCILE: the last record of each status watch, in file order, which
   * may only END a turn the deck still shows running, and never start one.
   * So a turn that ended before the tail armed still ends.
   */
  readonly lane: TailLane;
  /** Replay only the latest record of this watch to seed decoder context.
   * The host suppresses ALL activity edges from such a catch-up report.
   * For metadata (e.g. execution mode), never for old calls or endings. */
  readonly replayContext?: boolean;
  /**
   * A `calls` record that is no call but qualifies the calls after it — the
   * model codex's `turn_context` names for the turn, the real model id kimi's
   * `llm.request` carries.
   *
   * The host holds the latest such record of each file and attaches its
   * fields to every later `calls` record of the SAME file as their
   * `context` ([`carriedRecord`]), so a normalizer reading one call knows
   * what it ran on without keeping state of its own. A record that states no
   * time gets the first one after it too, as its `next`. Reading a file again
   * from `since`, the host first restores the last context record before
   * that point, so the first call read is qualified like any other.
   */
  readonly context?: true;
  /**
   * Of a `context` record: a name of its own. The host holds the latest one of
   * each name apart, and attaches its fields as `context.<name>`, beside
   * those of the record without a name. A row it matches is still there for
   * the watches that follow, and it is nobody's `next`.
   */
  readonly name?: string;
  /**
   * A `calls` record that names another store of the same session — a
   * subagent thread codex writes to a rollout of its own.
   *
   * Carried WHOLE when a file is read again, not from `since`: a subagent
   * spawned long ago may still be running, and its file is found only
   * through the record that named it. The normalizer answers its `links`.
   */
  readonly links?: true;
}

/** The three questions a session store answers. `status` moves the pane's
 * card and gates mail delivery; `usage` moves the pane's live numbers (its
 * context, its limits); `calls` are what the pane SPENT, booked into the
 * usage history one call at a time. They are separate because they fail
 * differently: a wrong status stops mail, a wrong gauge misinforms for a
 * moment, a wrong call misprices history.
 *
 * A `calls` record is carried EVERY time it is written — not the last of a
 * run, as a `usage` reading is — because each one is a call. Reading a file
 * again after a restart starts from where the ledger says it stopped, not
 * from the top, so a long transcript is not carried twice. */
export type TailLane = "status" | "usage" | "calls";

/**
 * The type a carried record travels under, on either lane.
 *
 * One name for every dialect, and one DEFINITION of that name: the reader
 * that stamps it and every plugin that recognizes it are agreeing on a wire
 * literal, and a literal agreed in four places is one rename away from a
 * plugin that silently stops seeing its own records.
 */
export const CARRIED_RECORD = "store.record";

/** What the host can tell a dialect about the pane it is following. Small on
 * purpose: a dialect that needs more than the session it was given is a
 * dialect reaching for the app's business. */
export interface TailTarget {
  /** The session id this pane's CLI reported for itself, when it has
   * reported one. A pane whose agent has not spoken yet has none. */
  readonly sessionId: string | null;
  /** The store this pane's CLI named for itself, when its reporter says so.
   *
   * Present for an agent that tells the deck where it writes; absent for one
   * that does not, and then finding the store is the dialect's own work —
   * which is the point of asking the dialect rather than deriving a path in
   * the host. A path that arrives here was REPORTED, so it needs no rule
   * about slugs or day-partitioned trees to reconstruct. */
  readonly store: string | null;
  /** The directory the pane's process runs in. Some stores are addressed by
   * the working directory rather than by a session id. */
  readonly cwd: string | null;
}
