import { describe, expect, it } from "vitest";
import type { PaneActivity } from "../status";
import type { Mail, MailSender } from "./message";
import type { MailKind } from "./message";
import { configureRoleCatalog, headAddress, teamRoles, type TeamRole } from "./roles";
import {
  MAIL_LIMITS,
  awaitsAnswer,
  decideDelivery,
  decideHandover,
  doorName,
  sendRefusal,
  waitsForATurn,
  droppedNotice,
  forgottenNotice,
  closedNotice,
  isOverdue,
  isResponse,
  kindGuidance,
  overdueNotice,
  WHEN_MAIL_LANDS,
} from "./policy";

/** The lead of team-1 — a case about another standing says its own role. */
const sender: MailSender = {
  paneId: "pane-1",
  workspaceId: "ws-1",
  label: "Agent 1",
  role: "lead",
  team: { id: "team-1" },
};

const SENT_AT = 1_000;

function mail(over: Partial<Mail> = {}): Mail {
  return {
    id: "mail-1",
    kind: "question",
    body: "which signature does the port take?",
    from: { kind: "pane", pane: sender },
    toPaneId: "pane-2",
    at: SENT_AT,
    ...over,
  };
}

const working: PaneActivity = { state: "working", since: 1 };
const asking: PaneActivity = { state: "waiting", since: 1, reason: "question" };
const approving: PaneActivity = { state: "waiting", since: 1, reason: "permission" };
const done: PaneActivity = { state: "done", at: 1, interrupted: false };
const failed: PaneActivity = { state: "failed", at: 1, error: "rate_limit" };

describe("what a kind means for an answer", () => {
  // The whole vocabulary in one table, because the two predicates are each
  // other's mirror and the pair is only right if read together: what leaves
  // the reader owing a response, and what pays that off. A kind added to the
  // union without a row here is a compile error at the table, which is the
  // point of writing it out rather than testing two or three cases.
  const kinds: Array<[MailKind, { awaits: boolean; responds: boolean }]> = [
    // A work order and a question each expect something back.
    ["task", { awaits: true, responds: false }],
    ["question", { awaits: true, responds: false }],
    // An answer closes what the sender was asked, and opens nothing.
    ["answer", { awaits: false, responds: true }],
    // A note merely informs — nobody is waiting on it.
    ["note", { awaits: false, responds: false }],
    // The deck's own voice. An agent can send neither, and neither can be
    // answered: there is no pane behind them.
    ["undelivered", { awaits: false, responds: false }],
    ["team", { awaits: false, responds: false }],
  ];

  for (const [kind, expected] of kinds) {
    it(`${kind}: ${expected.awaits ? "awaits an answer" : "awaits nothing"}, ${
      expected.responds ? "is a response" : "is not a response"
    }`, () => {
      expect(awaitsAnswer(kind)).toBe(expected.awaits);
      expect(isResponse(kind)).toBe(expected.responds);
    });
  }

  it("never counts one kind as both an open ask and its own answer", () => {
    // The two halves of one rule: something that closes a debt cannot also
    // create one, or a pair would owe each other forever on one message.
    for (const [kind] of kinds) {
      expect(awaitsAnswer(kind) && isResponse(kind)).toBe(false);
    }
  });
});

describe("decideDelivery", () => {
  it("wakes into a running turn — the nudge is the only thing the terminal carries", () => {
    // An agent with no labelled channel gets the wake and nothing else, and
    // gets it at once: none of the deferrals below can ever be repaid at
    // that pane's boundaries.
    expect(decideDelivery(mail(), working)).toEqual({ kind: "wake" });
  });

  it("wakes a pane parked on a question, which the message probably answers", () => {
    expect(decideDelivery(mail(), asking)).toEqual({ kind: "wake" });
  });

  it("wakes a finished pane, starting a new turn", () => {
    expect(decideDelivery(mail(), done)).toEqual({ kind: "wake" });
    expect(decideDelivery(mail(), failed)).toEqual({ kind: "wake" });
  });

  it("holds a briefing whatever the pane is doing — it may only arrive labelled", () => {
    // A briefing is context, not a summons: pasted into a composer it reads
    // as something the person typed, which contradicts the only thing it
    // says. There is no receiver state that makes typing it in acceptable,
    // so this outranks every rule below — including the ones that would
    // otherwise deliver.
    const briefing = mail({ kind: "team" });
    for (const activity of [working, asking, done, failed, undefined]) {
      expect(decideDelivery(briefing, activity), String(activity?.state)).toEqual({
        kind: "hold",
        reason: "labelled-only",
      });
    }
    // And having a labelled channel does not change it: a nudge is a
    // keystroke too, and spending one to make an agent come asking for pure
    // context is the same intrusion in a thinner disguise. A starting agent
    // gets its briefing from its own SessionStart instead.
    for (const activity of [working, asking, done, failed, undefined]) {
      expect(
        decideDelivery(briefing, activity, true),
        String(activity?.state),
      ).toEqual({ kind: "hold", reason: "labelled-only" });
    }
  });

  it("still wakes what a pane is meant to ACT on", () => {
    // The counterpart, and the reason the rule above is about kinds rather
    // than about the deck being the speaker: a task, an answer or a delivery
    // report exists to move the receiver, and the wake is the only thing
    // that rouses an idle CLI so it can come and be moved.
    for (const kind of ["task", "question", "answer", "note", "undelivered"] as const) {
      expect(decideDelivery(mail({ kind }), done), kind).toEqual({ kind: "wake" });
    }
  });

  it("holds at a permission prompt — the one state where text answers a menu", () => {
    expect(decideDelivery(mail(), approving)).toEqual({
      kind: "hold",
      reason: "permission",
    });
  });

  it("tries a pane that reports nothing, rather than waiting on it", () => {
    // The bug that made the feature look broken. A status reporter speaks
    // on turn events, so a pane sitting idle at its prompt reports NOTHING
    // — and holding it meant waiting for an activity change a silent pane
    // never produces. Observed live: a task to an idle teammate sat
    // undelivered until a person typed into it by hand. Whether the nudge
    // can actually be typed is the channel's question, and the channel is
    // the one thing that can answer it.
    expect(decideDelivery(mail(), undefined)).toEqual({ kind: "wake" });
  });

  it("answers from the pane and the message alone — no clock reaches it", () => {
    // Age used to outrank every verdict here, and a message older than the
    // window was destroyed: a teammate running a ten-minute build lost
    // everything written to it, on the argument that a correction arriving
    // after the action it meant to stop is worse than none. That argument is
    // the RECEIVER's to make — it is the only party that knows what the
    // message says — so the clock moved out of this decision entirely and
    // became something the SENDER is told ([`isOverdue`]).
    //
    // Still worth asserting with the clock gone from the signature, because
    // `mail.at` arrives on the message: reading it against `Date.now()` is
    // the one way a clock could come back without anything to review.
    const fresh = mail();
    const old = mail({ at: 0 });
    for (const activity of [working, asking, done, failed, approving, undefined]) {
      for (const asks of [false, true]) {
        expect(
          decideDelivery(old, activity, asks),
          `${String(activity?.state)} / asks=${asks}`,
        ).toEqual(decideDelivery(fresh, activity, asks));
      }
    }
  });

  it("waits for a turn boundary whatever the message expects", () => {
    // The channel split: a running turn is the one state where a BETTER way
    // in is coming, because the agent asks the deck when the turn ends and
    // an answer given there is labelled rather than pasted.
    //
    // The kinds are asserted TOGETHER, and their being indistinguishable is
    // the point. Mail expecting an answer used to wait 45 seconds and then
    // be typed at anyway, on the theory that asking somebody for something
    // is worth a turn of its own. It buys no turn: the keystroke joins the
    // CLI's input queue behind whatever the person was typing, and takes
    // their unsent text with it when it finally submits. The kind still
    // decides who is left owing an answer — it decides nothing here.
    for (const kind of ["task", "question", "answer", "note", "undelivered"] as const) {
      expect(decideDelivery(mail({ kind }), working, true), kind).toEqual({
        kind: "hold",
        reason: "turn-boundary",
      });
    }
  });

  it("waits only while a turn is RUNNING — nothing else brings a boundary", () => {
    // Waiting buys a free ride on a boundary that is coming anyway. An idle
    // agent fires no hook, so waiting on one is pure latency: measured at
    // exactly 45 seconds for a lead's three answers, which arrived 11
    // seconds after it had stopped.
    expect(decideDelivery(mail(), working, true)).toEqual({
      kind: "hold",
      reason: "turn-boundary",
    });
    for (const activity of [done, failed, asking, undefined]) {
      expect(decideDelivery(mail(), activity, true), String(activity?.state)).toEqual({
        kind: "wake",
      });
    }
    // ...and a permission prompt outranks it, hook or not.
    expect(decideDelivery(mail(), approving, true)).toEqual({
      kind: "hold",
      reason: "permission",
    });
  });
});

describe("isOverdue", () => {
  it("reads the limits it is given, not only the shipped ones", () => {
    // Guards against the bound being read from the module constant instead
    // of the argument — a bug no default-limits test can see.
    const limits = { undeliveredMs: 10, handoverChars: 100 };
    expect(isOverdue(mail(), SENT_AT + 10, limits)).toBe(true);
    expect(isOverdue(mail(), SENT_AT + 9, limits)).toBe(false);
  });
});

describe("waitsForATurn", () => {
  it("keeps work from a hook outside any turn unless a turn is running to act on it", () => {
    // claude compacting an idle session: its SessionStart would take a task
    // into a context nothing reads, booked read, nudged no more.
    for (const kind of ["task", "question", "answer", "note"] as const) {
      for (const activity of [done, failed, asking, undefined]) {
        expect(waitsForATurn(mail({ kind }), "outside-turn", activity), `${kind} ${activity?.state}`).toBe(true);
      }
      // Compacted mid-turn: the turn carries on with what it was handed.
      expect(waitsForATurn(mail({ kind }), "outside-turn", working), kind).toBe(false);
    }
  });

  it("lets standing context through whenever it arrives, and every other door alone", () => {
    // A briefing is what the agent should know, not something to do — the
    // session start is the moment it was waiting for.
    expect(waitsForATurn(mail({ kind: "team" }), "outside-turn", done)).toBe(false);
    for (const door of ["turn-boundary", "explicit-read"] as const) {
      for (const activity of [working, done, undefined]) {
        expect(waitsForATurn(mail({ kind: "task" }), door, activity), `${door} ${activity?.state}`).toBe(false);
      }
    }
  });

  it("names each door in its own words", () => {
    expect(new Set((["turn-boundary", "outside-turn", "explicit-read"] as const).map(doorName)).size).toBe(3);
  });
});

describe("when a message is said to land", () => {
  it("names both doors mail leaves a queue by, and every sender-facing sentence says so", () => {
    // A turn boundary hands mail over, and so does the reader's own read —
    // to a pane mid-turn as well. A text that named only the first told a
    // sender less than the truth.
    expect(decideHandover(working, "explicit-read")).toBe("hand");
    expect(WHEN_MAIL_LANDS).toContain("turn boundary");
    expect(WHEN_MAIL_LANDS).toContain("reads its mail");
    expect(kindGuidance(["task", "note"])).toContain(WHEN_MAIL_LANDS);
  });
});

describe("decideHandover", () => {
  it("holds a pane at a prompt from a hook outside any turn, as at a turn boundary", () => {
    expect(decideHandover(approving, "outside-turn")).toBe("hold");
    expect(decideHandover(done, "outside-turn")).toBe("hand");
  });

  it("shares the one clause it has with the terminal's verdict, rather than copying it", () => {
    // A pane parked on a permission prompt is unsafe to PUSH at, and a hook's
    // answer is printed into the session. Copied into the application owner
    // once, this made a reason to hold that the terminal path honoured and
    // this one — the path a briefing exclusively uses — silently ignored.
    expect(decideHandover(approving, "turn-boundary")).toBe("hold");
    expect(decideDelivery(mail(), approving)).toEqual({
      kind: "hold",
      reason: "permission",
    });
    expect(decideHandover(done, "turn-boundary")).toBe("hand");
  });

  it("hands to a pane at a prompt when the PANE is the one asking", () => {
    // The whole of what the door decides. An answer to a call the agent made
    // travels back as that call's result, touching neither the terminal nor
    // the session's input — so the clause about pushing at a parked pane has
    // nothing to apply to.
    //
    // It used to be a boolean the call site passed, which says which
    // behaviour the caller wanted rather than which situation it is in. Both
    // doors are asserted here for that reason: the pair is the rule, and one
    // of them alone would pass with the argument ignored.
    expect(decideHandover(approving, "explicit-read")).toBe("hand");
    expect(decideHandover(approving, "turn-boundary")).toBe("hold");
    for (const activity of [working, done, failed, asking, undefined]) {
      expect(decideHandover(activity, "explicit-read"), String(activity?.state)).toBe(
        "hand",
      );
      expect(decideHandover(activity, "turn-boundary"), String(activity?.state)).toBe(
        "hand",
      );
    }
  });

  it("hands over the standing context the other channel refuses to touch", () => {
    // The one place the two verdicts MUST differ: a briefing is held from the
    // terminal forever and delivered here, because this is the moment it was
    // waiting for — through either door, since neither is the terminal.
    const briefing = mail({ kind: "team", at: 0 });
    expect(decideHandover(done, "turn-boundary")).toBe("hand");
    expect(decideHandover(done, "explicit-read")).toBe("hand");
    expect(decideDelivery(briefing, done)).toEqual({
      kind: "hold",
      reason: "labelled-only",
    });
  });

  it("no longer refuses a message for its age, on either path", () => {
    // Age used to destroy: a message older than the window was dropped and
    // its sender told it never arrived, so a teammate running a long build
    // lost everything written to it. Whether stale content is still worth
    // acting on is the RECEIVER's judgement — the deck does not know what
    // the message says — and its sender is told it is waiting instead.
    const old = mail({ at: 0 });
    const now = MAIL_LIMITS.undeliveredMs * 10;
    expect(decideHandover(done, "turn-boundary")).toBe("hand");
    expect(decideDelivery(old, done)).toEqual({ kind: "wake" });
    expect(isOverdue(old, now)).toBe(true);
  });

  it("keeps no clock at all on a briefing", () => {
    // An agent that takes no turn for an hour is exactly the one that would
    // otherwise be told its briefing is overdue, when the briefing is what
    // it is missing.
    const briefing = mail({ kind: "team", at: 0 });
    expect(isOverdue(briefing, MAIL_LIMITS.undeliveredMs * 100)).toBe(false);
  });
});

describe("sendRefusal", () => {
  /** A seat on the team, at `address`, naming no role beside it. */
  const at = (address: string) => ({ address, roleId: null });

  it("lets only a role that hands out work send a task, and tells any other sender who on its team does", () => {
    // The rule that makes the power mean something rather than describe
    // something. Told but unenforced, it lasts exactly until the first agent
    // decides it disagrees.
    const team = [at("lead"), at("impl-1"), at("impl-2")];
    const lead = { ...sender, role: "lead" };
    const impl = { ...sender, role: "impl-1" };
    expect(sendRefusal(lead, null, "pane-2", "task", team)).toBeNull();
    expect(sendRefusal(impl, null, "pane-2", "task", team)).toEqual({ kind: "not-yours-to-assign", sender: "ungranted", assigners: ["lead"] });
    // Everything else it may say to anyone: a member that can only be
    // spoken to is not a member, and reporting back is the whole point.
    for (const kind of ["question", "answer", "note"] as const) {
      expect(sendRefusal(impl, null, "pane-2", kind, team), kind).toBeNull();
    }
  });

  it("judges the power, not where a role stands: a working role that hands out work sends a task, a head whose role does not is refused", () => {
    // Read off the seat, not the address alone: a head of the user's own is
    // at `lead` too, and one whose role was deleted must not pass for the
    // built-in. Each role with the powers ITS file names — never a copy of
    // the built-in lead, whose powers a file of one's own does not carry.
    const shipped = teamRoles();
    const head = headAddress();
    const own = (id: string, standing: TeamRole["standing"], grants: TeamRole["grants"]): TeamRole => ({
      id,
      pseudonym: standing === "leads" ? head : id,
      label: id,
      summary: "s",
      charter: ["c"],
      repeatable: standing !== "leads",
      standing,
      grants,
    });
    configureRoleCatalog([...shipped, own("chief", "leads", ["assignWork"]), own("boss", "leads", []), own("pm", "reports", ["assignWork"])], head);
    try {
      const atHead = { ...sender, role: "lead" };
      const team = [{ address: "lead", roleId: "boss" }, at("pm-1"), at("impl-1")];
      expect(sendRefusal(atHead, "chief", "pane-2", "task", team)).toBeNull();
      expect(sendRefusal({ ...sender, role: "pm-1" }, null, "pane-2", "task", team)).toBeNull();
      // A head whose role hands out none is told who does: pm-1, not itself.
      expect(sendRefusal(atHead, "boss", "pane-2", "task", team)).toEqual({ kind: "not-yours-to-assign", sender: "ungranted", assigners: ["pm-1"] });
      // Told its role is not known, not to ask the head — it is the head.
      expect(sendRefusal(atHead, "gone", "pane-2", "task", team)).toEqual({ kind: "not-yours-to-assign", sender: "unknown" });
    } finally {
      configureRoleCatalog(shipped, head);
    }
  });

  it("refuses a pane mailing itself — a loop of one, and it never ends", () => {
    expect(sendRefusal(sender, null, sender.paneId, "note", [])).toEqual({ kind: "self-addressed" });
  });

  it("tells a refused peer that nobody on its flat team hands out work, not to go ask a lead", () => {
    // A flat team of built-in peers has nobody whose role assigns, and
    // sending the peer to a lead would name a member that is not there.
    const peer = { ...sender, role: "peer-1" };
    expect(sendRefusal(peer, null, "pane-2", "task", [at("peer-1"), at("peer-2")])).toEqual({
      kind: "not-yours-to-assign",
      sender: "ungranted",
      assigners: [],
    });
  });

  it("calls a self-addressed task self-addressed, not somebody else's to assign", () => {
    // Order matters, and only one order is honest: the sender's mistake is
    // the address, and telling an implementer to go ask the lead about a
    // message it wrote to ITSELF would send it off to bother a teammate
    // over nothing.
    const impl = { ...sender, role: "impl-1" };
    expect(sendRefusal(impl, null, impl.paneId, "task", [at("lead"), at("impl-1")])).toEqual({
      kind: "self-addressed",
    });
  });

  it("never refuses for how long the exchange has already run", () => {
    // A depth counter used to, and the ninth message of an ordinary
    // unattended exchange is where it bit — see [`sendRefusal`] for why it
    // is gone rather than recalibrated. Nothing here may reintroduce a
    // memory of what came before: this answer is a function of one message.
    const impl = { ...sender, role: "impl-1" };
    for (let round = 0; round < 100; round += 1) {
      expect(sendRefusal(impl, null, "pane-2", "answer", []), `round ${round}`).toBeNull();
    }
  });
});

describe("the reports owed to a sender", () => {
  it("tells a sender its message is waiting, and that nothing was lost", () => {
    const notice = overdueNotice(mail({ kind: "task" }), "mail-9", 5_000);
    expect(notice).toMatchObject({
      id: "mail-9",
      kind: "undelivered",
      from: { kind: "host" },
      toPaneId: sender.paneId,
      replyTo: "mail-1",
      at: 5_000,
    });
    expect(notice?.body).toContain("task");
    // The distinction the whole change turns on: a sender that reads
    // "dropped" re-sends, and a lead already did exactly that off a weaker
    // signal — it read `delivered: false` as failure and went looking for
    // whether its teammates were alive.
    expect(notice?.body).toContain("nothing to re-send");
    expect(notice?.body).toContain(WHEN_MAIL_LANDS);
  });

  it("says plainly when a message really was lost", () => {
    // The one way that still happens, and it is about a queue with no end in
    // sight rather than about a clock.
    expect(droppedNotice(mail({ kind: "task" }), "mail-9", 5_000)?.body).toContain(
      "Dropped",
    );
  });

  it("says a forgotten message ARRIVED, and asks for it again", () => {
    // The distinction a sender acts on. "Never collected" sends it looking
    // for a delivery failure that did not happen; what actually happened is
    // that the receiver has it, never answered, and the deck has stopped
    // tracking the pair — so the useful instruction is to ask again.
    const notice = forgottenNotice(mail({ kind: "question" }), "mail-9", 5_000);
    expect(notice?.body).toContain("reached that agent");
    expect(notice?.body).toContain("ask again");
    expect(notice?.body).not.toContain("never collected");
    expect(notice).toMatchObject({ kind: "undelivered", replyTo: "mail-1" });
  });

  it("says a message handed to an agent that was then closed is gone, and where to go instead", () => {
    const notice = closedNotice(mail({ kind: "task" }), "mail-9", 5_000);
    expect(notice?.body).toContain("was closed before it read it");
    expect(notice?.body).toContain("Write to somebody else");
    expect(notice).toMatchObject({ kind: "undelivered", replyTo: "mail-1" });
  });

  it("owes nothing for a report about a report", () => {
    // Otherwise every undelivered notice mints another one, forever. The
    // kind is the whole guard — there is no counter behind it to catch what
    // this misses.
    expect(overdueNotice(mail({ kind: "undelivered" }), "mail-9", 5_000)).toBeNull();
    expect(droppedNotice(mail({ kind: "undelivered" }), "mail-9", 5_000)).toBeNull();
    expect(forgottenNotice(mail({ kind: "undelivered" }), "mail-9", 5_000)).toBeNull();
    expect(closedNotice(mail({ kind: "undelivered" }), "mail-9", 5_000)).toBeNull();
  });

  it("owes nothing when the host was the sender", () => {
    expect(overdueNotice(mail({ from: { kind: "host" } }), "mail-9", 5_000)).toBeNull();
    expect(droppedNotice(mail({ from: { kind: "host" } }), "mail-9", 5_000)).toBeNull();
  });
});
