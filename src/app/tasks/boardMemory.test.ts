import { describe, expect, it, vi } from "vitest";
import { heard } from "../../ipc/generated/tasks/feedExamples";
import type { Published } from "../../ipc/generated/tasks/Published";
import { EMPTY_COMPOSER, beginSendAs, finishSend, typeDraft } from "../../presentation/tasks/composer";
import { emptyDraft } from "../../presentation/tasks/formDraft";
import { NOTHING_CHOSEN } from "../../presentation/tasks/linksView";
import { NO_QUERY } from "../../presentation/tasks/queryView";
import { shownAt } from "../../presentation/tasks/published.test-support";
import { present } from "@keepdeck/plugin-api/testing";
import { createBoardMemory } from "./boardMemory";
import { oneTeam } from "../../presentation/tasks/teamOnScreen";
import { boardRig } from "./testSupport";

const PROJECT = "ws-1";

/** The keeper over a feed that heard `message`. */
function kept(message: Published) {
  const rig = boardRig();
  const memory = createBoardMemory(rig.feed);
  rig.publish(message);
  return { ...rig, memory };
}

/** The Delta of `life` that starts at `from`. */
const deltaFrom = (life: number, from: number) =>
  present(heard.find((message) => message.kind === "delta" && message.life === life && message.from === from), `a Delta of ${life} from ${from}`);

describe("the new task being written", () => {
  it("is each project's one, the same object until it changes, and told to whoever listens", () => {
    const { memory } = kept(shownAt(1, 9));
    const heardOf = vi.fn();
    const draft = memory.newTask(PROJECT);
    const stop = draft.subscribe(heardOf);
    expect(draft.read()).toBeNull();
    const typed = { ...emptyDraft("normal"), title: "Plan" };
    draft.change(() => typed);
    expect([draft.read(), memory.newTask(PROJECT).read(), memory.newTask("ws-3").read()]).toEqual([typed, typed, null]);
    expect(draft.read()).toBe(typed);
    expect(heardOf).toHaveBeenCalledTimes(1);
    draft.change(() => null);
    expect(draft.read()).toBeNull();
    stop();
    draft.change(() => typed);
    expect(heardOf).toHaveBeenCalledTimes(2);
  });
});

describe("the comments being written", () => {
  it("are each task's and each project's own, for whoever asks again", () => {
    const { memory } = kept(shownAt(1, 9));
    memory.comment(PROJECT, "uid-1").change((now) => typeDraft(now, "for one"));
    expect(memory.comment(PROJECT, "uid-1").read().draft).toBe("for one");
    expect(memory.comment(PROJECT, "uid-2").read()).toBe(EMPTY_COMPOSER);
    expect(memory.comment("ws-3", "uid-1").read()).toBe(EMPTY_COMPOSER);
  });

  it("tell whoever listens, until they let go", () => {
    const { memory } = kept(shownAt(1, 9));
    const heardOf = vi.fn();
    const draft = memory.comment(PROJECT, "uid-1");
    const stop = draft.subscribe(heardOf);
    draft.change((now) => typeDraft(now, "a"));
    expect(heardOf).toHaveBeenCalledTimes(1);
    stop();
    draft.change((now) => typeDraft(now, "ab"));
    expect(heardOf).toHaveBeenCalledTimes(1);
  });

  it("are not kept once empty, and a field emptied under a send still waits for its answer", () => {
    const { memory } = kept(shownAt(1, 9));
    const draft = memory.comment(PROJECT, "uid-1");
    draft.change((now) => typeDraft(now, "a note"));
    draft.change((now) => present(beginSendAs(now, true), "the begun send").state);
    draft.change((now) => typeDraft(now, ""));
    expect(draft.read()).toEqual({ draft: "", sending: "a note" });
    draft.change((now) => finishSend(now, true));
    expect(draft.read()).toBe(EMPTY_COMPOSER);
  });

  it("go with a task that left the board, told by a Delta or by a Board without it, and stay with the rest", () => {
    // Life 2: the task uid-4 is taken away by another's write, at 4 to 12.
    for (const without of [deltaFrom(2, 4), shownAt(2, 12)]) {
      const { memory, publish } = kept(shownAt(2, 4));
      const [gone, stays] = ["uid-4", "uid-1"].map((uid) => memory.comment(PROJECT, uid));
      for (const draft of [gone, stays]) draft.change((now) => typeDraft(now, "a note"));
      publish(without);
      expect(gone.read()).toBe(EMPTY_COMPOSER);
      expect(stays.read().draft).toBe("a note");
    }
  });

  it("stay while the board is away: its life over, and the next one loading", () => {
    const { memory, publish } = kept(shownAt(1, 9));
    const draft = memory.comment(PROJECT, "uid-1");
    draft.change((now) => typeDraft(now, "a note"));
    publish({ kind: "gone", project: PROJECT, life: 1 });
    publish(shownAt(2, 0));
    expect(draft.read().draft).toBe("a note");
  });
});

describe("the team shown last", () => {
  it("is each project's own, and none before one was shown", () => {
    const { memory } = kept(shownAt(1, 9));
    memory.lastTeam(PROJECT).keep(oneTeam("team-1"));
    memory.lastTeam(PROJECT).keep(oneTeam("team-2"));
    expect([memory.lastTeam(PROJECT).read(), memory.lastTeam("ws-3").read()]).toEqual([oneTeam("team-2"), null]);
  });
});

describe("the place left for an agent's pane", () => {
  it("is each project's own, until it is forgotten", () => {
    const { memory } = kept(shownAt(1, 9));
    const place = { shown: oneTeam("team-1"), teamId: "team-1", taskId: "task-1", wide: true, query: NO_QUERY };
    expect(memory.leftPlace(PROJECT).read()).toBeNull();
    memory.leftPlace(PROJECT).keep(place);
    expect([memory.leftPlace(PROJECT).read(), memory.leftPlace("ws-3").read()]).toEqual([place, null]);
    memory.leftPlace(PROJECT).forget();
    expect(memory.leftPlace(PROJECT).read()).toBeNull();
  });
});

describe("the way back", () => {
  const at = { key: "task-1", by: 0, group: null, top: 40 };
  const list = { at, key: "team-1", query: NO_QUERY };
  const card = { at, openLines: new Set<string>(), wholePath: false, links: NOTHING_CHOSEN, pressed: null };

  it("is each project's own, and a task's place is told in two parts, each kept by itself", () => {
    const { memory } = kept(shownAt(1, 9));
    const trail = { stops: [{ uid: "uid-1", step: false }], at: 0 };
    memory.trail(PROJECT).keep(trail);
    expect([memory.trail(PROJECT).read(), memory.trail("ws-3").read()]).toEqual([trail, null]);
    const top = { list: "team-1", uid: "uid-1" };
    memory.treeTop(PROJECT).keep(top);
    expect([memory.treeTop(PROJECT).read(), memory.treeTop("ws-3").read()]).toEqual([top, null]);
    memory.treeTop(PROJECT).keep(null);
    expect(memory.treeTop(PROJECT).read()).toBeNull();
    memory.places(PROJECT).keep("uid-1", { list });
    memory.places(PROJECT).keep("uid-1", { card });
    const mentions = { kind: "read" as const, mentions: [] };
    memory.places(PROJECT).keep("uid-1", { mentions });
    expect([memory.places(PROJECT).read("uid-1"), memory.places(PROJECT).read("uid-2"), memory.places("ws-3").read("uid-1")]).toEqual([{ card, list, mentions }, null, null]);
  });

  it("loses the place of a task that left the board, told by a Delta or by a Board without it", () => {
    for (const without of [deltaFrom(2, 4), shownAt(2, 12)]) {
      const { memory, publish } = kept(shownAt(2, 4));
      for (const uid of ["uid-4", "uid-1"]) memory.places(PROJECT).keep(uid, { list });
      publish(without);
      expect([memory.places(PROJECT).read("uid-4"), memory.places(PROJECT).read("uid-1")?.list]).toEqual([null, list]);
    }
  });
});
