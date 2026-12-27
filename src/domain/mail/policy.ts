/**
 * When a message may reach its pane, and who may write to whom.
 *
 * Pure by construction: every answer here is a function of the message, the
 * receiver's OBSERVED activity and the clock. Queues, timers, retries and
 * the writing itself belong to the application owner — which is what lets
 * these rules be tested without a deck, a PTY or a running agent.
 */
import type { PaneActivity } from "../status";
import type { Mail, MailKind, MailSender } from "./message";
import { holdersOf, roleOfSeat, seatMay, type TeamSeat } from "./roles";

export interface MailLimits {
  /** How long a message stays worth delivering after it was spoken. */
  undeliveredMs: number;
  /** How much teammate BODY text may leave the queue at one turn boundary,
   * in characters.
   *
   * The per-message cap lives with the framing; this is the other half, and
   * it has to live here because only the queue's owner can bound a BATCH
   * without losing anything. Whatever does not fit stays queued for the next
   * ask, so the pane reads its mail over a few turns instead of taking one
   * enormous injection — which is what a sender in a loop produces.
   *
   * Bodies as SENT, not as framed: the queue holds messages, and what a
   * plugin's renderer does with them (a quote marker per line, a header per
   * message, an envelope around the lot) is not visible from here. The framed
   * text is therefore somewhat larger — the same order, not the same
   * number — so this is a bound on what an agent can make another agent
   * read, not an exact byte budget for a request. */
  handoverChars: number;
}

/**
 * The shipped bounds.
 *
 * `undeliveredMs` — five minutes is long enough for a person to answer a
 * permission prompt they are actually looking at, and short enough that a
 * course correction ("stop, don't do that") cannot land after the thing was
 * already approved. That case is the whole reason a held message needs a
 * clock: late is worse than never, because never can be reported back.
 *
 * `handoverChars` — 32 000 is two full-size messages, or a great many
 * ordinary ones, and it is a CEILING rather than a target: a hand-over
 * always carries at least one message, however long, so nothing can be
 * stuck behind the bound. It exists because the receiver pays for every
 * character in its next turn, and the sender chooses how many there are.
 */
export const MAIL_LIMITS: MailLimits = {
  undeliveredMs: 5 * 60_000,
  handoverChars: 32_000,
};

/** Why a message is still sitting undelivered. Every one resolves on its own
 * — when the user answers the prompt, when the turn ends, when the agent
 * comes asking — which is why none of them is a failure. */
export type MailHoldReason =
  /** The pane is parked on a permission prompt. */
  | "permission"
  /** The agent asked its user something, and the answer is the user's. */
  | "question"
  /** A turn is running, and this agent asks the deck for its mail when one
   * ends. Waiting costs nothing: the boundary is coming by definition, and
   * what it buys is a labelled envelope instead of a keystroke typed at
   * somebody mid-sentence. */
  | "turn-boundary";

/**
 * Whether this kind is standing CONTEXT rather than traffic between agents.
 *
 * One split, and both of the rules that matter fall out of it.
 *
 * TRAFFIC — a task, a question, an answer, a note, a delivery report — is one
 * agent talking to another and carrying an expectation: the point is that the
 * receiver ACTS. So waking an idle pane by typing into it is crude but
 * honest, and so is a clock, because acting late can be worse than not
 * acting at all. "Stop, don't do that" arriving after it was done is the
 * failure the delivery window exists to prevent.
 *
 * CONTEXT — a briefing — is neither. It states where a pane STANDS.
 *
 * It is never typed in: pasted, it reads as something the person wrote,
 * which is the exact opposite of the only thing it says. It wakes a pane as
 * any message does — only a typed nudge for it waits for the pane to be at
 * its prompt, not merely up ([`mayWakeFor`]) — and the agent takes it as context rather
 * than as words to act on (each CLI's renderer splits the two).
 *
 * And it never expires, because it cannot go stale. A briefing is as true an
 * hour later as it was when the team formed — and an agent that takes no
 * turn of its own for an hour is exactly the one that would lose it. Then the
 * first message from a teammate wakes it and arrives WITHOUT the standing it
 * needs to make sense of who is asking. Traffic keeps the clock; context
 * waits as long as it takes.
 */
export function isStandingContext(kind: MailKind): boolean {
  return kind === "team";
}

/**
 * Whether the deck may wake a pane for `mail` now, given whether that wake
 * is `typed` into its terminal, what the pane last said, and whether it
 * `saysWhenUp` at all.
 *
 * Not for what the message says — for when it arrives. A TUI that is still
 * starting keeps a typed line but loses its Enter: a shared codex pane did,
 * and whatever was typed next was glued to the nudge and sent as one
 * prompt. Mail reaches a pane as it starts all the time — its briefing, and
 * the task its lead sends right after adding it — so a typed nudge waits
 * until the agent has said it is up; codex and kimi say so once their TUI
 * is (OSC 7501), before anybody has written to them. A pane launched unable
 * to report never will, and is typed for at once.
 *
 * A briefing waits for more: the pane at its prompt, not merely up. It is
 * standing context, and a turn already running collects it.
 *
 * A wake that types nothing — a doorbell its agent's plugin answers, a Mod
 * starting the turn from inside — may come at once. Briefings once waited
 * for a turn instead, and an idle opencode pane moved into a team sat an
 * hour without knowing.
 *
 * Quiet mail wakes nobody, either way.
 */
export function mayWakeFor(
  mail: Mail,
  typed: boolean,
  activity: PaneActivity | undefined,
  saysWhenUp: boolean,
): boolean {
  if (mail.quiet) return false;
  if (!typed) return true;
  if (isStandingContext(mail.kind)) return atItsPrompt(activity);
  // `started` is minted only for a pane that will report, so it holds
  // whatever `saysWhenUp` reads in the moment a plan is rebuilt.
  if (activity === undefined) return !saysWhenUp;
  return activity.state !== "started";
}

/** Why [`mayWakeFor`] woke nobody for `mail`, in the words a log line
 * wants. */
export function wakeHeldFor(mail: Mail): string {
  if (mail.quiet) return "it waits for the pane's own next turn";
  return isStandingContext(mail.kind)
    ? "a briefing is typed for only at the pane's prompt"
    : "the pane has not said it is up";
}

/**
 * How long after a TUI says it is up before a line typed into it lands.
 *
 * kimi reports `idle` a moment before its editor takes keys, and a line
 * typed in between is dropped without a trace: measured on 2.10.1, up to
 * 45 ms on an idle machine and up to 100 ms under full CPU load. The deck
 * then re-nudges only after its whole cadence. A second is a wide margin
 * and nothing a person notices. codex reports it right before its first
 * frame, and a line typed at once lands; it waits too.
 */
export const SETTLE_AFTER_READY_MS = 1_000;

/**
 * The earliest moment a nudge TYPED into the pane lands, asked `at`: now,
 * unless the pane said it is up less than [`SETTLE_AFTER_READY_MS`] ago.
 */
export function typedNudgeAt(activity: PaneActivity | undefined, at: number): number {
  return activity?.state === "ready" ? Math.max(at, activity.since + SETTLE_AFTER_READY_MS) : at;
}

/** The agent has said it sits at its prompt with nothing running: up, or
 * its last turn over — however it ended. */
function atItsPrompt(activity: PaneActivity | undefined): boolean {
  const state = activity?.state;
  return state === "ready" || state === "done" || state === "failed";
}

/**
 * Whether RECEIVING this leaves the reader owing its sender a response.
 *
 * The cut is [`MailKind`]'s own: `task` and `question` interrupt — each
 * expects something back — while `note` merely informs and `answer` closes
 * what the reader itself asked. Only the first two can be outstanding, so
 * only they can be what a later answer is answering.
 *
 * Booking every kind was a defect, not an omission: a teammate's answer, or
 * an unbidden note, became a debt that the reader's next message spent, and
 * an unrelated question shipped labelled as a reply to it.
 */
export function awaitsAnswer(kind: MailKind): boolean {
  return kind === "task" || kind === "question";
}

/**
 * Whether SENDING this closes something the sender was asked.
 *
 * `answer` alone. A `question` back is a response in ordinary speech and the
 * implementer's charter invites one — but the deck cannot tell that question
 * from one opening a subject of its own, and treating both as responses made
 * a new topic spend a debt and arrive labelled as a reply to it. The
 * clarifying question simply gets no edge, which is the direction this whole
 * rule errs in: a missing edge shows somebody still waiting, a wrong one
 * hides it.
 *
 * `team` and `undelivered` are the deck's own voice and never sent by an
 * agent at all, so they fall out on the same side.
 */
export function isResponse(kind: MailKind): boolean {
  return kind === "answer";
}

/** When a queued message reaches its reader, said once for every text that
 * tells an agent: the two doors mail leaves a queue by are the reader's turn
 * boundary (its hook collects) and the reader's own read of its mail, which
 * hands over all it can carry, mid-turn or not. Texts that named only the
 * first told a sender less than the truth. */
export const WHEN_MAIL_LANDS = "the reader's next turn boundary, or the moment it reads its mail";

/**
 * What choosing a kind MEANS, in the words its sender needs.
 *
 * It used to say when a message would land, because [`decideDelivery`] read
 * the kind and a teammate mid-turn was interrupted for some kinds and not
 * others. Delivery no longer reads it at all, and the sentence promising the
 * interrupt outlived the interrupt by long enough to be quoted back at the
 * deck — so what it describes is now the one thing the kind still decides:
 * [`awaitsAnswer`], which is what the deck books as outstanding — a booking
 * that settles who a reply answers, and that no read shows a pane.
 *
 * Derived from the predicate rather than written beside it, so the sentence
 * cannot say one thing while the code does another. Two surfaces disagreeing
 * about how mail works is the defect this whole feature keeps producing —
 * and it is why the framing and the advice moved in here as well. Both were
 * hand-copied at the two call sites, both said "it decides when it lands",
 * and both had to be found by hand to stop saying it.
 */
export function kindGuidance(kinds: readonly MailKind[]): string {
  const named = (chosen: readonly MailKind[]) => chosen.join(" and ");
  // Written when both sides always held a pair; the flat-team filter can
  // leave ONE kind on a side, and "question interrupt it" read as a typo
  // in every briefing that carried it — so the verbs agree with their
  // subject.
  const one = (chosen: readonly MailKind[], single: string, plural: string) =>
    chosen.length === 1 ? single : plural;
  const asks = kinds.filter(awaitsAnswer);
  const rest = kinds.filter((kind) => !awaitsAnswer(kind));
  // Timing is said too, in its own sentence, because saying nothing about it
  // is what let the old promise stand unchallenged: a sender picking a kind
  // is looking for its effect, and will read one into the choice if the text
  // leaves the question open. It is now the same answer for every kind.
  return `${named(asks)} ${one(asks, "expects", "expect")} something back, and the deck books it as still on the reader until they answer; ${named(rest)} ${one(rest, "leaves", "leave")} nothing open. When it lands is not part of the choice: every kind waits for ${WHEN_MAIL_LANDS}, and a reader that is idle is roused because it would do neither on its own. Say what is true — a wrong kind either leaves you waiting on an answer nobody was asked for, or leaves a teammate owing one you never wanted.`;
}
export type MailVerdict =
  /**
   * Nudge the pane into taking a turn, and leave the message where it is.
   *
   * The terminal's ONE job, for every agent without exception. A turn
   * beginning fires the hook that asks the deck what is waiting, and the
   * message then arrives through the labelled channel — so the crude channel
   * carries a wake and never the words.
   *
   * That split is what makes a lost keystroke survivable. A second verdict
   * used to push the MESSAGE into the terminal, and it meant the submit could
   * fail and leave a teammate's task sitting in a composer, unsent, looking
   * to the deck exactly like a delivery: observed twice on claude. A wake
   * that fails to submit loses a nudge, and the message is still in the queue
   * for the next turn.
   *
   * The other half of why it is gone: a body could reach an agent that never
   * asked for one, and the deck then had to book it as delivered-but-unread.
   * A message is read when the agent came for it, and nothing the deck types
   * into a terminal can make that true.
   */
  | { kind: "wake" }
  | { kind: "hold"; reason: MailHoldReason };

/**
 * How the agent came for its mail.
 *
 * Not a label on the log line — the door is the only thing that decides
 * whether the permission clause applies, and until it had a name that fact
 * travelled as a boolean the CALLER set. A boolean says which behaviour the
 * caller wanted; this says which situation it is in, and the behaviour is
 * derived here. The difference shows the moment a third door arrives: it
 * takes a member, not a second flag beside the first.
 */
export type MailDoor = HookDoor
  /** The agent called for its mail itself. The words travel back as that
   * call's own result, which is the one route that touches neither the
   * terminal nor the session's input. */
  | "explicit-read";

/** The doors an agent's own hook comes through. */
export type HookDoor =
  /** The agent's own hook, asked as a turn ends. The deck is answering, but
   * the pane is still one the deck is pushing text AT — a hook's answer is
   * printed into the session — so the prompt clause holds here. */
  | "turn-boundary"
  /** The agent's own hook, asked OUTSIDE any turn of its own: a session
   * starting, resuming, or compacted while it sat idle. What it is handed
   * becomes context, and context is read only when a turn reads it — see
   * [`waitsForATurn`]. The prompt clause holds as at a turn boundary. */
  | "outside-turn";

/**
 * Whether `mail` may be handed over, given how the agent came for it.
 *
 * The clause it shares with [`decideDelivery`] is shared on purpose — it was
 * copied into the application owner once, and a fifth reason to hold would
 * then have been honoured on the terminal path and ignored on the labelled
 * one, which is the path a briefing exclusively uses.
 *
 * What it does NOT share is the rest: everything below the permission clause
 * in `decideDelivery` decides between the two channels, and this IS the
 * labelled channel. Standing context is the clearest case — held there,
 * delivered here, because this is the moment it was waiting for, and no door
 * changes that.
 */
export function decideHandover(
  activity: PaneActivity | undefined,
  door: MailDoor,
): "hand" | "hold" {
  // The pane is the one asking, so there is nothing to be unsafe about: a
  // permission prompt is a fact about pushing AT a pane, and an answer to a
  // call the agent made is not a push.
  if (door === "explicit-read") return "hand";
  return parkedOnAPrompt(activity) ? "hold" : "hand";
}

/**
 * Whether `mail` stays queued at this door, because nothing would act on it
 * there — stepped over, not a stop: what is behind it may still go.
 *
 * A hook outside any turn puts what it is handed into the agent's context
 * and starts nothing. Standing context belongs there whenever it arrives —
 * it is what the agent should know, not something to do. Work is different:
 * handed over to an idle session it is booked READ, so the deck stops
 * nudging and the sender stops being told it waits, while no turn will ever
 * act on it. claude 2.1.316 compacts an idle session before its prompt
 * cache expires, and that SessionStart took a lead's task into a pane that
 * then sat four hours without looking at it (task-589).
 *
 * A running turn is the exception: the session compacted mid-turn and the
 * turn carries on with what it was handed. Kept, work leaves through the
 * next boundary — a turn's own hook, or the turn the deck's nudge starts.
 */
export function waitsForATurn(
  mail: Mail,
  door: MailDoor,
  activity: PaneActivity | undefined,
): boolean {
  if (door !== "outside-turn" || isStandingContext(mail.kind)) return false;
  return activity?.state !== "working";
}

/** The door in the words a log line wants. Derived rather than passed beside
 * the door, because a caller free to name its own lane is a caller free to
 * name it something the door is not. */
export function doorName(door: MailDoor): string {
  switch (door) {
    case "turn-boundary":
      return "the turn-end hook";
    case "outside-turn":
      return "a hook outside any turn";
    case "explicit-read":
      return "an explicit read";
  }
}

/**
 * Whether `mail` has been waiting long enough that its SENDER should be told.
 *
 * It is a fact about the wait, not a verdict on the message, and that is the
 * whole of the change it records. This clock used to destroy: a message
 * older than the window was dropped and its sender told it never arrived —
 * so a teammate running a ten-minute build lost everything written to it, on
 * the argument that a correction arriving after the action it meant to stop
 * is worse than none.
 *
 * The argument is sound and belongs to the RECEIVER, who alone knows what
 * the message was about; the deck does not. What the deck can do is say when
 * a message it holds has been waiting, and let the receiver read it with its
 * age in view. Nothing is thrown away for being late.
 *
 * Standing context keeps no clock at all ([`isStandingContext`]): an agent
 * that takes no turn for an hour is exactly the one that would otherwise be
 * told its briefing is overdue, when the briefing is what it is missing.
 */
export function isOverdue(
  mail: Mail,
  now: number,
  limits: MailLimits = MAIL_LIMITS,
): boolean {
  return !isStandingContext(mail.kind) && hasWaitedOut(mail, now, limits);
}

/** Whether the delivery window has passed since `mail` was sent — the
 * message's own clock, the one its SENDER is told by ([`isOverdue`]). */
export function hasWaitedOut(
  mail: Mail,
  now: number,
  limits: MailLimits = MAIL_LIMITS,
): boolean {
  return now - mail.at >= limits.undeliveredMs;
}

/**
 * Whether the deck has nudged the pane for `mail` as long as it ever will:
 * a delivery window has passed. Past it the deck has said all it can, and
 * the message leaves with the pane's next turn. The same for every kind,
 * standing context included: it keeps no clock for its sender, but a pane
 * that has not come in that long is not listening to nudges.
 *
 * The window opens no earlier than the pane said it is up: a typed nudge is
 * held until then ([`mayWakeFor`]), and a pane that sat on a trust dialog or
 * a long resume past the window would otherwise come up to mail nobody
 * nudges it for. So every fresh `ready` opens it again for what is still
 * queued — claude's, after an idle compaction, too: one more nudge for mail
 * no turn has collected.
 *
 * Nor earlier than the user was done with the prompt the pane was parked on
 * (`promptOverAt`): nothing is typed at a prompt ([`decideDelivery`]), so one
 * that stood past the window would otherwise use up every nudge unsaid. A
 * turn that ran past it does not open it again: mail no turn collects would
 * then buy a new turn at the end of each one, without end.
 */
export function nudgingIsOver(
  mail: Mail,
  now: number,
  activity: PaneActivity | undefined,
  promptOverAt = -Infinity,
  limits: MailLimits = MAIL_LIMITS,
): boolean {
  const upAt = activity?.state === "ready" ? activity.since : -Infinity;
  return now - Math.max(mail.at, upAt, promptOverAt) >= limits.undeliveredMs;
}

/**
 * The one genuinely dangerous state, and it outranks everything below it.
 *
 * A permission prompt answers keystrokes by CHOOSING A MENU ITEM, so text
 * pushed there is not read as text at all — its characters answer the
 * prompt, and the tracker cannot see that happen, because a write like this
 * deliberately never enters the keystroke channel (`src/app/paneKeys.ts`).
 * Holding is the only safe answer, and it is why messages need a clock at
 * all. Arriving through a hook does not make answering one safe either: the
 * pane is still parked where keystrokes pick menu items.
 *
 * No activity at all is NOT this state, and treating it as any kind of hold
 * was once a bug of its own: a status reporter speaks on turn events, so a
 * pane sitting idle at its prompt reports nothing whatsoever.
 */
function parkedOnAPrompt(activity: PaneActivity | undefined): boolean {
  return activity?.state === "waiting" && activity.reason === "permission";
}

/**
 * What to do with a waiting message RIGHT NOW, given what the receiver is
 * doing. The message itself never enters into it.
 *
 * Called on every wake-up — a new message, a status change, a timer tick —
 * so it must answer from its arguments alone and never remember anything.
 */
export function decideDelivery(
  activity: PaneActivity | undefined,
  /** Whether this pane's agent ASKS the deck for its mail when a turn ends.
   * False for a CLI with no such hook, and for one whose plugin does not
   * render mail — either way nothing collects at that pane's boundaries and
   * the words have to be fetched through MCP. */
  asksAtTurnEnd = false,
): MailVerdict {
  // No clause for age, and none for the clock at all. A message that has
  // waited too long is a fact its SENDER is told about ([`isOverdue`]) — it
  // is not a reason to stop trying to deliver it, and the receiver is the
  // only party that can judge whether its contents still matter.
  // A pane waiting for its user is never typed at, and that outranks
  // everything below. At a permission prompt the characters pick a menu item
  // ([`parkedOnAPrompt`]); at a question the line and its Enter are sent as
  // the user's own answer, or — codex, whose turn runs on beside its
  // question — as a new prompt that throws the question away. The wait
  // ending is a status change, and that brings the next pass.
  if (activity?.state === "waiting") return { kind: "hold", reason: activity.reason };
  // No clause for the kind either: whether a pane should come for what
  // waits does not depend on what it is. Only WHEN a nudge may be typed for
  // it does, and that is asked after this ([`mayWakeFor`]).
  // An agent with NO labelled channel gets the nudge and nothing else: it
  // has to come and ask through MCP, and the wake line says so in words.
  //
  // Straight to the nudge, skipping every deferral below, because each of
  // them is a bet that a turn boundary will collect the message for free.
  // Nothing collects at this pane's boundaries — that is what having no
  // labelled channel MEANS — so deferring to one strands the message.
  if (!asksAtTurnEnd) return { kind: "wake" };
  // A turn is running, so a boundary is coming BY DEFINITION and the message
  // rides it for free. Waiting for one is therefore not a bet — it is the
  // one case where the free ride is certain, and it is unconditional: the
  // kind of the message does not enter into it.
  //
  // It used to. Mail expecting an answer waited 45 seconds and then nudged
  // anyway, on the theory that asking somebody for something is worth a turn
  // of its own. It is not, because a nudge into a RUNNING turn buys no turn:
  // the keystroke lands in the CLI's input queue, where it sits behind
  // whatever the person was typing and takes their unsent text with it when
  // it finally submits. The deck's own reminder destroying a half-written
  // message is a straight loss, and the boundary it was impatient for was
  // never more than seconds away.
  if (activity?.state === "working") {
    return { kind: "hold", reason: "turn-boundary" };
  }
  // Nudge the pane into a turn and let ITS OWN channel carry the words. The
  // message stays where it is: the terminal's job here is to wake, never to
  // deliver.
  return { kind: "wake" };
}

/**
 * The delivery report owed to the sender of a message that aged out, or null
 * when none is owed.
 *
 * A sender learns that its message is still sitting in a queue, rather than
 * being left to wonder — and, since nothing is dropped for being late, that
 * is all the report says. Two messages earn no report and both would be a
 * bug if they did: a report about a report is a chain that feeds itself, and
 * a host notice has no pane to report to.
 *
 * `id` and `at` come from the caller because minting and clock-reading are
 * the owner's, not the rule's — which is what keeps this testable.
 */
export function overdueNotice(mail: Mail, id: string, at: number): Mail | null {
  return reportToSender(
    mail,
    id,
    at,
    `Still waiting: your ${mail.kind} has not reached its pane yet — it is queued and will land at ${WHEN_MAIL_LANDS}. Nothing is lost and there is nothing to re-send.`,
  );
}

/**
 * The report owed when a message is dropped to keep a queue bounded.
 *
 * The one way a message is still lost, and it says so plainly. Age is no
 * longer a reason to drop anything ([`isOverdue`]), so what remains is a
 * pane that has taken nothing for so long that its queue would grow without
 * end — and there the oldest goes, because the newest is the one still worth
 * landing.
 */
export function droppedNotice(mail: Mail, id: string, at: number): Mail | null {
  return reportToSender(
    mail,
    id,
    at,
    `Dropped: your ${mail.kind} was never collected, and that agent has so much mail waiting — from everyone, not only you — that the oldest had to go. Re-sending puts you at the back of the same queue; take it up with your user instead.`,
  );
}

/**
 * The report owed when a DELIVERED message falls out of the receiver's
 * journal.
 *
 * Different from [`droppedNotice`] in the one way that matters to a sender:
 * this message arrived. What is gone is the deck's memory of it — so an
 * answer arriving now cannot be tied back to it, and nothing is tracking
 * that it went unanswered. Telling that sender its message was never
 * collected would send it looking for a delivery failure that did not
 * happen, and the honest instruction is the opposite one: ask again.
 */
export function forgottenNotice(mail: Mail, id: string, at: number): Mail | null {
  return reportToSender(
    mail,
    id,
    at,
    `Forgotten: your ${mail.kind} reached that agent and was never answered, and it has been handed so much mail since that the deck no longer tracks it. An answer now will not be tied back to it — ask again if you still need one.`,
  );
}

/**
 * The report owed when a message handed over to an agent comes back unread
 * after that agent was closed.
 *
 * Neither dropped nor forgotten: it was on its way, the hand-over failed,
 * and there is nobody left to hand it to. The honest instruction is that
 * nothing more reaches that agent — write to somebody else.
 */
export function closedNotice(mail: Mail, id: string, at: number): Mail | null {
  return reportToSender(
    mail,
    id,
    at,
    `Not delivered: the agent your ${mail.kind} was for was closed before it read it, and nothing more reaches it. Write to somebody else if it still matters.`,
  );
}

/** The shape all three reports share. See [`overdueNotice`] for why two of
 * the three possible senders get nothing. */
function reportToSender(mail: Mail, id: string, at: number, body: string): Mail | null {
  if (mail.from.kind !== "pane" || mail.kind === "undelivered") return null;
  return {
    id,
    kind: "undelivered",
    body,
    from: { kind: "host" },
    toPaneId: mail.from.pane.paneId,
    at,
    replyTo: mail.id,
  };
}

/** Why a send was refused, carried as data so presentation can word it
 * honestly. `not-yours-to-assign` carries who the sender can turn to: the
 * members of its team whose roles hand out work, or — for a seat whose role
 * the catalog cannot place — nobody but its user. Not where it stands: a
 * standing says nothing of who assigns once a role's powers are its own. */
export type SendRefusal =
  | { kind: "self-addressed" }
  /** A sender whose role the catalog cannot place: its user is the one to
   * ask, not a teammate. */
  | { kind: "not-yours-to-assign"; sender: "unknown" }
  /** A sender whose role grants no handing out of work, with the addresses
   * on its team whose roles do — none when nobody there does now. */
  | { kind: "not-yours-to-assign"; sender: "ungranted"; assigners: string[] };

/**
 * Why this send is refused, or null when nothing stands in its way.
 *
 * Both refusals ask who is writing to whom, and neither depends on what came
 * before — which is why this needs no state, no clock and no limits: it is a
 * question about one message, answerable from the message alone.
 *
 * **There is deliberately no bound on how long an exchange may run.** There
 * was one, and what it did is worth recording against its return: a counter
 * a pane inherited from the message that woke it, growing by one per send
 * and refusing past eight.
 *
 * It moved only on RECEIPT, so it counted turnarounds rather than messages —
 * an agent nobody answered could write without limit, while an exchange
 * where both sides actually replied spent the budget fastest. It lived on
 * the pane rather than on the conversation, so unrelated threads shared it
 * and one refusal muted that pane toward the whole deck. It reset on nothing
 * short of the pane's process, so an administrative notice at hop zero was
 * the only thing that ever cleared it. And because the blocked side's
 * silence stopped advancing the other side's counter, its end state was one
 * pane mute for the rest of its life while the other kept sending happily
 * into it — the exact opposite of what a loop guard should produce. A team
 * left to work unattended, which is the point of the feature, reached it on
 * the ninth message.
 *
 * The risk it was aimed at is real: two agents can politely answer each
 * other all night, and each CLI's own guard sees only itself. But that is a
 * question of SPEND, and spend is not counted in messages — nor is mail the
 * only way to burn it, since nothing here bounds a tool loop or a
 * forty-minute build. It belongs where the deck already counts tokens, not
 * in the rules about who may write to whom.
 *
 * Said plainly, because "belongs elsewhere" reads too easily as "handled
 * elsewhere": nothing implements it today. The deck warns on a provider's
 * usage window and stops nothing, here or anywhere else. That is the same
 * position mail was already in — the counter never bounded volume, only
 * turnarounds — but it is a gap, not a delegation.
 */
export function sendRefusal(
  from: MailSender,
  /** The role beside the sender's address as it spoke, when its place held
   * another than the address spells: the head of `chief` speaks at `lead`. */
  roleId: string | null,
  toPaneId: string,
  /** What is being sent. Only `task` is restricted. */
  kind: MailKind,
  /** The seats on the sender's team, as they stand: who it can turn to. */
  team: readonly TeamSeat[],
): SendRefusal | null {
  const seat = { address: from.role, roleId };
  // A pane mailing itself wakes itself, forever, for money. There is no
  // legitimate shape of it — anything an agent wants to tell itself, it can
  // simply keep thinking.
  if (from.paneId === toPaneId) return { kind: "self-addressed" };
  // A task is a WORK ORDER, and only a role that hands out work gives those.
  // This is the rule that makes the power mean something rather than
  // describe something: told-but-unenforced, it lasts until the first
  // agent decides it disagrees.
  if (kind === "task" && !seatMay(seat, "assignWork")) {
    // A seat whose role the catalog cannot place — one since lost, the
    // head's included — is sent to its user: a teammate cannot give it a
    // role. Everyone else is told who on its team does hand out work.
    if (roleOfSeat(seat) === null) return { kind: "not-yours-to-assign", sender: "unknown" };
    return { kind: "not-yours-to-assign", sender: "ungranted", assigners: holdersOf(team, "assignWork") };
  }
  return null;
}
