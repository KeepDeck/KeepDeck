import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DeckState, Project } from "../domain/deck";
import { deckState, team, teamedProject } from "../domain/deck/reducer.testSupport";
import type { arrangementSubscribe, FeedAnswer } from "../ipc/arrangement";
import type { Chrome } from "../ipc/generated/arrangement/Chrome";
import type { Feed } from "../ipc/generated/arrangement/Feed";
import type { Snapshot } from "../ipc/generated/arrangement/Snapshot";
import { log } from "../ipc/log";
import { styledDocument } from "../styles/testSupport";
import { createArrangementFeed, FEED_RETRY_MS, probeChrome, type ArrivedAnswer } from "./arrangementFeed";
import { createDeckStore, type DeckStore } from "./deckStore";
import { RESUBSCRIBE_MS } from "./keptSubscription";

/** The chrome the stage of step 0 was laid in — its fixture's, which the
 *  arrangement crate holds its frames to. */
const fixture = join(__dirname, "../../crates/arrangement/impl/src/domain/frame/parity.json");
function fixtureChrome(): unknown {
  const parsed: unknown = JSON.parse(readFileSync(fixture, "utf8"));
  return typeof parsed === "object" && parsed !== null ? Reflect.get(parsed, "chrome") : null;
}

const CHROME: Chrome = {
  gap: 6,
  padding: { top: 0, right: 6, bottom: 6, left: 6 },
  header: 28,
  border: 1,
  trayRow: 30,
  strip: 58,
  bar: 30,
};

/** Settles the promises queued so far. */
const flush = () => vi.advanceTimersByTimeAsync(0);

/** The feed door's answer to a message it numbered `n`. */
function numbered(n: number): FeedAnswer {
  return { kind: "answered", fed: { kind: "numbered", n } };
}

/** The feed door's answer to an arrival: on disk. */
const SAVED: FeedAnswer = { kind: "answered", fed: { kind: "arrived", arrival: { kind: "saved" } } };

/** No answer from the feed door. */
const UNREACHABLE: FeedAnswer = { kind: "fault", fault: { kind: "unreachable" } };

/** No answer to an arrival, as the feed tells it. */
const UNANSWERED: ArrivedAnswer = { kind: "fault", fault: { kind: "unreachable" } };

/** A fork seated after its source. */
const FORK = { team: "team-1", pane: "pane-4", after: "pane-1" };

/** `ws-1` with two teams: team-1 holds pane-1, its lead, and pane-2; team-2
 *  holds pane-3. */
const TWO_TEAMS = (): Project => {
  const project = teamedProject("ws-1", ["pane-1", "pane-2", "pane-3"]);
  return {
    ...project,
    teams: [team("team-1"), team("team-2")],
    panes: project.panes.map((pane) => {
      if (pane.id === "pane-1") return { ...pane, team: { teamId: "team-1", role: "lead", roleId: null } };
      if (pane.id === "pane-3") return { ...pane, team: { teamId: "team-2", role: "lead", roleId: null } };
      return pane;
    }),
  };
};

/** The rosters of TWO_TEAMS, as the machine is told them. */
const TWO_ROSTERS = [
  {
    team: "team-1",
    members: [
      { pane: "pane-1", seat: { address: "lead", roleId: null } },
      { pane: "pane-2", seat: { address: "pane-2", roleId: null } },
    ],
  },
  { team: "team-2", members: [{ pane: "pane-3", seat: { address: "lead", roleId: null } }] },
];

/** The deck as it stands with `project` in place of its one project. */
const withProject = (store: DeckStore, project: Project): DeckState => ({ ...store.getSnapshot(), projects: [project] });

/** The feed's doors, each call of the feed door held until the test answers
 *  it, and the snapshot channel it opened. */
function doors() {
  let onSnapshot: ((snapshot: Snapshot) => void) | null = null;
  const calls: { message: Feed; answer: (answer: FeedAnswer) => void }[] = [];
  let answered = 0;
  const feed = vi.fn((message: Feed) => new Promise<FeedAnswer>((answer) => calls.push({ message, answer })));
  const subscribe = vi.fn<typeof arrangementSubscribe>(async (listener) => {
    onSnapshot = listener;
  });
  return {
    doors: { feed, subscribe },
    /** What was sent so far, in order. */
    sent: () => calls.map(({ message }) => message),
    /** The kinds of what was sent so far, in order. */
    kinds: () => calls.map(({ message }) => message.kind),
    /** Answer the oldest call not answered yet. */
    answer(answer: FeedAnswer) {
      const call = calls[answered];
      if (call === undefined) throw new Error("no call waits for an answer");
      answered += 1;
      call.answer(answer);
    },
    hear(seen: number, read = true) {
      if (onSnapshot === null) throw new Error("nothing subscribed to the snapshot");
      onSnapshot({ seen, read, teams: [] });
    },
  };
}

/** Whether `promise` has settled, as of now — and with what. */
function settled<T>(promise: Promise<T>): () => { done: boolean; value: T | undefined } {
  let done = false;
  let value: T | undefined;
  void promise.then((settledWith) => {
    done = true;
    value = settledWith;
  });
  return () => ({ done, value });
}

describe("probeChrome", () => {
  it("reads the stage's chrome off the app's styles: the fixture's grid and tray row, a pane's header and border, the strip and the deck's bar", () => {
    const chrome = probeChrome(styledDocument());
    expect(chrome).toEqual(CHROME);
    expect({ gap: chrome?.gap, padding: chrome?.padding, trayRow: chrome?.trayRow }).toEqual(fixtureChrome());
  });

  it("takes its probe down once read", () => {
    const doc = styledDocument();
    const before = doc.body.innerHTML;
    probeChrome(doc);
    expect(doc.body.innerHTML).toBe(before);
  });

  it("reads the strip's width and the deck's bar's height, what the reference window gives up around the stage", () => {
    const doc = styledDocument();
    for (const sheet of doc.querySelectorAll("style")) {
      sheet.textContent = (sheet.textContent ?? "")
        .replace(/^(\.strip \{[^}]*?)width: 58px;/m, "$1width: 64px;")
        .replace(/^(\.deck__bar \{[^}]*?)height: 30px;/m, "$1height: 36px;");
    }
    expect(probeChrome(doc)).toEqual({ ...CHROME, strip: 64, bar: 36 });
  });

  it("reads nothing, and names what it could not read, when a class it needs is not in the cascade", () => {
    const warn = vi.spyOn(log, "warn");
    const doc = styledDocument();
    for (const sheet of doc.querySelectorAll("style")) {
      sheet.textContent = (sheet.textContent ?? "").replace(/^\.strip \{/m, ".strip-gone {");
    }
    expect(probeChrome(doc)).toBeNull();
    expect(warn).toHaveBeenCalledWith("web:arrangement", "chrome unread: strip");
    warn.mockRestore();
  });
});

describe("createArrangementFeed", () => {
  const disposals: (() => void)[] = [];
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    for (const dispose of disposals.splice(0)) dispose();
    vi.useRealTimers();
  });

  /** The feed over the real deck store holding `project`, its doors held. */
  function rig(project: Project = TWO_TEAMS()) {
    const machine = doors();
    const store = createDeckStore(deckState({ projects: [project], activeId: project.id }));
    const feed = createArrangementFeed({ ...machine.doors, deck: store });
    feed.start();
    disposals.push(() => feed.dispose());
    return { machine, store, feed };
  }

  /** TWO_TEAMS with pane-4 joined to team-1. */
  const joined = (): Project => {
    const project = TWO_TEAMS();
    return { ...project, panes: [...project.panes, { id: "pane-4", agentType: "claude", team: { teamId: "team-1", role: "impl-1", roleId: null } }] };
  };

  /** A rig whose deck's members the door numbered 2, past the chrome's 1. */
  async function membered(project: Project = TWO_TEAMS()) {
    const deck = rig(project);
    deck.feed.chrome(CHROME);
    deck.feed.members("loaded");
    await flush();
    deck.machine.answer(numbered(1));
    await flush();
    deck.machine.answer(numbered(2));
    await flush();
    return deck;
  }

  describe("the deck's members", () => {
    it("are told only once the feed is told to, with how the deck loaded: every team, its members in the deck's order, each with its seat — once", async () => {
      const { machine, feed } = rig();
      feed.chrome(CHROME);
      await flush();
      machine.answer(numbered(1));
      await flush();
      expect(machine.sent()).toEqual([{ kind: "chrome", chrome: CHROME }]);

      feed.members("quarantined");
      await flush();
      expect(machine.sent()[1]).toEqual({ kind: "deck", loaded: "quarantined", rosters: TWO_ROSTERS });
      machine.answer(numbered(2));
      feed.members("loaded");
      await flush();
      expect(machine.kinds()).toEqual(["chrome", "deck"]);
    });

    it("go only once the door answered the message before them: the next message never before the last is answered", async () => {
      const { machine, feed } = rig();
      feed.chrome(CHROME);
      feed.members("loaded");
      await flush();
      expect(machine.kinds()).toEqual(["chrome"]);
      machine.answer(numbered(1));
      await flush();
      expect(machine.kinds()).toEqual(["chrome", "deck"]);
    });

    it("tell a team again only when its members part from those told: not on a change that leaves them, nor before the deck's members are", async () => {
      const { machine, feed, store } = rig();
      // Before the deck's members: the deck is told as it stands then.
      store.dispatch({ type: "hydrate", state: withProject(store, joined()) });
      await flush();
      expect(machine.sent()).toEqual([]);
      feed.members("loaded");
      await flush();
      const [deck] = machine.sent();
      expect(deck.kind === "deck" && deck.rosters[0].members.map(({ pane }) => pane)).toEqual(["pane-1", "pane-2", "pane-4"]);
      machine.answer(numbered(1));
      await flush();

      // A change that leaves every team's members: nothing.
      store.dispatch({ type: "renamePane", projectId: "ws-1", paneId: "pane-2", name: "Build" });
      await flush();
      expect(machine.kinds()).toEqual(["deck"]);

      // pane-4 leaves team-1: team-1 again, and only it.
      store.dispatch({ type: "hydrate", state: withProject(store, TWO_TEAMS()) });
      await flush();
      expect(machine.sent()[1]).toEqual({ kind: "roster", ...TWO_ROSTERS[0] });
      machine.answer(numbered(2));
      await flush();

      // team-2 goes: told with no members.
      const project = TWO_TEAMS();
      store.dispatch({
        type: "hydrate",
        state: withProject(store, { ...project, teams: [team("team-1")], panes: project.panes.filter(({ id }) => id !== "pane-3") }),
      });
      await flush();
      expect(machine.sent()[2]).toEqual({ kind: "roster", team: "team-2", members: [] });
      expect(machine.sent()).toHaveLength(3);
    });

    it("feeds a changed seat when the same deck write also moves the selection", async () => {
      const { machine, store } = await membered();
      store.dispatchAll([
        {
          type: "settleRoster", projectId: "ws-1", teamId: "team-2", name: "team-2",
          members: [{ paneId: "pane-3", role: "lead", roleId: "chief" }],
        },
        { type: "selectPane", projectId: "ws-1", paneId: "pane-3" },
      ]);
      expect(machine.sent().slice(2)).toEqual([
        { kind: "roster", team: "team-2", members: [{ pane: "pane-3", seat: { address: "lead", roleId: "chief" } }] },
      ]);
    });
  });

  describe("a fork's arrival", () => {
    it("is told only after the deck's members, and answered as the machine answered it", async () => {
      const { machine, feed } = rig();
      const arrived = settled(feed.arrived(FORK));
      await flush();
      expect(machine.sent()).toEqual([]);

      feed.members("loaded");
      await flush();
      expect(machine.kinds()).toEqual(["deck"]);
      machine.answer(numbered(1));
      await flush();
      expect(machine.sent()[1]).toEqual({ kind: "arrived", ...FORK });
      expect(arrived().done).toBe(false);

      machine.answer(SAVED);
      await flush();
      expect(arrived()).toEqual({ done: true, value: { kind: "answered", arrival: { kind: "saved" } } });
    });

    it("finding the chain waiting to send a message again — or waiting in it when it starts to — is answered at once that no answer came, and never sent", async () => {
      const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
      const { machine, feed } = rig();
      feed.members("loaded");
      const waiting = settled(feed.arrived(FORK));
      await flush();
      machine.answer(UNREACHABLE);
      await flush();
      expect(waiting()).toEqual({ done: true, value: UNANSWERED });

      const late = settled(feed.arrived(FORK));
      await flush();
      expect(late()).toEqual({ done: true, value: UNANSWERED });
      expect(machine.kinds()).toEqual(["deck"]);

      // The deck's members get through a second later: an arrival goes again.
      await vi.advanceTimersByTimeAsync(FEED_RETRY_MS);
      machine.answer(numbered(1));
      await flush();
      const next = settled(feed.arrived(FORK));
      await flush();
      expect(machine.kinds()).toEqual(["deck", "deck", "arrived"]);
      machine.answer(SAVED);
      await flush();
      expect(next().value).toEqual({ kind: "answered", arrival: { kind: "saved" } });
      warn.mockRestore();
    });

    it("the door gave no answer to is answered so, sent no more, and the chain goes on", async () => {
      const { machine, feed, store } = await membered();
      const arrived = settled(feed.arrived(FORK));
      await flush();
      machine.answer(UNREACHABLE);
      await flush();
      expect(arrived()).toEqual({ done: true, value: UNANSWERED });

      await vi.advanceTimersByTimeAsync(FEED_RETRY_MS * 3);
      expect(machine.kinds()).toEqual(["chrome", "deck", "arrived"]);
      store.dispatch({ type: "hydrate", state: withProject(store, joined()) });
      await flush();
      expect(machine.kinds()).toEqual(["chrome", "deck", "arrived", "roster"]);
    });
  });

  it("sends a message the door gave no number again a second later, and nothing after it before it gets through", async () => {
    const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
    const { machine, feed } = rig();
    feed.chrome(CHROME);
    feed.members("loaded");
    await flush();
    machine.answer(UNREACHABLE);
    await flush();
    expect(warn).toHaveBeenCalledWith("web:arrangement", "feeding the chrome got no number");

    // A second: not a millisecond sooner, and the deck's members wait. The
    // second in figures, so the rule holds its own length.
    await vi.advanceTimersByTimeAsync(999);
    expect(machine.kinds()).toEqual(["chrome"]);
    await vi.advanceTimersByTimeAsync(1);
    expect(machine.kinds()).toEqual(["chrome", "chrome"]);
    machine.answer(numbered(1));
    await flush();
    expect(machine.kinds()).toEqual(["chrome", "chrome", "deck"]);

    machine.answer(UNREACHABLE);
    await flush();
    expect(warn).toHaveBeenCalledWith("web:arrangement", "feeding the deck got no number");
    await vi.advanceTimersByTimeAsync(FEED_RETRY_MS);
    expect(machine.kinds()).toEqual(["chrome", "chrome", "deck", "deck"]);
    warn.mockRestore();
  });

  describe("taken()", () => {
    it("opens once a snapshot says the machine read its shapes and took the deck's members — not on the chrome", async () => {
      const { machine, feed } = rig();
      feed.chrome(CHROME);
      const taken = settled(feed.taken());
      await flush();
      machine.answer(numbered(1));
      machine.hear(1);
      await flush();
      expect(taken().done, "the chrome taken, the deck's members not sent").toBe(false);

      feed.members("loaded");
      await flush();
      machine.answer(numbered(2));
      machine.hear(2, false);
      await flush();
      expect(taken().done, "the shapes not read").toBe(false);
      machine.hear(2);
      await flush();
      expect(taken().done).toBe(true);
    });

    it("opens when the snapshot that took the deck's members came before the door's answer", async () => {
      const { machine, feed } = rig();
      feed.members("loaded");
      const taken = settled(feed.taken());
      await flush();
      machine.hear(4);
      await flush();
      expect(taken().done, "no number to have seen yet").toBe(false);
      machine.answer(numbered(4));
      await flush();
      expect(taken().done).toBe(true);
    });

    it("waits for everything sent as of its call: a team told after it does not hold it, one told before does", async () => {
      const { machine, feed, store } = await membered();
      const before = settled(feed.taken());
      store.dispatch({ type: "hydrate", state: withProject(store, joined()) });
      const after = settled(feed.taken());
      await flush();
      expect(machine.kinds()).toEqual(["chrome", "deck", "roster"]);
      machine.hear(2);
      await flush();
      expect(before().done).toBe(true);
      expect(after().done, "the roster not answered").toBe(false);
      machine.answer(numbered(3));
      await flush();
      expect(after().done, "the roster not seen").toBe(false);
      machine.hear(3);
      await flush();
      expect(after().done).toBe(true);
    });

    it("waits for the deck's members on a page whose chrome did not read, which feeds nothing for it", async () => {
      const { machine, feed } = rig();
      const taken = settled(feed.taken());
      feed.chrome(null);
      await flush();
      expect(machine.sent()).toEqual([]);
      expect(taken().done).toBe(false);
      feed.members("loaded");
      await flush();
      machine.answer(numbered(1));
      machine.hear(1);
      await flush();
      expect(taken().done).toBe(true);
    });
  });

  it("holds the last snapshot heard: none before the first, then the same object until another is heard", async () => {
    const { machine, feed } = rig();
    expect(feed.snapshot()).toBeNull();
    await flush();
    machine.hear(1);
    const first = feed.snapshot();
    expect(first).toEqual({ seen: 1, read: true, teams: [] });
    expect(feed.snapshot()).toBe(first);
    machine.hear(2, false);
    expect(feed.snapshot()).toEqual({ seen: 2, read: false, teams: [] });
  });

  it("subscribes again a second after a subscription that failed, and opens taken() on what the new one hears", async () => {
    const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
    const machine = doors();
    machine.doors.subscribe.mockRejectedValueOnce(new Error("no app"));
    const feed = createArrangementFeed({ ...machine.doors, deck: createDeckStore() });
    disposals.push(() => feed.dispose());
    feed.start();
    const taken = settled(feed.taken());
    feed.members("loaded");
    await flush();
    machine.answer(numbered(3));
    await flush();
    expect(machine.doors.subscribe).toHaveBeenCalledTimes(1);
    expect(warn).toHaveBeenCalledWith("web:arrangement", expect.stringContaining("no app"));

    // A second: not a millisecond sooner.
    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS - 1);
    expect(machine.doors.subscribe).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(machine.doors.subscribe).toHaveBeenCalledTimes(2);

    machine.hear(3);
    await flush();
    expect(taken().done).toBe(true);
    warn.mockRestore();
  });

  it("sends nothing more once disposed, and answers an arrival waiting in the chain that no answer came", async () => {
    const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
    const { machine, feed, store } = rig();
    feed.chrome(CHROME);
    feed.members("loaded");
    const arrived = settled(feed.arrived(FORK));
    await flush();
    feed.dispose();
    await flush();
    expect(arrived()).toEqual({ done: true, value: UNANSWERED });
    machine.answer(UNREACHABLE);
    store.dispatch({ type: "hydrate", state: withProject(store, joined()) });
    await vi.advanceTimersByTimeAsync(FEED_RETRY_MS * 3);
    expect(machine.kinds()).toEqual(["chrome"]);
    expect(await feed.arrived(FORK)).toEqual(UNANSWERED);
    warn.mockRestore();
  });

  it("subscribes no more once disposed", async () => {
    const machine = doors();
    machine.doors.subscribe.mockRejectedValue(new Error("no app"));
    const warn = vi.spyOn(log, "warn").mockImplementation(() => {});
    const feed = createArrangementFeed({ ...machine.doors, deck: createDeckStore() });
    feed.start();
    await flush();
    feed.dispose();
    await vi.advanceTimersByTimeAsync(RESUBSCRIBE_MS * 3);
    expect(machine.doors.subscribe).toHaveBeenCalledTimes(1);
    warn.mockRestore();
  });
});
