import { describe, expect, it, vi } from "vitest";
import { details, fresh, heard } from "../../ipc/generated/tasks/feedExamples";
import type { Answered } from "../../ipc/generated/tasks/Answered";
import type { Links } from "../../ipc/generated/tasks/Links";
import type { PageAnswer } from "../../ipc/generated/tasks/PageAnswer";
import type { PageRead } from "../../ipc/generated/tasks/PageRead";
import type { Plan } from "../../ipc/generated/tasks/Plan";
import type { Published } from "../../ipc/generated/tasks/Published";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import type { MentionsRead } from "../../presentation/tasks/linksView";
import { createBoardFeed } from "./boardFeed";
import { openTask } from "./openTask";

// The open task, followed on the board's real lives (`feedExamples.ts`): its
// details, read at one state and carried on by the real Deltas, must be the
// details the board gives at each later one.

const PROJECT = "ws-1";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

interface Ask {
  id: string;
  read: PageRead;
  answer(value: Answered<PageAnswer>): void;
  refuse(error: unknown): void;
}

/** A feed that heard `messages`, and the task `id` opened on it through a
 * door whose every ask waits for the test to answer it. */
function opened(messages: Published[], id: string) {
  const channel: { send: ((message: Published) => void) | null } = { send: null };
  const feed = createBoardFeed({
    subscribe: (onPublished) => {
      channel.send = onPublished;
      return Promise.resolve();
    },
    open: () => Promise.resolve(1),
    warn: vi.fn(),
  });
  void feed.start();
  const send = (...more: Published[]) => {
    for (const message of more) channel.send?.(message);
  };
  send(...messages);
  const asks: Ask[] = [];
  const task = (_project: string, asked: string, read: PageRead) =>
    new Promise<Answered<PageAnswer>>((resolve, reject) => asks.push({ id: asked, read, answer: resolve, refuse: reject }));
  const warn = vi.fn();
  const open = openTask({ feed, task, warn }, PROJECT, id);
  const of = (kind: PageRead["kind"]) => asks.filter((ask) => ask.read.kind === kind);
  return { open, send, of, warn };
}

/** The details the board gives of `uid` at `(life, version)`. */
function detailsAt(life: number, version: number, uid: string): TaskDetails | undefined {
  return details.find((one) => one.life === life && one.version === version && one.task.uid === uid)?.task;
}

function answered(life: number, version: number, task: TaskDetails | undefined): Answered<PageAnswer> {
  if (!task) throw new Error(`no details at ${life}@${version}`);
  return { life, version, rev: null, answer: { kind: "details", task } };
}

function linked(life: number, version: number, links: Links): Answered<PageAnswer> {
  return { life, version, rev: null, answer: { kind: "links", links } };
}

function named(...uids: string[]): Answered<PageAnswer> {
  return { life: 1, version: 3, rev: null, answer: { kind: "mentions", mentions: uids.map((uid) => ({ uid, at: 1, title: false, places: [{ kind: "brief" }] })) } };
}

const LINKS: Links = { canAddDependant: false, chainStarts: [] };
const LATER_LINKS: Links = { canAddDependant: true, chainStarts: [] };

/** The state a message carries the view to. */
function reaches(message: Published): { life: number; version: number } | null {
  if (message.kind === "board") return { life: message.life, version: message.version };
  if (message.kind === "delta") return { life: message.life, version: message.to };
  return null;
}

/** The Board a page subscribing at `(life, version)` is shown first. */
function shownAt(life: number, version: number): Published {
  const entry = fresh.find((one) => one.life === life && one.version === version);
  if (!entry) throw new Error(`no board shown at ${life}@${version}`);
  return entry.board;
}

const goneAt = (life: number) => heard.findIndex((message) => message.kind === "gone" && message.life === life);
/** Where the message carrying the view to `(life, version)` is heard. */
const heardAt = (life: number, version: number) =>
  heard.findIndex((message) => {
    const reached = reaches(message);
    return reached?.life === life && reached.version === version;
  });

describe("an open task's details (e)", () => {
  it("read where the view stands are carried on by every later Delta to the details the board gives then", async () => {
    // Each task is opened where it comes onto the board in a life: from
    // there every later Delta carries it on once. Opened at a later state,
    // it would stand where the first opening was carried to, and hear the
    // same Deltas again.
    let pairs = 0;
    const onBoard = new Map<number, Set<string>>();
    for (let at = 0; at < heard.length; at++) {
      const reached = reaches(heard[at]);
      if (!reached) continue;
      const here = details.filter((one) => one.life === reached.life && one.version === reached.version);
      const was = onBoard.get(reached.life) ?? new Set<string>();
      onBoard.set(reached.life, new Set(here.map((one) => one.task.uid)));
      for (const { task } of here.filter((one) => !was.has(one.task.uid))) {
        const { open, send, of } = opened(heard.slice(0, at + 1), task.id);
        of("details")[0].answer(answered(reached.life, reached.version, task));
        await settle();
        expect(open.details()).toEqual(task);
        let left = false;
        for (const message of heard.slice(at + 1, goneAt(reached.life))) {
          send(message);
          await settle();
          const now = reaches(message);
          if (!now) continue;
          const there = detailsAt(now.life, now.version, task.uid);
          if (!there) {
            left = true;
            break;
          }
          expect(open.details(), `${task.id} from ${reached.version} to ${now.version}`).toEqual(there);
          pairs++;
        }
        expect(of("details"), "asked again only once the task left").toHaveLength(left ? 2 : 1);
      }
    }
    expect(pairs).toBeGreaterThan(10);
  });

  it("read ahead of the view are taken, voided by the Delta that spans them, and asked again", async () => {
    // Life 2: the view stands at 4; the board is read at 7, inside the next
    // Delta's 4 to 12.
    const { open, send, of } = opened(heard.slice(0, heardAt(2, 4) + 1), "task-1");
    const ahead = answered(2, 7, detailsAt(2, 7, "uid-1"));
    of("details")[0].answer(ahead);
    await settle();
    expect(open.details()).toEqual(detailsAt(2, 7, "uid-1"));
    send(heard[heardAt(2, 12)]);
    await settle();
    expect(of("details")).toHaveLength(2);
    of("details")[1].answer(answered(2, 12, detailsAt(2, 12, "uid-1")));
    await settle();
    expect(open.details()).toEqual(detailsAt(2, 12, "uid-1"));
  });

  it("read in a life ahead of the view are not carried on by a Delta of the view's life, though it starts where they stand", async () => {
    // The view stands at 1@4; the board is read in the next life, at 2@4.
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 4) + 1), "task-1");
    of("details")[0].answer(answered(2, 4, detailsAt(2, 4, "uid-1")));
    await settle();
    expect(open.details()).toEqual(detailsAt(2, 4, "uid-1"));
    // Life 1's Delta from 4: not the details' life — asked again.
    send(heard[heardAt(1, 5)]);
    await settle();
    expect(of("details")).toHaveLength(2);
  });

  it("read behind the view are asked again at once", async () => {
    const { open, of } = opened(heard.slice(0, heardAt(1, 6) + 1), "task-1");
    of("details")[0].answer(answered(1, 4, detailsAt(1, 4, "uid-1")));
    await settle();
    expect(open.details()).toBeNull();
    expect(of("details")).toHaveLength(2);
  });

  it("are voided by a Board that does not stand where they do, and kept by one that does", async () => {
    const { send, of } = opened(heard.slice(0, heardAt(1, 4) + 1), "task-1");
    of("details")[0].answer(answered(1, 4, detailsAt(1, 4, "uid-1")));
    await settle();
    // The page shown the life over where it stands: the details hold.
    send(shownAt(1, 4));
    await settle();
    expect(of("details")).toHaveLength(1);
    // Shown it at another version: asked again.
    send(shownAt(1, 5));
    await settle();
    expect(of("details")).toHaveLength(2);
  });

  it("of a task that left the board are asked again, and its refusal said", async () => {
    // Life 2: the second task is taken away by another's write, at 4 to 12.
    const { open, send, of } = opened(heard.slice(0, heardAt(2, 4) + 1), "task-2");
    of("details")[0].answer(answered(2, 4, detailsAt(2, 4, "uid-4")));
    await settle();
    send(heard[heardAt(2, 12)]);
    await settle();
    expect(of("details")).toHaveLength(2);
    const gone = { kind: "read", refusal: { kind: "unknown-task", id: "task-2" } };
    of("details")[1].refuse(gone);
    await settle();
    expect(open.refused()).toEqual(gone);
  });

  it("are asked one at a time, each answer weighed against the view as it stands when it comes", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 4) + 1), "task-1");
    send(heard[heardAt(1, 5)], heard[heardAt(1, 6)]);
    await settle();
    // Nothing held to void: the first ask is still the one out.
    expect(of("details")).toHaveLength(1);
    of("details")[0].answer(answered(1, 4, detailsAt(1, 4, "uid-1")));
    await settle();
    expect(of("details")).toHaveLength(2);
    of("details")[1].answer(answered(1, 6, detailsAt(1, 6, "uid-1")));
    await settle();
    expect(open.details()).toEqual(detailsAt(1, 6, "uid-1"));
  });

  it("follow the task by uid, and ask by the key it has now", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    of("details")[0].answer(answered(1, 3, detailsAt(1, 3, "uid-1")));
    await settle();
    // The next real Delta, with the task decided again under another key.
    const next = heard[heardAt(1, 4)];
    if (next.kind !== "delta") throw new Error("a Delta to 4");
    const changed = next.changed.map((view) => (view.head.uid === "uid-1" ? { ...view, head: { ...view.head, id: "task-9" } } : view));
    send({ ...next, changed });
    await settle();
    expect(open.details()?.id).toBe("task-9");
    expect(of("links").map((ask) => ask.id)).toEqual(["task-1", "task-9"]);
  });

  // Life 2: the copy is made as task-4 at 16, and decided again as task-5 at
  // 18 when another's write takes its key.
  it("follow the task the view holds when it is opened, a first read spanning its new key asked again under it", async () => {
    const { send, of } = opened(heard.slice(0, heardAt(2, 16) + 1), "task-4");
    send(heard[heardAt(2, 18)], heard[heardAt(2, 19)]);
    of("details")[0].answer(answered(2, 16, detailsAt(2, 16, "uid-copy")));
    await settle();
    expect(of("details").map((ask) => ask.id)).toEqual(["task-4", "task-5"]);
  });

  // Life 2: opened as task-4 (uid-copy) at 16, read at 18, where task-4 is
  // another's (uid-another) and the copy is task-5.
  it("follow the task an answer names, though the view named another under its key when it was opened", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(2, 16) + 1), "task-4");
    of("details")[0].answer(answered(2, 18, detailsAt(2, 18, "uid-another")));
    await settle();
    expect(open.details()).toEqual(detailsAt(2, 18, "uid-another"));
    // The Delta to 18 spans the details: asked again, under the key of the
    // task the answer named.
    send(heard[heardAt(2, 18)]);
    await settle();
    expect(of("details").map((ask) => ask.id)).toEqual(["task-4", "task-4"]);
  });

  it("follow the task a first answer names, read before the view held it", async () => {
    const { send, of } = opened(heard.slice(0, heardAt(2, 15) + 1), "task-4");
    send(heard[heardAt(2, 16)], heard[heardAt(2, 18)]);
    of("details")[0].answer(answered(2, 16, detailsAt(2, 16, "uid-copy")));
    await settle();
    expect(of("details").map((ask) => ask.id)).toEqual(["task-4", "task-5"]);
  });

  it("are asked again, not refused, when refused under a key the task has since left", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(2, 16) + 1), "task-4");
    send(heard[heardAt(2, 18)], heard[heardAt(2, 19)]);
    of("details")[0].refuse({ kind: "read", refusal: { kind: "unknown-task", id: "task-4" } });
    of("links")[0].refuse({ kind: "read", refusal: { kind: "unknown-task", id: "task-4" } });
    await settle();
    expect(open.refused()).toBeNull();
    expect(of("details").map((ask) => ask.id)).toEqual(["task-4", "task-5"]);
    expect(of("links").map((ask) => ask.id)).toContain("task-5");
  });

  it("log a throw that is no code, and hold no refusal for it", async () => {
    const { open, of, warn } = opened(heard.slice(0, heardAt(1, 4) + 1), "task-1");
    of("details")[0].refuse(new Error("the bridge is down"));
    await settle();
    expect(open.refused()).toBeNull();
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("the bridge is down"));
  });
});

describe("an open task's links", () => {
  it("are asked again on every Delta that changes tasks, and on no other", async () => {
    const { send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    expect(of("links")).toHaveLength(1);
    // 3 to 4 changes the task; 4 to 5 only says it was saved.
    send(heard[heardAt(1, 4)]);
    send(heard[heardAt(1, 5)]);
    await settle();
    expect(of("links")).toHaveLength(2);
  });

  it("keep the newest answer", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    send(heard[heardAt(1, 4)]);
    of("links")[1].answer(linked(1, 4, LATER_LINKS));
    of("links")[0].answer(linked(1, 3, LINKS));
    await settle();
    expect(open.links()).toEqual(LATER_LINKS);
  });

  it("say their refusal until newer links come, and never over them", async () => {
    const off = { kind: "board", refusal: { kind: "off" } };
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    of("details")[0].answer(answered(1, 3, detailsAt(1, 3, "uid-1")));
    of("links")[0].refuse(off);
    await settle();
    expect(open.refused()).toEqual(off);
    // A Delta carries the details on, and newer links clear the refusal.
    send(heard[heardAt(1, 4)]);
    of("links")[1].answer(linked(1, 4, LINKS));
    await settle();
    expect(open.refused()).toBeNull();
    // An older ask's refusal, come after a newer ask's links, says nothing.
    send(...[5, 6, 7, 8].map((version) => heard[heardAt(1, version)]));
    of("links")[3].answer(linked(1, 8, LATER_LINKS));
    of("links")[2].refuse(off);
    await settle();
    expect(open.refused()).toBeNull();
    expect(open.links()).toEqual(LATER_LINKS);
  });

  it("are asked again on a held Board, and not on one that holds none", async () => {
    const { send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    send(heard[goneAt(1)], heard[heardAt(2, 0)]);
    await settle();
    expect(of("links")).toHaveLength(1);
    send(heard[heardAt(2, 1)]);
    await settle();
    expect(of("links")).toHaveLength(2);
  });
});

describe("where an open task is mentioned", () => {
  const uids = (read: MentionsRead | null) => (read?.kind === "read" ? read.mentions.map((one) => one.uid) : read);
  const off = { kind: "board" as const, refusal: { kind: "off" as const } };

  it("is read when it is asked for, on no Delta, and the newest ask's answer stands", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    send(heard[heardAt(1, 4)]);
    await settle();
    expect([of("mentions"), open.mentions()]).toEqual([[], null]);
    open.readMentions();
    open.readMentions();
    of("mentions")[1].answer(named("uid-2"));
    await settle();
    of("mentions")[0].answer(named("uid-3"));
    await settle();
    expect(uids(open.mentions())).toEqual(["uid-2"]);
  });

  it("not read, says why beside the card's own refusal, which it is not, till there is an answer, and never in place of one", async () => {
    const { open, of, warn } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    open.readMentions();
    of("mentions")[0].refuse(off);
    await settle();
    expect([open.mentions(), open.refused()]).toEqual([{ kind: "failed", why: off }, null]);
    open.readMentions();
    of("mentions")[1].refuse(new Error("the bridge is down"));
    await settle();
    expect(open.mentions()).toEqual({ kind: "failed", why: null });
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("the bridge is down"));
    open.readMentions();
    of("mentions")[2].answer(named("uid-2"));
    await settle();
    open.readMentions();
    of("mentions")[3].refuse(off);
    await settle();
    expect(uids(open.mentions())).toEqual(["uid-2"]);
  });

  it("an answer stands whichever of two crossed asks brings it, the other failed; of two that failed, the newer says why", async () => {
    const { open, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    open.readMentions();
    open.readMentions();
    open.readMentions();
    of("mentions")[2].refuse(off);
    await settle();
    of("mentions")[1].refuse(new Error("the bridge is down"));
    await settle();
    expect(open.mentions()).toEqual({ kind: "failed", why: off });
    of("mentions")[0].answer(named("uid-2"));
    await settle();
    expect(uids(open.mentions())).toEqual(["uid-2"]);
  });

  it("is asked again under the key the task has now, when refused under one it has since left", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(2, 16) + 1), "task-4");
    open.readMentions();
    send(heard[heardAt(2, 18)], heard[heardAt(2, 19)]);
    of("details")[0].answer(answered(2, 16, detailsAt(2, 16, "uid-copy")));
    of("mentions")[0].refuse({ kind: "read", refusal: { kind: "unknown-task", id: "task-4" } });
    await settle();
    expect([of("mentions").map((ask) => ask.id), open.mentions()]).toEqual([["task-4", "task-5"], null]);
  });
});

describe("an open task's pickers", () => {
  /** What each ask of `asks` asks a picker for. */
  const picks = (asks: Ask[]) => asks.map((ask) => (ask.read.kind === "candidates" ? ask.read.pick : null));
  const offer = (life: number, version: number, keys: string[], refused: string[] = []): Answered<PageAnswer> => ({
    life,
    version,
    rev: null,
    answer: { kind: "candidates", candidates: { offered: keys, refused: refused.map((id) => ({ id, refusal: { kind: "cyclic-blocker", ids: [id] } })) } },
  });

  it("are asked what they may take only while they are up: as each opens, and with the links again", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    expect(of("candidates")).toEqual([]);
    open.pickFor(["blocked-by"]);
    open.pickFor(["blocked-by", "blocks"]);
    expect(picks(of("candidates"))).toEqual([
      { kind: "blockers", value: "blocked-by" },
      { kind: "blockers", value: "blocks" },
    ]);
    open.pickFor(["subtask"]);
    send(heard[heardAt(1, 4)]);
    await settle();
    expect(picks(of("candidates")).slice(2)).toEqual([{ kind: "epic-tasks" }, { kind: "epic-tasks" }]);
    open.pickFor([]);
    send(heard[heardAt(1, 5)]);
    await settle();
    expect(of("candidates")).toHaveLength(4);
  });

  it("keep the newest answer for each, its refusals too, and only what was answered", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    open.pickFor(["blocked-by", "blocks"]);
    send(heard[heardAt(1, 4)]);
    const [blockedBy, , laterBlockedBy] = of("candidates");
    laterBlockedBy.answer(offer(1, 4, ["task-2"], ["task-4"]));
    blockedBy.answer(offer(1, 3, ["task-3"]));
    await settle();
    expect(open.candidates()).toEqual({ "blocked-by": { offered: ["task-2"], refused: [{ id: "task-4", refusal: { kind: "cyclic-blocker", ids: ["task-4"] } }] } });
  });

  it("show nothing of the last time as they are opened again, nor an answer that came once they were put away", async () => {
    const { open, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    open.pickFor(["blocks"]);
    of("candidates")[0].answer(offer(1, 3, ["task-2"]));
    await settle();
    open.pickFor(["blocked-by"]);
    open.pickFor([]);
    of("candidates")[1].answer(offer(1, 3, ["task-2"]));
    await settle();
    expect(open.candidates()).toEqual({});
    open.pickFor(["blocks"]);
    of("candidates")[2].answer(offer(1, 3, ["task-4"]));
    await settle();
    expect(open.candidates().blocks).toEqual({ offered: ["task-4"], refused: [] });
  });

  it("ignore replies from the previous opening even when the same picker is already back", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    open.pickFor(["blocked-by"]);
    send(heard[heardAt(1, 4)]);
    open.pickFor([]);
    open.pickFor(["blocked-by"]);
    const [old, refreshing, current] = of("candidates");
    old.answer(offer(1, 3, ["task-2"]));
    refreshing.refuse({ kind: "board", refusal: { kind: "loading" } });
    await settle();
    expect(open.candidates()["blocked-by"]).toBeUndefined();
    current.answer(offer(1, 4, ["task-4"]));
    await settle();
    expect(open.candidates()["blocked-by"]).toEqual({ offered: ["task-4"], refused: [] });
  });

  it("say when the board did not answer, until it does, and keep an answer over a later failure", async () => {
    const { open, of, send, warn } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    open.pickFor(["blocks", "blocked-by"]);
    const [blocks, blockedBy] = of("candidates");
    blocks.refuse(new Error("the bridge is gone"));
    blockedBy.refuse({ kind: "board", refusal: { kind: "loading" } });
    await settle();
    expect(open.candidates()).toEqual({ blocks: "failed", "blocked-by": "failed" });
    expect(warn).toHaveBeenCalledTimes(1);
    open.pickFor([]);
    open.pickFor(["blocks"]);
    expect(open.candidates().blocks, "asked again as it is opened again").toBeUndefined();
    of("candidates")[2].answer(offer(1, 3, ["task-2"]));
    await settle();
    const before = open.candidates();
    expect(before.blocks).toEqual({ offered: ["task-2"], refused: [] });
    send(heard[heardAt(1, 4)]);
    of("candidates")[3].refuse({ kind: "board", refusal: { kind: "off" } });
    await settle();
    expect(open.candidates()).toBe(before);
  });

  it("tell whoever listens when an answer changes them", async () => {
    const { open, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    const told = vi.fn();
    open.subscribe(told);
    open.pickFor(["blocks"]);
    of("candidates")[0].answer(offer(1, 3, ["task-2"]));
    await settle();
    expect(told).toHaveBeenCalledTimes(1);
  });

  it("take no answer, tell nobody and log nothing once the task is closed", async () => {
    const { open, of, warn } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    const told = vi.fn();
    open.subscribe(told);
    open.pickFor(["blocked-by", "blocks"]);
    open.close();
    const [blockedBy, blocks] = of("candidates");
    blockedBy.answer(offer(1, 3, ["task-2"]));
    blocks.refuse(new Error("the bridge is gone"));
    await settle();
    expect(open.candidates()).toEqual({});
    expect(told).not.toHaveBeenCalled();
    expect(warn).not.toHaveBeenCalled();
  });
});

describe("an open task closed", () => {
  it("asks nothing more, and takes no answer", async () => {
    const { open, send, of } = opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");
    const told = vi.fn();
    open.subscribe(told);
    open.close();
    of("details")[0].answer(answered(1, 3, detailsAt(1, 3, "uid-1")));
    of("links")[0].answer(linked(1, 3, LINKS));
    await settle();
    expect(open.details()).toBeNull();
    expect(open.links()).toBeNull();
    send(heard[heardAt(1, 4)]);
    await settle();
    expect(of("details")).toHaveLength(1);
    expect(of("links")).toHaveLength(1);
    expect(told).not.toHaveBeenCalled();
  });
});

describe("the plan of an act whose confirm is up", () => {
  const copyAt = (version: number, lands: "todo" | "backlog"): Answered<PageAnswer> => ({ life: 1, version, rev: null, answer: { kind: "plan", plan: copy(lands) } });
  const copy = (lands: "todo" | "backlog"): Plan => ({ act: "copy", lands, epic: null, leavesEpic: null });
  const planned = () => opened(heard.slice(0, heardAt(1, 3) + 1), "task-1");

  it("is asked when the confirm opens and again on a Delta, and not without one", async () => {
    const { open, send, of } = planned();
    expect(of("plan")).toHaveLength(0);
    open.planFor("copy");
    open.planFor("copy");
    expect(of("plan").map((ask) => ask.read)).toEqual([{ kind: "plan", act: "copy" }]);
    send(heard[heardAt(1, 4)]);
    await settle();
    expect(of("plan")).toHaveLength(2);
    open.planFor(null);
    send(heard[heardAt(1, 5)]);
    await settle();
    expect(of("plan")).toHaveLength(2);
  });

  it("is the newest answered, whichever came first, and tells whoever listens", async () => {
    const { open, send, of } = planned();
    open.planFor("copy");
    expect(open.plan()).toBeNull();
    send(heard[heardAt(1, 4)]);
    const [early, late] = of("plan");
    const told = vi.fn();
    open.subscribe(told);
    late.answer(copyAt(4, "backlog"));
    await settle();
    expect(told).toHaveBeenCalled();
    early.answer(copyAt(3, "todo"));
    await settle();
    expect(open.plan()).toEqual(copy("backlog"));
  });

  it("ignores a plan that arrives after the confirmation closed", async () => {
    const { open, of } = planned();
    open.planFor("copy");
    const [first] = of("plan");
    open.planFor(null);
    first.answer(copyAt(3, "todo"));
    await settle();
    expect(open.plan()).toBeNull();
  });
});
