/**
 * What a team is told about itself as it stands: where the member sits, who
 * its teammates are and what each is FOR, who runs the board and who hands
 * out work. All of it changes while a role stays; what holds for as long as
 * the role does is [`roleInstructions`].
 *
 * Who may stand on a team, and whether a roster is a team, are the role
 * catalog's, in Rust; this reads a team as it stands.
 */
import { listed } from "../domain/listed";
import { holdersOf, roleOfSeat, seatMay, type TeamSeat } from "../domain/mail";

/** A name or a summary somebody typed, as one line. The briefing is
 * KeepDeck's own voice and every line of it reads as KeepDeck's, so a line
 * break inside a name would put its author's words in that voice. No rename
 * and no role file is refused for one, so it is folded here: any space, any
 * control character, and Unicode's line and paragraph separators. */
function oneLine(text: string): string {
  return text.replace(/[\s\p{Cc}]+/gu, " ").trim();
}

/** One line of the roster: an address, and what that teammate is FOR — the
 * role its seat holds, so the head of `chief` is described as `chief`. A
 * role the catalog cannot account for still gets a line — the address works
 * either way, and leaving a teammate off the roster is worse than describing
 * it thinly. */
function rosterLine(seat: TeamSeat): string {
  const known = roleOfSeat(seat);
  const address = oneLine(seat.address);
  return known ? `  ${address} — ${oneLine(known.role.summary)}` : `  ${address}`;
}

/** Members as a sentence names them, each by its address on one line. */
function named(addresses: readonly string[], conjunction: "or" | "and"): string {
  return listed(addresses.map(oneLine), conjunction);
}

/** Who runs the board on this team, to a member that does and to one that
 * does not. Nothing to say to the only one who does. */
function boardLine(seat: TeamSeat, mates: readonly TeamSeat[]): string[] {
  const runners = holdersOf(mates, "manageBoard");
  if (seatMay(seat, "manageBoard")) return runners.length > 0 ? [`You run the board with ${named(runners, "and")}.`] : [];
  return [
    runners.length > 0
      ? `The board is run by ${named(runners, "and")}: who takes a task, how urgent it is, and accepting it.`
      : "Nobody on this team runs the board right now.",
  ];
}

/**
 * Whose task is work: the OTHER members whose roles hand it out, the head's
 * or not. A member that hands out work with nobody else doing so receives no
 * work order at all — its own task is refused as self-addressed — so it is
 * told none, rather than that a task from itself is its work.
 *
 * A peer is told its team is flat — its OWN standing. Derived from "is a
 * head present" instead, a head whose spawn failed or whose pane closed left
 * its reports members hearing "equals" under a charter saying they report.
 */
function workLine(seat: TeamSeat, mates: readonly TeamSeat[]): string[] {
  const assigners = holdersOf(mates, "assignWork");
  if (assigners.length > 0) return [`A task from ${named(assigners, "or")} is work assigned to you.`];
  if (seatMay(seat, "assignWork")) return [];
  return [
    roleOfSeat(seat)?.role.standing === "peer"
      ? "Teammates are equals here: nobody assigns work."
      : "Nobody on this team hands out work right now.",
  ];
}

/**
 * Where the member at `seat` stands on `team`, among `everySeat`.
 *
 * An agent cannot work any of this out for itself: nothing about its own
 * process says it has teammates, and the roster command only helps someone
 * who already suspects there is a roster.
 *
 * Addresses, not pane ids or titles: the address is the only name that
 * stays put, and it is the thing the receiver will type back — never a
 * role's name, which for a role at a built-in's pseudonym reaches nobody.
 */
export function teamBriefing(team: string, seat: TeamSeat, everySeat: readonly TeamSeat[]): string {
  const mine = roleOfSeat(seat);
  // An address stored before addresses had a grammar may hold anything, a
  // line break too. It is folded where it is shown and nowhere before: a
  // role is read off the seat as stored, as the mail gate reads it, or the
  // fold itself could give a seat powers the gate refuses it.
  const mates = everySeat.filter((other) => other.address !== seat.address);
  return [
    // "KeepDeck team" every time, never a bare "team". Asked what its team
    // was, a briefed agent answered about its OWN mechanisms instead —
    // Claude Code has native Agent Teams and its own subagent types, and
    // the word already means those to it. An unqualified "team" does not
    // reach past what the agent thinks it already knows. A quote inside the
    // name must not end the quotes it stands in.
    `You are on the KeepDeck team "${oneLine(team).replace(/"/g, "'")}", as "${oneLine(seat.address)}"${mine ? ` — the ${oneLine(mine.role.label)}` : ""}.`,
    mates.length
      ? `The rest of the KeepDeck team, each at the address to write to:\n${mates.map(rosterLine).join("\n")}`
      : "You are its only member so far.",
    ...boardLine(seat, mates),
    ...workLine(seat, mates),
  ].join("\n");
}
