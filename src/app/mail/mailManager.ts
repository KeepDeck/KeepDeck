/**
 * The owner of live mail state — one per app, outside React, the sibling of
 * `paneUsage` and `agentStatusTracker`.
 *
 * Everything that DECIDES lives in `src/domain/mail`; this holds what the
 * decisions need and nothing else: a queue per receiver, and what each pane
 * has been handed and whether it has read it. Who owes whom an answer is NOT
 * held — it is read off the journal, because a second shape of the same facts
 * is a second thing to keep in step and they disagree exactly when it
 * matters.
 *
 * It is where the MESSAGES live, and now the only place they do. A batch
 * being handed to a hook used to sit outside it too, remembered by
 * `hookReply` until a transport got round to saying whether anyone had come
 * for it. The transport answers that on the call, so nothing has to be
 * remembered anywhere: a batch either reached the hook or comes straight
 * back here.
 *
 * A FACTORY, like both its siblings: the app's one instance lives in
 * `createAppRuntime` and reaches consumers as a value, while each test
 * builds a fresh one instead of resetting a shared module.
 *
 * Runtime-only, never persisted. A message describes an intent between two
 * LIVE processes; one restored next launch would be handed to an agent that
 * has no idea what it refers to, and its sender would be long gone.
 */
import {
  MAIL_LIMITS,
  awaitsAnswer,
  decideDelivery,
  decideHandover,
  doorName,
  sendRefusal,
  droppedNotice,
  forgottenNotice,
  closedNotice,
  nudgingIsOver,
  wakeHeldFor,
  isOverdue,
  isResponse,
  isStandingContext,
  mayWakeFor,
  typedNudgeAt,
  overdueNotice,
  senderName,
  waitsForATurn,
  type CancelOutcome,
  type HookDoor,
  type Mail,
  type MailDoor,
  type MailKind,
  type MailLimits,
  type MailSender,
  type SendRefusal,
  type TeamSeat,
} from "../../domain/mail";
import type { PaneActivity } from "../../domain/status";
import { log } from "../../ipc/log";
import type { ReviewLink } from "../../ipc/reviewNotices";

/** How much HISTORY a pane keeps for catch-up reads. Bounded because nothing
 * prunes it otherwise and a long-lived pane would grow one without limit. */
const INBOX_LIMIT = 50;

/**
 * How far a journal may grow when history alone cannot keep it under
 * [`INBOX_LIMIT`].
 *
 * An open ask is not history: [`takeReplyEdge`] reads it, so spending one
 * turns an honest "two teammates are waiting, name neither" into a confident
 * edge to whichever survived — and the sender of the other is told its
 * message went nowhere when the receiver has it. So asks are exempt from the
 * cap the way standing context is exempt from the queue's.
 *
 * An exemption still needs a floor under it, and this is it. Reaching it
 * means one pane owes two hundred answers, which is a broken team rather
 * than a busy one; past that the deck would be holding an unbounded journal
 * to preserve edges nobody is going to draw.
 */
const INBOX_CEILING = 200;

/** How many messages may WAIT for one pane. See [`enqueue`] for why a queue
 * needs a bound of its own now. */
const QUEUE_LIMIT = 50;

/**
 * How long a nudge is given to produce a turn before the pane is nudged
 * again.
 *
 * A RETRY CADENCE, and nothing else. It lived in the domain's limits as
 * `hookWaitMs`, where it also decided how long a message was held back from
 * a working pane before the deck gave up and typed at it — a wait for a hook,
 * which is what the name described. Nothing waits for a hook any more:
 * [`decideDelivery`] holds for a working pane unconditionally and reads no
 * clock at all, so the only thing this paces is `drainPane` trying again
 * after a nudge that produced nothing. That is the queue owner's business,
 * not a rule about mail, and it is the last reader of the number.
 *
 * The value is unchanged at 45 seconds: it is a COST knob, not a correctness
 * one — longer is quieter and slower, shorter is the reverse. It must stay
 * well under [`MailLimits.undeliveredMs`], which is when `drainPane` stops
 * nudging for a message altogether; a cadence at or above that window would
 * spend the whole window on a single attempt.
 */
const RENUDGE_AFTER_MS = 45_000;

type ReviewAddress = ReviewLink & { workspace: string };
export type InboxMail = Mail & { reviewLink?: ReviewAddress };

interface ReviewCheck {
  current(): boolean;
  approved: ReadonlySet<string>;
}

export interface ReviewRoute {
  session: number;
  current(): boolean;
  delivered(): Promise<ReadonlySet<string> | null>;
}

/**
 * One delivered message and where it stands with its receiver.
 *
 * The states are linear and each edge is an event the deck WITNESSES, never
 * one it infers:
 *
 * - `unread` — handed over, but nobody asked for it. A paste into a terminal
 *   is this: the text was pushed, and a pane mid-turn will not look at it
 *   until the turn after next. There is no acknowledgement on that channel,
 *   so calling it read would be a guess.
 * - `read` — the agent ASKED and got it: its hook collected at a turn
 *   boundary, or it called for its mail itself. Either way the words are in
 *   its context.
 * - `answered` — the pane has since sent an answer to that sender.
 *
 * This is what makes "who owes whom" a QUERY rather than a second store.
 * The ledger that used to hold it had to be kept in step with the inbox by
 * hand, and the answer it gave was the same answer this one derives.
 */
interface InboxEntry {
  review?: { id: string; route: ReviewRoute };
  mail: Mail;
  state: "unread" | "read" | "answered";
}

/**
 * One message, named the way a log line can carry it.
 *
 * Every outcome below is logged, and the reason is that mail has TWO channels
 * with no shared trace: a paste is visible in the pane and a hook answer is
 * visible nowhere. Which one carried a given message — or that neither did —
 * is otherwise unanswerable after the fact, and it is the first question any
 * report about mail not arriving has to settle. The body is never logged: it
 * is one agent's words to another, and the id is enough to follow it.
 */
function trace(mail: Mail): string {
  // `senderName` is the domain's own answer, so a log line and a delivered
  // message name a sender the same way. Spelled out here once, it drifted the
  // day the role started outranking the label — and a log that calls somebody
  // by a name the receiver never saw is worse than one that says nothing.
  // Read from no team, as a stranger would: a teamed sender logs as
  // `role@<team id>`, which says where it spoke from.
  return `${mail.id} ${mail.kind} ${senderName(mail, null) ?? "deck"} → ${mail.toPaneId}`;
}

export interface MailSendRequest {
  from: MailSender;
  /** The role beside the sender's address as it speaks, when its place
   * holds another than the address spells — read by the send gate, never
   * kept with the message: the address is what a reader replies to. */
  roleId: string | null;
  /** The seats on the sender's team as it speaks — whom a sender refused a
   * task is told to turn to. Read by the send gate, never kept. */
  team: readonly TeamSeat[];
  toPaneId: string;
  kind: MailKind;
  body: string;
}

export type MailSendResult =
  /** Accepted: queued, always. A send never hands a message over itself —
   * the queue empties only at the reader's turn boundary or its own read —
   * so there is no "delivered" to report. */
  | { ok: true; id: string }
  | { ok: false; refusal: SendRefusal };

export interface MailManagerDeps {
  /** What this pane is doing right now, or undefined when nothing reports
   * for it. Read per call, never cached: activity moves under us. */
  activityOf(paneId: string): PaneActivity | undefined;
  /** Tell me when any pane's activity changed. A pane leaving a permission
   * prompt is precisely the event a held message waits for, and without
   * this the only thing that could notice would be the expiry timer. */
  subscribeActivity(listener: () => void): () => void;
  /** Tell me when a pane's session changes — its program coming up among
   * them. A session starting emits no status, so this is the ONLY signal
   * that a pane which reported nothing has become writable — and a pane
   * that reports nothing is precisely the one waiting on this. */
  subscribeChannels(listener: () => void): () => void;
  /** Nudge a pane into taking a turn WITHOUT handing it anything. The one
   * thing the terminal does: the turn fires the hook, and the hook is what
   * carries the words — or, for an agent with no hook, the nudge tells it to
   * come and ask. False means the pane has no live input channel at this
   * instant, which is a retry rather than a failure.
   *
   * `lost`: the nudge before this one is KNOWN to have started no turn —
   * the pane's own side said so ([`MailManager.wakeLost`]) — so this one
   * must not go the same way again. */
  wake(paneId: string, lost: boolean): boolean;
  /** Whether this pane's agent asks the deck for its mail when a turn ends.
   * True means a running turn is worth waiting out — the answer given at
   * that boundary is labelled, and a paste is not. */
  asksAtTurnEnd?(paneId: string): boolean;
  /** Whether `wake(paneId, lost)` types into the pane's terminal rather than
   * ringing a bell its agent answers ([`mayWakeFor`]) — the channel's own
   * answer, not a copy of it. Absent reads as typing, the floor every CLI
   * meets. */
  typesInto?(paneId: string, lost: boolean): boolean;
  /** Whether this pane will say when it is up: its agent reports status and
   * its process was launched able to ([`mayWakeFor`]). Absent reads as no,
   * the floor every CLI meets. */
  saysWhenUp?(paneId: string): boolean;
  /** Whether the lifecycle has forgotten this pane — its close under way,
   * the command to forget its queue maybe not carried yet. Its hook takes
   * nothing more. */
  forgotten?(paneId: string): boolean;
  /** This pane's standing context as it reads NOW, or null for a pane with
   * none. A briefing may wait in the queue for hours while the team and its
   * tasks move, so its words are read as it is handed over, and nothing has
   * to follow what they are made of. Absent hands over what was announced. */
  standingNow?(paneId: string): string | null;
  now?(): number;
  /** `setTimeout`, injected so tests drive the clock. Returns its cancel. */
  schedule?(fn: () => void, ms: number): () => void;
  limits?: MailLimits;
}

export interface MailManager {
  /** Keep a link for the admitted recipient's explicit read only. */
  acceptReview(paneId: string, route: ReviewRoute, id: string, link: ReviewAddress, body: string, mode: "history" | "unread"): boolean;
  checkedReviews(paneId: string, all: boolean, session?: number): Promise<ReviewCheck> | null;
  /** Accept a message, then try to place it immediately. */
  send(request: MailSendRequest): MailSendResult;
  /** Say something to a pane as the DECK, not as another agent.
   *
   * The host already speaks this way for delivery reports; this is the same
   * lane for the other thing only the deck knows — that a pane has joined a
   * team, or left one. It travels the ordinary route, so it waits out a
   * permission prompt and arrives labelled through the hook channel like
   * any other message.
   *
   * `quiet` starts no turn for it: the pane gets it with its next one.
   */
  announce(paneId: string, kind: MailKind, body: string, quiet?: boolean): void;
  /** Hand over everything waiting for this pane, because its agent just
   * asked at a turn boundary — the moment the labelled channel is open.
   *
   * Takes them out of the queue and books them exactly as a delivery does,
   * so nothing can be handed over twice. Expired messages are dropped and
   * reported to their senders on the way, the same as any other pass, and
   * a message held for a permission prompt stays held: the prompt is about
   * the terminal, and the hook is not going to make it safe.
   *
   * `door`: a hook outside any turn takes only what needs no turn to act on
   * it ([`waitsForATurn`]); the rest stays queued for the next boundary.
   */
  takeAtTurnEnd(paneId: string, activity?: PaneActivity | null, door?: HookDoor): Mail[];
  /** How many of this pane's queued messages a hook outside any turn leaves
   * for a turn to act on ([`waitsForATurn`]) — said apart from what a
   * prompt or the budget held, which are other reasons and other words. */
  keptForATurn(paneId: string, activity?: PaneActivity | null): number;
  /** Put back messages taken at a turn boundary that could not be rendered
   * after all. They go to the FRONT, because they were the oldest waiting
   * and taking them must not cost them their place; their inbox entry is
   * withdrawn too, or a later read would show a message never delivered. */
  restore(messages: readonly Mail[]): void;
  /**
   * Walk the queues again, because something OUTSIDE the manager changed
   * what a pass would decide.
   *
   * The subscriptions do this for the two changes the manager can see for
   * itself — activity and input channels. This is the third: a hand-over
   * that was in flight has finished, and until it did, the terminal leg of
   * `wake` was deliberately refusing (see `createMailService`). A pass that
   * ran while it refused reached no conclusion worth keeping, and nothing
   * else would come back for it — the refusal arms no timer.
   */
  reconsider(): void;
  /**
   * The last nudge for this pane started no turn, and the pane's own side
   * SAID so — its agent turned the turn down. Try again now, rather than
   * after the cadence that exists for a nudge nobody answered, and tell the
   * channel the last way failed.
   *
   * Only the pass that runs here carries the word. A retry the channel
   * cannot make at this instant falls back to the ordinary next attempt,
   * which goes the usual way and, refused again, is reported again.
   */
  wakeLost(paneId: string): void;
  /**
   * Everything this pane has not been given yet, oldest first — and asking
   * is what makes it READ.
   *
   * It reaches into the QUEUE as well as the journal, which the old
   * cursor-based read could not: a message held for a turn boundary that
   * never came, or one the boundary's budget cut short, was unreachable by
   * asking. An explicit ask is the labelled channel — the answer travels
   * back as this call's result and never through the terminal — so a
   * permission prompt is no reason to hold it back, though age still is.
   *
   * `all` re-reads the whole journal instead, for an agent whose context was
   * rebuilt under it. `waiting` says how much did not fit this time.
   *
   * There is no cursor. The agent used to carry one, and carried the wrong
   * one — its own outgoing ids are never in its inbox, and an id this pane
   * never held replayed the entire journal as if it were new.
   */
  inbox(paneId: string, options?: { all?: boolean; reviews?: ReviewCheck }): { messages: InboxMail[]; waiting: number };
  /** How much this pane has not been given yet — queued, plus delivered but
   * never asked for. Read after a hand-over to tell the agent what its
   * turn's budget left behind. */
  waiting(paneId: string): number;
  /**
   * One message this pane SENT, wherever it now stands — or undefined.
   *
   * Read-only, and separate from [`cancel`] because the ladder of refusals
   * has to run between them: whether the id is the caller's is decided
   * before the address it named is resolved, so an agent probing with a
   * borrowed id learns nothing about a team it is not on.
   *
   * Safe to split in two calls only because nothing here yields: see the
   * note on [`cancel`].
   */
  findSent(fromPaneId: string, id: string): Mail | undefined;
  /**
   * Take back a message this pane sent, if it is not in a live process yet.
   *
   * Cancellable means NOT IN ANYBODY'S CONTEXT: still queued, or delivered to
   * a process that has since restarted — the restart un-read it, so the words
   * went with that process's context and only a future catch-up could put
   * them in a head again. Once a running process has it, it is too late; the
   * deck does not rewrite what an agent has already read.
   *
   * Cancelling an ANSWER reopens the debt it closed. The edge is drawn when
   * the answer is SENT, not when it lands, so an answer taken back would
   * otherwise leave the asker marked answered and waiting for nothing.
   *
   * SYNCHRONOUS, and that is a contract rather than an accident. The deck's
   * whole mail state is mutated on one thread, and every operation here runs
   * to completion without yielding, so a cancel and a read cannot interleave
   * — whichever arrives first finishes first. An `await` anywhere in this
   * file would silently end that guarantee, which is why a guard watches for
   * one. Anything slow a cancel needs to do belongs AFTER the state already
   * says the message is gone.
   */
  cancel(fromPaneId: string, id: string): CancelOutcome;
  /** Forget everything belonging to panes that no longer exist. */
  retain(liveIds: ReadonlySet<string>): void;
  /** Forget everything belonging to these closed panes — the same as
   * [`retain`] leaving them out, and nothing of anyone else's. */
  forget(paneIds: ReadonlySet<string>): void;
  /** The pane's process was retired (restart, suspend). Its delivery spacing
   * describes that process and means nothing to the next one; queued and
   * delivered mail is addressed to the PANE and stays. */
  clear(paneId: string): void;
  dispose(): void;
}

function earlier(a: number | null, b: number | null): number | null {
  if (a === null) return b;
  if (b === null) return a;
  return Math.min(a, b);
}

export function createMailManager(deps: MailManagerDeps): MailManager {
  const limits = deps.limits ?? MAIL_LIMITS;
  const asksAtTurnEnd = deps.asksAtTurnEnd ?? (() => false);
  const typesInto = deps.typesInto ?? (() => true);
  const saysWhenUp = deps.saysWhenUp ?? (() => false);
  const now = deps.now ?? (() => Date.now());
  const schedule =
    deps.schedule ??
    ((fn: () => void, ms: number) => {
      const handle = setTimeout(fn, ms);
      return () => clearTimeout(handle);
    });

  /** Pending mail per receiver, oldest first. A pane with an empty queue is
   * removed, so the map doubles as "who is waiting on something". */
  const queues = new Map<string, Mail[]>();
  /** Delivered mail per receiver, for catch-up reads and for working out who
   * owes whom an answer. */
  const inboxes = new Map<string, InboxEntry[]>();
  /** When each pane was last nudged into a turn, while that nudge is
   * unanswered.
   *
   * A wake hands nothing over, so nothing about the queue changes to stop
   * the next pass doing it again. This is what stops it: one nudge per pane
   * per wait window, which is also the interval after which a nudge that
   * produced no turn is worth repeating. Without it a pane whose hook never
   * answers would be prodded on every drain until its mail expired.
   *
   * Forgotten once the pane comes for its mail ([`drainQueue`]): that nudge
   * was answered, and mail arriving after is owed a nudge of its own at once.
   * Kept, it held the next answer to an idle lead for most of the window. */
  const lastWakeAt = new Map<string, number>();
  /** Panes whose last nudge is known to have started no turn, until the
   * next one goes out, the pane comes for its mail or its process retires.
   * Kept past the pass [`MailManager.wakeLost`] runs: a fallback held for
   * the pane to take keys ([`typedNudgeAt`]) would otherwise come back to
   * ring the bell that was just declined. */
  const lostWakes = new Set<string>();
  /** When the user was done with the prompt a pane was parked on — what
   * opens its nudging window again ([`nudgingIsOver`]). `Infinity` while the
   * prompt stands. */
  const promptOverAt = new Map<string, number>();
  /** Panes whose mail was forgotten or let go: nothing is queued for them
   * again, a hand-over coming back included. A pane number never comes
   * back within a launch, so the set only grows. */
  const closedPanes = new Set<string>();
  /** Messages whose sender was already told they came back to a closed
   * pane — the one notice per message, however often it comes back. */
  const bounced = new Set<string>();
  const closed = (paneId: string) => closedPanes.has(paneId) || (deps.forgotten?.(paneId) ?? false);

  /** Queued messages whose sender has already been told they are waiting.
   * An id leaves when its message leaves the queue. */
  const reportedOverdue = new Set<string>();

  let sequence = 0;
  let cancelTimer: (() => void) | null = null;
  let disposed = false;

  function mintId(): string {
    sequence += 1;
    return `mail-${sequence}`;
  }

  function enqueue(mail: Mail): void {
    log.info("web:mail", `queued: ${trace(mail)}`);
    const queue = queues.get(mail.toPaneId);
    if (!queue) {
      queues.set(mail.toPaneId, [mail]);
      return;
    }
    // Standing context SUPERSEDES itself. It keeps no clock, so an
    // undelivered briefing waits for as long as the pane takes — and the
    // deck re-states one on every fresh session and every rebuilt context.
    // Left to accumulate, a pane that sat quiet through three restarts
    // would be handed three briefings at once, two of them describing a
    // team it has already been told about. Only the newest is true.
    //
    // It takes over what the one before was owed as well: a pane that was to
    // be woken for its briefing still is, though the newest came quietly.
    if (isStandingContext(mail.kind)) {
      for (let i = queue.length - 1; i >= 0; i -= 1) {
        if (queue[i].kind !== mail.kind) continue;
        if (!queue[i].quiet) delete mail.quiet;
        queue.splice(i, 1);
      }
    }
    queue.push(mail);
    // The only bound left on a queue, and it had to replace one: age used to
    // empty it, and age no longer drops anything. A pane that has collected
    // nothing for this long is not about to catch up on the oldest, so the
    // oldest is what goes.
    //
    // Two things it must never do. It must not drop STANDING CONTEXT: a
    // briefing is exempt from every other clock in this module for the same
    // reason — a pane that reads its teammates' mail without knowing who is
    // asking is worse off than one kept waiting — and dropping it to make
    // room for traffic is the failure that exemption exists to prevent.
    //
    // And it must not report through this same door. Enqueueing the notice
    // here re-entered the cap on the SENDER's queue, which could itself be
    // full: one message over the line, with two busy panes, destroyed a
    // hundred real messages and left a hundred notices in their place.
    // Reports are collected and placed after the walk instead.
    const evicted: Mail[] = [];
    for (let i = 0; queue.length > QUEUE_LIMIT && i < queue.length; ) {
      if (isStandingContext(queue[i].kind)) {
        i += 1;
        continue;
      }
      const [dropped] = queue.splice(i, 1);
      log.warn("web:mail", `dropped, the queue is full: ${trace(dropped)}`);
      evicted.push(dropped);
    }
    for (const dropped of evicted) reportDropped(dropped);
  }

  /**
   * Tell a sender its message was dropped, and take no for an answer.
   *
   * The report goes straight into the recipient's queue rather than through
   * [`enqueue`], because a queue at its bound would drop something to make
   * room for the news that something was dropped. A report is the mail
   * system accounting for itself; it does not compete with traffic for
   * space, and there can never be more of them outstanding than there were
   * messages to lose.
   */
  function reportDropped(dropped: Mail): void {
    pushNotice(droppedNotice(dropped, mintId(), now()));
  }

  /** Tell a sender the deck has stopped tracking a message it DID deliver.
   * Same door as [`reportDropped`], different news — see [`forgottenNotice`]
   * for why the two must not share a sentence. */
  function reportForgotten(forgotten: Mail): void {
    pushNotice(forgottenNotice(forgotten, mintId(), now()));
  }

  function pushNotice(notice: Mail | null): void {
    if (!notice) return;
    const queue = queues.get(notice.toPaneId);
    if (queue) queue.push(notice);
    else queues.set(notice.toPaneId, [notice]);
    log.info("web:mail", `queued: ${trace(notice)}`);
  }

  /**
   * Whether this entry may be spent to keep a journal bounded.
   *
   * History is anything nobody is waiting on. Standing context is never
   * history however old it gets — the same exemption `enqueue` gives it,
   * and for the same reason: a pane reading its teammates' mail without
   * knowing who is asking is worse off than one kept waiting.
   */
  function isHistory(entry: InboxEntry): boolean {
    if (entry.review) return entry.state !== "unread" || !entry.review.route.current();
    if (isStandingContext(entry.mail.kind)) return false;
    return entry.state === "answered" || !awaitsAnswer(entry.mail.kind);
  }

  /**
   * Asking for it IS reading it — the one moment the deck can witness rather
   * than assume.
   *
   * The entries this applies to are ones a previous process generation read
   * and `clear` un-read, so the pane about to start can catch up. Two places
   * in one call need it: the ordinary read, and the `all` re-read from the
   * other end. It was written out at both, one of them without saying why,
   * which is two chances for the rule to drift from itself.
   */
  function witnessRead(entry: InboxEntry): void {
    if (entry.state === "unread") entry.state = "read";
  }

  /** Book a delivery, saying whether the receiver ASKED for it — see
   * [`InboxEntry`] for why that distinction is the whole model. */
  function remember(paneId: string, mail: Mail, state: InboxEntry["state"], review?: InboxEntry["review"]): void {
    const held = inboxes.get(paneId) ?? [];
    held.push({ mail, state, review });
    inboxes.set(paneId, held);
    while (held.length > INBOX_LIMIT) {
      // Spend the history and nothing else. A blind splice from the front
      // took whichever entry was oldest, including asks still owed an answer
      // — silently turning "two teammates are both waiting, so name neither"
      // into a confident edge to the survivor.
      //
      // Never what just arrived, either. The arrival is the one entry that
      // cannot be history yet, and a journal that spends it on arrival tells
      // an `all: true` read the pane was never handed it — while the pane's
      // agent is reading it in the same breath.
      const spare = held.findIndex(
        (entry, index) => index < held.length - 1 && isHistory(entry),
      );
      if (spare < 0) break;
      const [evicted] = held.splice(spare, 1);
      log.warn("web:mail", `spent from a full journal: ${trace(evicted.mail)}`);
    }
    // Only open asks left and still over the line: see [`INBOX_CEILING`] for
    // why they were allowed to get here, and why they cannot go on.
    while (held.length > INBOX_CEILING) {
      const oldest = held.findIndex((entry) => !isStandingContext(entry.mail.kind));
      if (oldest < 0) break;
      const [evicted] = held.splice(oldest, 1);
      log.warn("web:mail", `forgotten, the journal is full: ${trace(evicted.mail)}`);
      // An ask going out of the world. Its sender hears that the deck has
      // stopped tracking it — not that it never arrived, which is what it
      // used to be told and is a different thing to act on.
      if (!isHistory(evicted)) reportForgotten(evicted.mail);
    }
  }

  /**
   * What `paneId` has READ from `senderPaneId` and still owes an answer to.
   *
   * Read, because an answer can only be answering something its sender has
   * actually seen. Awaiting an answer, because a note informs and an answer
   * closes — neither is an open ask, and booking them made an unrelated
   * message arrive labelled as a reply to one.
   *
   * The deck's own voice never qualifies: a briefing or a delivery report
   * has no pane behind it and cannot be answered.
   */
  function owedTo(paneId: string, senderPaneId: string): InboxEntry[] {
    return (inboxes.get(paneId) ?? []).filter(
      (entry) =>
        entry.state === "read" &&
        awaitsAnswer(entry.mail.kind) &&
        entry.mail.from.kind === "pane" &&
        entry.mail.from.pane.paneId === senderPaneId,
    );
  }

  /**
   * What a message from `fromPaneId` to `toPaneId` is answering, marking
   * what it closes on the way out.
   *
   * Only an ANSWER closes anything, so a lead handing out the next task
   * while holding a teammate's question keeps its chance to answer it, and
   * that task is not labelled a reply to it.
   *
   * Two open asks yield no edge and are BOTH marked answered. Naming one
   * would mark the other unanswered forever and this one answered when it
   * was not; a wrong edge fails toward a missed observation ("nobody is
   * waiting on anything") while a missing one fails toward a visible one,
   * and the deck is watched, so it should err loudly. Marking them anyway is
   * what keeps a pair from being permanently unable to draw an edge again.
   */
  function takeReplyEdge(
    fromPaneId: string,
    toPaneId: string,
    kind: MailKind,
  ): string | undefined {
    if (!isResponse(kind)) return undefined;
    const owed = owedTo(fromPaneId, toPaneId);
    for (const entry of owed) entry.state = "answered";
    return owed.length === 1 ? owed[0].mail.id : undefined;
  }

  /**
   * Give back the debt an answer closed, because the answer is being taken
   * back.
   *
   * The edge above is drawn when an answer is SENT, not when it lands — the
   * one place in this file where a fact is booked ahead of the event it
   * describes. That is harmless while every sent answer eventually arrives.
   * Cancelling makes it a hole: the asker would keep an entry marked
   * `answered` for an answer nobody will ever read, stop counting as waiting,
   * and be owed a correction that its sender has no reason to write.
   *
   * Only `read` is restored. An entry that has since been evicted is gone and
   * nothing here can bring it back, and one already un-read by a restart is
   * in the state this would put it in anyway.
   */
  function reopenDebt(cancelled: Mail): void {
    if (!cancelled.replyTo || cancelled.from.kind !== "pane") return;
    const asker = inboxes.get(cancelled.from.pane.paneId);
    const entry = asker?.find(
      (held) => held.mail.id === cancelled.replyTo && held.state === "answered",
    );
    if (!entry) return;
    entry.state = "read";
    log.info(
      "web:mail",
      `answer cancelled, ${cancelled.replyTo} is owed one again: ${trace(cancelled)}`,
    );
  }

  /** Whether `mail` is the one `fromPaneId` sent under `id`. Both halves
   * matter: the id alone would let a pane cancel by guessing at somebody
   * else's traffic, which is what the refusal ladder refuses to confirm. */
  function sentBy(mail: Mail, fromPaneId: string, id: string): boolean {
    return (
      mail.id === id &&
      mail.from.kind === "pane" &&
      mail.from.pane.paneId === fromPaneId
    );
  }

  /**
   * Tell the senders of anything that has been queued too long, once each.
   *
   * Once, because the message is not going anywhere: it stays queued until
   * its pane can take it, so a report every window would be the same news
   * repeated at a sender that can do nothing with it. `reportedOverdue`
   * is what makes it once, and an id leaves that set when its message
   * leaves the queue.
   *
   * Walks every queued message rather than each queue's head. The walk that
   * delivers stops at the first thing it cannot place, so a message behind a
   * held one is exactly the message most likely to be waiting — and under
   * the old rule it was the one that quietly died there.
   *
   * Returns when the next unreported message comes due, so the drain can arm
   * a timer for it, or null when nothing is pending.
   */
  function reportOverdue(at: number): number | null {
    let due: number | null = null;
    /** Ids of mail that still EXISTS, so the set below can be pruned to it.
     * Membership is what makes a report happen once, and the only honest way
     * to forget an id is to notice the message is gone for good. Forgetting
     * on the way out of a queue was wrong twice over: it leaked for mail
     * discarded with a dead pane, and a hand-over that came back unrendered
     * was reported all over again, its clock never having moved. */
    const alive = new Set<string>();
    for (const held of inboxes.values()) {
      for (const entry of held) alive.add(entry.mail.id);
    }
    for (const queue of [...queues.values()]) {
      for (const mail of [...queue]) {
        alive.add(mail.id);
        if (reportedOverdue.has(mail.id)) continue;
        if (!isOverdue(mail, at, limits)) {
          if (!isStandingContext(mail.kind)) {
            due = earlier(due, mail.at + limits.undeliveredMs);
          }
          continue;
        }
        reportedOverdue.add(mail.id);
        log.info("web:mail", `still queued after ${at - mail.at}ms: ${trace(mail)}`);
        const notice = overdueNotice(mail, mintId(), at);
        if (notice) enqueue(notice);
      }
    }
    for (const id of [...reportedOverdue]) {
      if (!alive.has(id)) reportedOverdue.delete(id);
    }
    return due;
  }

  /** How much this pane has not been given: still queued, plus delivered and
   * never asked for. One definition, so the number an answer reports and the
   * number a hand-over frame prints cannot disagree. */
  function waitingFor(paneId: string, reviews?: ReadonlySet<string>): number {
    const queued = queues.get(paneId)?.length ?? 0;
    const unread = (inboxes.get(paneId) ?? []).filter(
      (entry) => entry.state === "unread" && (!entry.review ||
        (entry.review.route.current() && (!reviews || reviews.has(entry.mail.id)))),
    ).length;
    return queued + unread;
  }

  /**
   * Walk one pane's queue as far as it will go, and report when this pane
   * next needs attention (null = nothing pending).
   *
   * At most ONE message is handed over per call: the next needs its spacing
   * gap, and the timer this returns is what comes back for it. Expiring
   * messages do not consume that budget — they never reached the pane.
   *
   * Every hold is a fact about the PANE — it waits for its user, its turn
   * has not ended — and stops the walk, because it is just as true of
   * everything behind it. A message the deck will not nudge for — its
   * window has passed, or a typed nudge waits for the pane to say it is up
   * (for a briefing, to be at its prompt) — is stepped over instead:
   * stopping there would let it stand in front of every task behind it.
   * Observed live: a lead's pings to two teammates both came back
   * `delivered: false`, queued behind briefings restated at session start.
   */
  function drainPane(paneId: string, queue: Mail[], at: number): number | null {
    let index = 0;
    while (index < queue.length) {
      const head = queue[index];
      const verdict = decideDelivery(deps.activityOf(paneId), asksAtTurnEnd(paneId));
      if (verdict.kind === "hold" && verdict.reason !== "turn-boundary") {
        promptOverAt.set(paneId, Infinity);
      } else if (promptOverAt.get(paneId) === Infinity) {
        promptOverAt.set(paneId, at);
      }
      // Every remaining hold is a fact about the PANE — its turn is running,
      // or it waits for its user — and each resolves through the
      // activity subscription, which is why neither arms a timer.
      //
      // The turn-boundary hold used to arm one: mail expecting an answer got
      // a deadline, and past it the pane was nudged mid-turn. Nothing is
      // impatient any longer, so that deadline has nothing to wake up and do
      // — and a pane whose turn never ends loses nothing by its going, since
      // the nudge it armed landed in the very turn it was waiting out.
      // Nor has anything else here — the timer this branch scheduled before
      // was the instant a message expired, and now that nothing expires it is
      // a fixed point sliding permanently into the past, which `Math.max(1,
      // …)` then re-armed at a millisecond, forever.
      if (verdict.kind === "hold") {
        log.debug("web:mail", `held on ${verdict.reason}: ${trace(head)}`);
        return null;
      }
      // A nudge, not a delivery: the message stays exactly where it is, and
      // what it buys is a TURN — whose hook then carries the words properly.
      if (verdict.kind === "wake") {
        // Nudging ENDS. Expiry used to end it by destroying the message at
        // five minutes; without that the throttle below merely paced an
        // endless prod at a pane that plainly is not listening. The window
        // is the same one after which the sender is told its message is
        // waiting: past it the deck has said everything it can, and the
        // person watching the deck can see the rest.
        //
        // Per MESSAGE, and stepping over rather than stopping. A queue is
        // oldest-first and nothing expires any more, so one message that has
        // crossed the line sits at its head for good — and returning here
        // silenced the pane for everything BEHIND it, permanently. What a
        // newer message buys is a turn, and the turn's hand-over carries the
        // old one out with it.
        if (nudgingIsOver(head, at, deps.activityOf(paneId), promptOverAt.get(paneId), limits)) {
          index += 1;
          continue;
        }
        const lost = lostWakes.has(paneId);
        // Stepped over, not a stop: the pane collects it on its own turn,
        // and what is behind it may still wake the pane.
        if (!mayWakeFor(head, typesInto(paneId, lost), deps.activityOf(paneId), saysWhenUp(paneId))) {
          log.debug("web:mail", `no nudge for it — ${wakeHeldFor(head)}: ${trace(head)}`);
          index += 1;
          continue;
        }
        const woken = lastWakeAt.get(paneId);
        // A nudge into a RUNNING turn is not lost — it is sitting in the
        // CLI's input queue and will fire a turn on its own. Repeating it
        // queues another, and another, and the pane pays for every one when
        // the current turn finally ends. The clock below is for the other
        // case, where a nudge that produced no turn plausibly went missing.
        if (deps.activityOf(paneId)?.state === "working" && woken !== undefined) {
          return null;
        }
        if (woken !== undefined && at - woken < RENUDGE_AFTER_MS) {
          return woken + RENUDGE_AFTER_MS;
        }
        // A pane that has only just said it is up drops a line typed into it
        // ([`typedNudgeAt`]): come back once it takes keys.
        const lands = typesInto(paneId, lost) ? typedNudgeAt(deps.activityOf(paneId), at) : at;
        if (lands > at) return lands;
        if (!deps.wake(paneId, lost)) {
          // WHY it refused is said by the channel, which is the only side
          // that knows — this end gets a bool.
          log.debug("web:mail", `the channel refused the nudge: ${trace(head)}`);
          return null;
        }
        // The pane's state AT THE MOMENT OF THE NUDGE, because that is the
        // question this line exists to answer and the one it could not.
        // Asked whether a nudge had ever landed in a running turn, the log
        // could neither confirm nor deny it, and the gap was filled with a
        // reconstruction that turned out to be wrong.
        //
        // It should read `working` only for a pane whose agent collects
        // nothing at its boundaries — every other case is held. Anything
        // else here is the deck believing a pane is idle while its turn has
        // already begun, which is the window `decideDelivery` cannot see.
        log.info(
          "web:mail",
          `nudged the pane into a turn for: ${trace(head)} (pane was ${deps.activityOf(paneId)?.state ?? "silent"}, hook ${asksAtTurnEnd(paneId) ? "collects" : "does not collect"}${lost ? ", the last nudge started no turn" : ""})`,
        );
        lastWakeAt.set(paneId, at);
        lostWakes.delete(paneId);
        return at + RENUDGE_AFTER_MS;
      }
    }
    return null;
  }

  function drain(): void {
    if (disposed) return;
    const at = now();
    // Before placing anything: a message that has waited too long earns its
    // sender a word, and the notice is itself deliverable mail that the pass
    // below should place in the same breath. It cannot cascade — a notice
    // about a notice is refused by `overdueNotice`.
    let deadline = reportOverdue(at);
    for (const [paneId, queue] of [...queues]) {
      deadline = earlier(deadline, drainPane(paneId, queue, at));
      if (queue.length === 0) queues.delete(paneId);
    }
    cancelTimer?.();
    cancelTimer = null;
    if (deadline === null) return;
    // Never below zero, and never zero: a deadline already past would spin
    // the timer against a clock that has not moved.
    cancelTimer = schedule(() => {
      cancelTimer = null;
      drain();
    }, Math.max(1, deadline - at));
  }

  const unsubscribes = [
    deps.subscribeActivity(() => drain()),
    deps.subscribeChannels(() => drain()),
  ];

  /**
   * Take from the head of a pane's queue, under the turn budget, marking
   * each one read on the way out — the ONE place mail leaves a queue.
   *
   * Both doors an agent can ask through end here. They used to be two copies
   * of this loop, and the copies had already begun to drift: the same budget
   * rule was spelled "stop when it does not fit" in one and "go while it
   * does" in the other. Nothing had broken yet, which is the point — that is
   * what the day before a divergence looks like.
   *
   * What genuinely differs between them is passed in, so the difference is
   * visible at the call rather than buried in a second implementation.
   *
   * `collected` is appended to rather than returned fresh: an explicit read
   * has usually taken some journal entries already, and the budget covers
   * the whole answer, not the queue's share of it.
   */
  /** The pane's activity as a hand-over judges it: the one the asker passed
   * (the event's own, previewed), else the tracker's. */
  function activityAt(paneId: string, activity?: PaneActivity | null): PaneActivity | undefined {
    return (activity === undefined ? deps.activityOf(paneId) : activity) ?? undefined;
  }

  function drainQueue(paneId: string, collected: Mail[], door: MailDoor, activity?: PaneActivity | null): void {
    const queue = queues.get(paneId);
    if (!queue) return;
    const pane = activityAt(paneId, activity);
    let carried = collected.reduce((sum, mail) => sum + mail.body.length, 0);
    let index = 0;
    while (index < queue.length) {
      const waiting = queue[index];
      const current = isStandingContext(waiting.kind) ? deps.standingNow?.(paneId) : null;
      const head = current ? { ...waiting, body: current } : waiting;
      // Nothing at this door would act on it: stepped over, keeping its
      // place, so the context behind it still goes.
      if (waitsForATurn(head, door, pane)) {
        log.debug("web:mail", `kept from ${doorName(door)} for a turn to act on it: ${trace(head)}`);
        index += 1;
        continue;
      }
      // Enough for this turn. The receiver pays for every character in its
      // next turn and the SENDER chooses how many there are, so a loop of
      // sends would otherwise arrive as one enormous injection. What is left
      // keeps its place at the head and goes at the next boundary — nothing
      // is dropped.
      //
      // Checked AFTER at least one message is taken: a single message longer
      // than the whole budget must still be delivered, or it would sit at the
      // head forever and block everything behind it.
      if (collected.length > 0 && carried + head.body.length > limits.handoverChars) {
        log.info(
          "web:mail",
          `handing over ${collected.length} of ${collected.length + queue.length} — ${carried} chars is enough for one turn`,
        );
        break;
      }
      // Whether a pane parked on a permission prompt is safe to hand to is
      // the DOOR's question, and it is asked rather than answered here:
      // copied into this file once, it became a reason to hold that the
      // terminal honoured and the briefing path silently ignored.
      if (decideHandover(pane, door) === "hold") {
        // Said out loud, because the alternative reading of a break here is
        // "the queue was empty", and those are opposite facts about a pane.
        log.debug(
          "web:mail",
          `held from ${doorName(door)}, the pane is at a prompt: ${trace(head)}`,
        );
        break;
      }
      queue.splice(index, 1);
      // Asking for it IS reading it — the one moment the deck can witness
      // rather than assume.
      remember(paneId, head, "read");
      log.info("web:mail", `handed to ${doorName(door)}: ${trace(head)}`);
      collected.push(head);
      carried += head.body.length;
      // The pane came for its mail: whatever nudge was out has been answered.
      lastWakeAt.delete(paneId);
      lostWakes.delete(paneId);
    }
    if (queue.length === 0) queues.delete(paneId);
  }

  /** Everything belonging to the panes that are `gone`: what is addressed to
   * them, and every message they sent that another pane still holds. */
  function drop(gone: (paneId: string) => boolean): void {
    /** Queued for panes that are going, and collected rather than reported
     * on the spot.
     *
     * A report goes INTO its recipient's queue, so reporting mid-walk
     * recreated a queue keyed to a pane this very call had already passed
     * or deleted — a queue for a pane that no longer exists, which nothing
     * would ever drain again. */
    const orphaned: Mail[] = [];
    for (const map of [queues, inboxes, lastWakeAt, promptOverAt]) {
      for (const id of [...map.keys()]) {
        if (gone(id)) {
          if (map === queues) orphaned.push(...(queues.get(id) ?? []));
          map.delete(id);
          closedPanes.add(id);
        }
      }
    }
    // Whatever was queued for a pane that no longer exists can never be
    // delivered; its senders are owed the same word they get when a queue
    // overflows — and a sender that is itself gone is owed nothing at all.
    for (const mail of orphaned) {
      if (mail.from.kind === "pane" && !gone(mail.from.pane.paneId)) {
        reportDropped(mail);
      }
    }
    // A debt names its creditor by pane id, and `pane-N` is a slot a later
    // pane inherits. Pruning only by RECEIVER left those references in
    // living journals, so an answer written months of session-time later
    // arrived at a fresh agent labelled a reply to a question it never
    // asked. The other half of every pair goes too.
    for (const held of inboxes.values()) {
      for (let i = held.length - 1; i >= 0; i -= 1) {
        const from = held[i].mail.from;
        if (from.kind === "pane" && gone(from.pane.paneId)) held.splice(i, 1);
      }
    }
    // `reportedOverdue` needs nothing here: it is pruned to what is still
    // queued on every pass, which is the only place that can see the
    // difference between a message gone and a message put back.
  }

  return {
    send(request) {
      const refusal = sendRefusal(request.from, request.roleId, request.toPaneId, request.kind, request.team);
      if (refusal) return { ok: false, refusal };
      // Derived, never taken from the caller. An agent maintaining this by
      // hand cost two lines of briefing, was checked by nothing, and taught
      // it to hoard message ids — which then reached `inbox`'s `since` as an
      // id that pane never held.
      const replyTo = takeReplyEdge(request.from.paneId, request.toPaneId, request.kind);
      const mail: Mail = {
        id: mintId(),
        kind: request.kind,
        body: request.body,
        from: { kind: "pane", pane: request.from },
        toPaneId: request.toPaneId,
        at: now(),
        ...(replyTo ? { replyTo } : {}),
      };
      enqueue(mail);
      drain();
      return { ok: true, id: mail.id };
    },

    acceptReview(paneId, route, id, link, body, mode) {
      if (disposed || closed(paneId) || !route.current()) return false;
      const held = inboxes.get(paneId) ?? [];
      const prior = held.find(entry => entry.review?.id === id && entry.review.route.current());
      if (prior) {
        prior.review = { id, route };
        return true;
      }
      if (held.length >= INBOX_LIMIT && (mode === "history" || !held.some(isHistory))) return false;
      const mail: InboxMail = {
        id: mintId(), kind: "note", body, reviewLink: link, from: { kind: "host" }, toPaneId: paneId, at: now(),
      };
      if (mode === "history") {
        held.unshift({ mail, state: "read", review: { id, route } });
        inboxes.set(paneId, held);
        return true;
      }
      remember(paneId, mail, "unread", { id, route });
      return inboxes.get(paneId)?.some(entry => entry.mail === mail) === true;
    },

    checkedReviews(paneId, all, session) {
      if (session === undefined || disposed || closed(paneId)) return null;
      const entries = inboxes.get(paneId) ?? [];
      const routes = new Set<ReviewRoute>();
      for (const { review, state } of entries) {
        if ((all || state === "unread") && review?.route.session === session && review.route.current()) {
          routes.add(review.route);
        }
      }
      if (!routes.size) return null;
      const approved = new Set<string>();
      return Promise.all([...routes].map(async route => {
        const delivered = await route.delivered();
        if (!delivered || !route.current()) return;
        for (const { mail, review } of entries) {
          if (review?.route === route && delivered.has(review.id)) approved.add(mail.id);
        }
      })).then(() => ({
        approved,
        // A clear replaces the journal, even if the seat was reused. Check
        // again synchronously when consuming *any* of this pane's mail.
        current: () => !disposed && !closed(paneId) && inboxes.get(paneId) === entries
          && [...routes].every(route => route.current()),
      }));
    },

    announce(paneId, kind, body, quiet = false) {
      enqueue({
        id: mintId(),
        kind,
        body,
        from: { kind: "host" },
        toPaneId: paneId,
        at: now(),
        ...(quiet && { quiet }),
      });
      drain();
    },

    takeAtTurnEnd(paneId, activity, door = "turn-boundary") {
      // A pane being closed takes nothing more: what waits for it goes with
      // the forget, and its senders hear so once.
      if (closed(paneId)) return [];
      const taken: Mail[] = [];
      drainQueue(paneId, taken, door, activity);
      // Whatever is left (a held prompt, a fresh notice) still needs its
      // timer, and the queue just moved under it.
      drain();
      return taken;
    },

    keptForATurn(paneId, activity) {
      const pane = activityAt(paneId, activity);
      return (queues.get(paneId) ?? []).filter((mail) => waitsForATurn(mail, "outside-turn", pane)).length;
    },

    reconsider() {
      drain();
    },

    wakeLost(paneId) {
      // The cadence is for a nudge that MAY have gone missing. This one did,
      // and waiting it out would only leave the pane deaf for its length.
      lastWakeAt.delete(paneId);
      lostWakes.add(paneId);
      drain();
    },

    restore(messages) {
      for (let i = messages.length - 1; i >= 0; i -= 1) {
        const mail = messages[i];
        // Handed to a pane that was closed since: its queue is not brought
        // back. The sender hears it once, however often it comes back.
        if (closed(mail.toPaneId)) {
          log.info("web:mail", `came back for a closed pane: ${trace(mail)}`);
          if (!bounced.has(mail.id)) {
            bounced.add(mail.id);
            if (mail.from.kind !== "pane" || !closed(mail.from.pane.paneId)) pushNotice(closedNotice(mail, mintId(), now()));
          }
          continue;
        }
        log.info("web:mail", `put back, nobody took it: ${trace(mail)}`);
        const queue = queues.get(mail.toPaneId);
        if (!queue) {
          queues.set(mail.toPaneId, [mail]);
        } else if (isStandingContext(mail.kind)) {
          // Only the NEWEST statement of a standing context is true. The
          // window is ordinary: a briefing is handed over, the pane restarts
          // without reading it, the session-start announce puts the current
          // roster in the queue, and only then does the transport report the
          // old answer unread. Standing context never expires, so an agent
          // handed both would read a superseded team first — and if its role
          // changed across that restart, act on it.
          //
          // Compared by TIME, not by position. Nothing says the queued one is
          // the newer: the transport arms one watchdog per reply file, so
          // several put-backs arrive in the order they were WRITTEN, oldest
          // first. Asking "is one already waiting?" dropped the arriving
          // message every time and left the pane holding the stale briefing —
          // worse than the raw unshift it replaced.
          //
          // `enqueue` states the same rule for the arriving direction; there
          // it is trivially true, because what arrives is always newest.
          const newer = queue.some(
            (waiting) => waiting.kind === mail.kind && waiting.at >= mail.at,
          );
          if (newer) {
            log.info("web:mail", `dropped on the way back, superseded: ${trace(mail)}`);
          } else {
            for (let at = queue.length - 1; at >= 0; at -= 1) {
              if (queue[at].kind === mail.kind) queue.splice(at, 1);
            }
            queue.unshift(mail);
          }
        } else {
          queue.unshift(mail);
        }
        // Withdrawing the entry withdraws the ask with it — one of the
        // things a derived answer costs nothing to keep in step, where a
        // ledger beside the inbox needed its own line here.
        const held = inboxes.get(mail.toPaneId);
        const at = held?.findIndex((entry) => entry.mail.id === mail.id) ?? -1;
        if (held && at >= 0) held.splice(at, 1);
      }
      drain();
    },

    findSent(fromPaneId, id) {
      for (const queue of queues.values()) {
        const found = queue.find((mail) => sentBy(mail, fromPaneId, id));
        if (found) return found;
      }
      for (const held of inboxes.values()) {
        const found = held.find((entry) => sentBy(entry.mail, fromPaneId, id));
        if (found) return found.mail;
      }
      return undefined;
    },

    cancel(fromPaneId, id) {
      // The queue first, because that is where a message nobody has come for
      // still is. Found here, it never reached anyone.
      for (const [paneId, queue] of queues) {
        const at = queue.findIndex((mail) => sentBy(mail, fromPaneId, id));
        if (at < 0) continue;
        const [mail] = queue.splice(at, 1);
        if (queue.length === 0) queues.delete(paneId);
        reopenDebt(mail);
        log.info("web:mail", `cancelled before delivery: ${trace(mail)}`);
        drain();
        return { kind: "cancelled" };
      }
      // Then the journal. `unread` there means a process read it and then
      // died: the words went with its context, and the only thing that could
      // put them in a head again is a catch-up that has not happened. Taking
      // the entry away is what stops it.
      for (const [paneId, held] of inboxes) {
        const at = held.findIndex((entry) => sentBy(entry.mail, fromPaneId, id));
        if (at < 0) continue;
        const entry = held[at];
        if (entry.state !== "unread") {
          log.info("web:mail", `too late to cancel, already read: ${trace(entry.mail)}`);
          return { kind: "too-late" };
        }
        held.splice(at, 1);
        if (held.length === 0) inboxes.delete(paneId);
        reopenDebt(entry.mail);
        log.info("web:mail", `cancelled before a restarted pane caught up: ${trace(entry.mail)}`);
        drain();
        return { kind: "cancelled" };
      }
      // Neither place. The caller has already been told this id is theirs, so
      // the message was evicted between that answer and this call — the same
      // ending as too-late, and for the same reason: the deck cannot take
      // back what it no longer has.
      return { kind: "too-late" };
    },

    inbox(paneId, options) {
      if (options?.reviews && !options.reviews.current()) return { messages: [], waiting: 0 };
      const messages: Mail[] = [];
      let carried = 0;
      /** Whether one more message of this size still fits. Checked AFTER the
       * first is taken, so a single message longer than the whole budget is
       * readable instead of blocking everything behind it forever. */
      const fits = (body: string) =>
        messages.length === 0 || carried + body.length <= limits.handoverChars;
      const take = (mail: Mail) => {
        messages.push(mail);
        carried += mail.body.length;
      };

      // Anything this pane was handed but has not confirmed comes first — it
      // has been waiting longest by definition.
      const held = inboxes.get(paneId) ?? [];
      const readable = (entry: InboxEntry) => !entry.review || (
        !disposed && !closed(paneId) && entry.review.route.current() && options?.reviews?.approved.has(entry.mail.id)
      );
      const unread = held.filter((entry) => entry.state === "unread" && readable(entry));
      for (const entry of unread) {
        if (!fits(entry.mail.body)) break;
        witnessRead(entry);
        take(entry.mail);
      }

      // Then the queue, and ONLY as far as this answer will carry. Emptying
      // it wholesale moved messages into a journal that is capped at fifty
      // and swept from the front, so a backlog could evict the very mail a
      // restarted agent had come back for — and whatever the budget left
      // behind was stranded there, out of reach of the turn-boundary
      // hand-over, which reads the queue and nothing else.
      //
      // Which refusals apply is the door's answer, not this call site's: a
      // permission prompt is about pushing AT a pane and this is the pane
      // asking, and standing context is held back from the TERMINAL, while
      // this answer travels as the call's own result.
      drainQueue(paneId, messages, "explicit-read");

      // Re-reading the journal is a different question, and it is asked from
      // the OTHER end: an agent whose context was rebuilt wants where things
      // stand now, not the oldest history the buffer happens to hold. It
      // cannot page — there is no cursor — so it says nothing is left rather
      // than inviting a call that would return the same thing again.
      if (options?.all) {
        const recent: Mail[] = [];
        let carriedBack = 0;
        for (let i = held.length - 1; i >= 0; i -= 1) {
          const entry = held[i];
          if (!readable(entry)) continue;
          if (recent.length > 0 && carriedBack + entry.mail.body.length > limits.handoverChars) {
            break;
          }
          witnessRead(entry);
          carriedBack += entry.mail.body.length;
          recent.unshift(entry.mail);
        }
        drain();
        return { messages: recent, waiting: 0 };
      }

      // A notice may have been queued above, and the queue just moved under
      // whatever timer was armed for it.
      drain();
      return { messages, waiting: waitingFor(paneId, options?.reviews?.approved ?? new Set()) };
    },

    waiting(paneId) {
      return waitingFor(paneId);
    },

    retain(liveIds) {
      drop((paneId) => !liveIds.has(paneId));
    },

    forget(paneIds) {
      drop((paneId) => paneIds.has(paneId));
    },

    clear(paneId) {
      // A replacement session needs a new grant, even in the same seat.
      const held = inboxes.get(paneId);
      if (held?.some(entry => entry.review)) inboxes.set(paneId, held.filter(entry => !entry.review));
      // The process that read this pane's mail is gone, and its context with
      // it — so as far as the agent about to start is concerned, none of it
      // has been read. Saying so is what lets it catch up on its first ask
      // instead of silently missing what it was told. What it already
      // ANSWERED stays answered: that was a fact about the pane, not about
      // the process, and reopening it would invite a second answer.
      for (const entry of inboxes.get(paneId) ?? []) {
        // Standing context is the exception, and it has to be: the deck
        // re-states a briefing on every fresh session, so un-reading the old
        // one leaves the pane holding TWO — and the newer one arrives
        // already read, so an ordinary catch-up hands back only the stale
        // one. `enqueue` supersedes a briefing in the queue for this reason;
        // the journal has no such rule, so it must not resurrect them.
        if (entry.state === "read" && !isStandingContext(entry.mail.kind)) {
          entry.state = "unread";
        }
      }
      // A nudge was aimed at the process that just retired. The next one
      // starts fresh and is owed one of its own — most of all here, since a
      // restarted pane is exactly the pane that has forgotten everything.
      lastWakeAt.delete(paneId);
      lostWakes.delete(paneId);
      promptOverAt.delete(paneId);
    },

    dispose() {
      disposed = true;
      for (const unsubscribe of unsubscribes) unsubscribe();
      cancelTimer?.();
      cancelTimer = null;
    },
  };
}
