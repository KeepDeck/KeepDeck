// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import type { ProjectRef } from "../../domain/projectInstance";
import type { Frame } from "../../ipc/generated/arrangement/Frame";
import type { FrameAsk } from "../../ipc/generated/arrangement/FrameAsk";
import { stageAsks } from "../../presentation/stage/frameKey";
import { shownFrame } from "../../app/stageFrames.test-support";
import { answersTo, callsOf, useHost } from "./host";
import { quitAfter, startDeck, type Deck } from "./deck";

/**
 * The stage's frames, end to end on the app itself: the page's chrome and
 * its deck's members fed to the arrangement's machine through its door, the
 * machine's snapshot heard on the page's channel, and the frames the stage
 * lays its teams in asked of the real frame door — before the deck they are
 * for is written, and before a deck the page boots over is shown. What is
 * waited for is the machine's own word: the number its door answered the
 * deck's members with, a snapshot's `seen`, a frame in.
 */
describe("the stage's frames, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;

  afterEach(() => {
    deck?.dispose();
    deck = null;
  });

  /** The number the feed door answered a message with, as the tape says
   * it — null for an answer that is no number. */
  function numberOf(answer: unknown): number | null {
    return isJsonRecord(answer) && answer.kind === "numbered" && typeof answer.n === "number" ? answer.n : null;
  }

  /** What a page heard of the arrangement, read off the tape from `mark`,
   * where the page started: the number the door answered its deck's members
   * with, the place on the tape of the first snapshot on its own channel
   * that reached that number, the `seen` of every snapshot it heard there,
   * and where on the tape it called the frame door. The page sends its feed
   * one message at a time, each once the last was answered, so its answers
   * line up with its calls. */
  function arrangementSince(mark: number) {
    const h = host();
    const deckAt = callsOf(h, "arrangement_feed", mark).findIndex(
      (call) => isJsonRecord(call) && isJsonRecord(call.message) && call.message.kind === "deck",
    );
    const fed = deckAt < 0 ? null : numberOf(answersTo(h, "arrangement_feed", mark)[deckAt]);
    const asked = callsOf(h, "arrangement_subscribe", mark)[0];
    const channel = isJsonRecord(asked) && typeof asked.onSnapshot === "string" ? Number(asked.onSnapshot.replace("__CHANNEL__:", "")) : null;
    const snapshots: { at: number; seen: number }[] = [];
    const frameCalls: number[] = [];
    h.tape.forEach(({ way, line }, at) => {
      if (at < mark) return;
      if (way === "page →" && line.includes('"cmd":"arrangement_frame"')) frameCalls.push(at);
      if (way !== "← host" || !line.startsWith('{"channel"')) return;
      const said: unknown = JSON.parse(line);
      const message = isJsonRecord(said) && said.channel === channel ? said.message : null;
      if (isJsonRecord(message) && typeof message.seen === "number") snapshots.push({ at, seen: message.seen });
    });
    const tookAt = fed === null ? null : (snapshots.find(({ seen }) => seen >= fed)?.at ?? null);
    return { fed, tookAt, seen: snapshots.map(({ seen }) => seen), frameCalls };
  }

  /** Wait until the page started at `mark` heard the machine take its
   * deck's members: a snapshot on its channel whose `seen` reached the
   * number the door answered them with. What it heard. */
  async function deckTaken(mark: number) {
    await host().until("the machine took the page's deck", () => arrangementSince(mark).tookAt !== null, 15_000);
    return arrangementSince(mark);
  }

  /** The frame `projectId`'s stage shows, as the page holds it now. */
  function frameOf(d: Deck, projectId: string): Frame | null {
    const state = d.runtime.deckStore.getSnapshot();
    const project = state.projects.find((candidate) => candidate.id === projectId);
    return project ? (d.runtime.stageFrames.of(project, state.viewByProject[projectId])?.frame ?? null) : null;
  }

  /** The panes on `frame`'s tiles, row by row: a row is the tiles that
   * share a top edge. */
  function rowsOf(frame: Frame | null): string[][] {
    const rows: string[][] = [];
    let top: string | null = null;
    for (const tile of frame?.tiles ?? []) {
      const edge = JSON.stringify(tile.top);
      if (edge !== top) rows.push([]);
      top = edge;
      rows[rows.length - 1].push(tile.pane);
    }
    return rows;
  }

  /** Who `ask` shows on tiles, in the deck's order — and whether it shows
   * the one alone. */
  const onTiles = (ask: FrameAsk) => {
    const panes = shownFrame(ask).tiles.map(({ pane }) => pane);
    return ask.view.maximized === null ? panes.join(" ") : `${panes.join(" ")} alone`;
  };

  const DONE = { kind: "done" };

  /** One project's open team: its id and members, in the deck's order. */
  interface OpenTeam {
    project: string;
    team: string;
    panes: string[];
  }

  /** Two projects, each with a team of agents up and open on its stage:
   * three in the first, two in the second — every member shown. */
  async function stageUp(d: Deck): Promise<OpenTeam[]> {
    const teamOf = async (project: ProjectRef, more: number): Promise<OpenTeam> => {
      const lead = await d.addAgent({ role: "lead", project });
      await d.upAndBound(lead);
      const team = d.pane(lead).team.teamId;
      expect(await d.runtime.stageActions.enterTeam(project.id, team)).toEqual(DONE);
      const panes = [lead];
      for (let n = 1; n <= more; n += 1) {
        const member = await d.addAgent({ role: `impl-${n}`, team, project });
        await d.upAndBound(member);
        panes.push(member);
      }
      return { project: project.id, team, panes };
    };
    const first = await teamOf(await d.projectUp(), 2);
    const second = await teamOf(await d.anotherProject("two", host().otherWork), 1);
    return [first, second];
  }

  /** Whether the deck on disk holds every team of `teams`, open, with all
   * its members. */
  const openOnDisk = (onDisk: string, teams: OpenTeam[]) =>
    teams.every(({ team, panes }) => onDisk.includes(`"teamOpen":"${team}"`) && panes.every((pane) => onDisk.includes(`"id":"${pane}"`)));

  it("feeds the machine the page's chrome and deck as the app starts, and fills the frame of every project's open team once it took them — even rows", async () => {
    const teams = await quitAfter(
      host(),
      async (d) => {
        // A team is entered only once the machine took the page's deck:
        // said here when it never does, not as the test's timeout.
        await deckTaken(host().launchedAt());
        return stageUp(d);
      },
      openOnDisk,
    );
    const mark = host().tape.length;
    const d = (deck = await startDeck(host()));
    const heard = await deckTaken(mark);
    expect(heard.fed).not.toBeNull();
    const kinds = callsOf(host(), "arrangement_feed", mark).map((call) =>
      isJsonRecord(call) && isJsonRecord(call.message) ? call.message.kind : null,
    );
    expect(kinds.slice(0, 2)).toEqual(["chrome", "deck"]);
    await host().until(
      "the frames of every project on the stage are in",
      () => stageAsks(d.runtime.deckStore.getSnapshot()).length === teams.length && d.runtime.stageFrames.filled(),
      15_000,
    );
    // The deck the page booted over was written past the writers: its
    // frames were filled, and not before the machine took this page's
    // deck.
    const filled = arrangementSince(mark);
    expect(filled.frameCalls.length).toBeGreaterThan(0);
    expect(filled.frameCalls[0]).toBeGreaterThan(filled.tookAt ?? Infinity);
    const [[a1, a2, a3], [b1, b2]] = teams.map(({ panes }) => panes);
    expect(rowsOf(frameOf(d, teams[0].project))).toEqual([[a1, a2], [a3]]);
    expect(rowsOf(frameOf(d, teams[1].project))).toEqual([[b1, b2]]);
  });

  it("writes the deck only once the frame of every project's open team in it is in: the lifecycle's commands and the stage's actions alike", async () => {
    const mark = host().tape.length;
    const d = (deck = await startDeck(host()));
    await deckTaken(mark);
    /** Every frame the stage lacked, or held with other tiles than its
     * ask shows, as the deck was written. */
    const holes: string[] = [];
    /** What the stage showed of the first project, change by change. */
    const shown: string[] = [];
    // The store tells its listeners synchronously, as it tells the stage:
    // what is read here is what the stage reads as it renders the change.
    const stop = d.runtime.deckStore.subscribe(() => {
      const state = d.runtime.deckStore.getSnapshot();
      const asks = stageAsks(state);
      for (const { projectId, ask, key } of asks) {
        const project = state.projects.find((candidate) => candidate.id === projectId);
        const held = project ? d.runtime.stageFrames.of(project, state.viewByProject[projectId]) : null;
        const tiles = held?.frame.tiles.map(({ pane }) => pane) ?? null;
        const want = shownFrame(ask).tiles.map(({ pane }) => pane);
        if (tiles === null) holes.push(`no frame for ${key}`);
        else if (tiles.join() !== want.join()) holes.push(`${key} held with the tiles ${tiles.join()}`);
      }
      const first = asks.find(({ projectId }) => projectId === state.projects[0]?.id);
      const now = first === undefined ? "cards" : onTiles(first.ask);
      if (shown[shown.length - 1] !== now) shown.push(now);
    });
    try {
      // A team of three through the orchestrator's doors, open on the
      // stage, and one of them closed.
      const project = await d.projectUp();
      const lead = await d.addAgent({ role: "lead" });
      await d.upAndBound(lead);
      const team = d.pane(lead).team.teamId;
      const stage = d.runtime.stageActions;
      expect(await stage.enterTeam(project.id, team)).toEqual(DONE);
      const a = await d.memberUp(team, "impl-1");
      const b = await d.memberUp(team, "impl-2");
      await d.closeAgent(a);
      // The view, through the stage's writer: minimized and shown back,
      // maximized, the team left and entered again.
      expect(await stage.minimize(project.id, lead)).toEqual(DONE);
      expect(await stage.show(project.id, lead)).toEqual(DONE);
      expect(await stage.flipMaximized(project.id, b)).toEqual(DONE);
      expect(await stage.leaveTeam(project.id)).toEqual(DONE);
      expect(await stage.enterTeam(project.id, team)).toEqual(DONE);
      expect(holes).toEqual([]);
      expect(shown).toEqual([
        "cards",
        `${lead}`,
        `${lead} ${a}`,
        `${lead} ${a} ${b}`,
        `${lead} ${b}`,
        `${b}`,
        `${lead} ${b}`,
        `${b} alone`,
        "cards",
        `${b} alone`,
      ]);
    } finally {
      stop();
    }
  });

  it("fills a second page over the same app only once the machine took that page's deck — numbered past all the first fed — with the same frames", async () => {
    const firstMark = host().tape.length;
    const first = (deck = await startDeck(host()));
    await deckTaken(firstMark);
    const teams = await stageUp(first);
    const before = teams.map(({ project }) => frameOf(first, project));
    expect(before).not.toContain(null);
    // The page reloads: its runtime goes, and a new one starts over the
    // deck on disk, the machine holding all the first page fed it.
    await first.deckSaved();
    await first.runtime.arrangementFeed.taken();
    const firstFed = Math.max(...answersTo(host(), "arrangement_feed", firstMark).map((answer) => numberOf(answer) ?? 0));
    first.dispose();
    deck = null;
    const feed = host().hold({ request: "arrangement_feed" });
    const mark = host().tape.length;
    const second = (deck = await startDeck(host()));
    await feed.caught;
    await host().until(
      "the second page holds the deck and heard the machine",
      () => stageAsks(second.runtime.deckStore.getSnapshot()).length === teams.length && arrangementSince(mark).seen.length > 0,
      15_000,
    );
    // The machine's snapshot says what the first page fed it: no frame is
    // asked on it while this page's own deck is not in.
    const waiting = arrangementSince(mark);
    expect(waiting.seen.every((seen) => seen <= firstFed)).toBe(true);
    expect(waiting.frameCalls).toEqual([]);
    expect(second.runtime.stageFrames.filled()).toBe(false);
    feed.release();
    const heard = await deckTaken(mark);
    expect(heard.fed).toBeGreaterThan(firstFed);
    await host().until("the frames of every project on the stage are in", () => second.runtime.stageFrames.filled(), 15_000);
    const filled = arrangementSince(mark);
    expect(filled.frameCalls[0]).toBeGreaterThan(filled.tookAt ?? Infinity);
    expect(teams.map(({ project }) => frameOf(second, project))).toEqual(before);
  });

  it("writes nothing while the frame door does not answer: the stage's action failed and said in the hint channel, the view as it was — written once the door answers again", async () => {
    const mark = host().tape.length;
    const d = (deck = await startDeck(host()));
    await deckTaken(mark);
    // A team of two, open on the stage.
    const project = await d.projectUp();
    const lead = await d.addAgent({ role: "lead" });
    await d.upAndBound(lead);
    const team = d.pane(lead).team.teamId;
    const stage = d.runtime.stageActions;
    expect(await stage.enterTeam(project.id, team)).toEqual(DONE);
    const member = await d.memberUp(team, "impl-1");
    const viewOf = () => d.runtime.deckStore.getSnapshot().viewByProject[project.id];
    const before = viewOf();
    // The IPC under the frame door breaks: the deck minimizing the member
    // makes has no frame in, and none comes.
    const answer = host().fail("arrangement_frame");
    expect(await stage.minimize(project.id, member)).toEqual({ kind: "failed", fault: { kind: "unreachable" } });
    expect(d.runtime.hints.current()).toEqual({ kind: "stageFailed", fault: { kind: "unreachable" } });
    expect(viewOf()).toEqual(before);
    answer();
    expect(await stage.minimize(project.id, member)).toEqual(DONE);
    expect(viewOf()?.minimized).toEqual([member]);
  });
});
