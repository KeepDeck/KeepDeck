import { expect, it, vi } from "vitest";
import type { GitReviewAccessAction, GitReviewAccessAnswer, ReviewPost } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { threadKey } from "./branchReviewThreads";
import { createBranchDiscussions } from "./discussionStore";

const branch = { kind: "branch" as const, head: "tip", branch: "topic", base: { kind: "commit" as const, oid: "base" } };
const settle = () => new Promise<void>(resolve => { setTimeout(resolve); });
const key = (thread: number) => threadKey("review", `thread-${thread}`);

/** A review with so many threads, the newest last, each with so many replies. */
function host(threads: number, replies: number) {
  const state = { threads, replies, closedAfter: Infinity, revision: 1, changed: new Map<number, number>(), deleted: new Set<string>(), denied: false, down: false, late: undefined as Promise<void> | undefined, asked: [] as GitReviewAccessAction[] };
  const post = (thread: string, messageId: string): ReviewPost => ({ author: { kind: "user" }, revision: {
    message: { reviewUid: "review", messageId }, threadId: thread, isReply: messageId.startsWith("reply-"), anchor: null, version: 1, round: 1, body: state.deleted.has(messageId) ? "" : messageId },
    ...(state.deleted.has(messageId) && { deleted: true }) });
  const live = () => state.replies - [...state.deleted].filter(id => id.startsWith("reply-")).length;
  const review = { number: 1, snapshot: "tip", current: { reviewUid: "review", number: 1 } };
  const answer = async (action: GitReviewAccessAction): Promise<GitReviewAccessAnswer> => {
    state.asked.push(action);
    await Promise.resolve();
    if (state.denied) return { ok: false, error: "denied" };
    if (state.down && action.kind !== "deleteComment") return { ok: false, error: "unavailable" };
    const ok = { ok: true as const, recipients: [] };
    const totals = { open: Math.min(state.threads, state.closedAfter), revision: state.revision };
    if (action.kind === "openDiscussions") return { ...ok, result: { kind: "openDiscussions", ...totals } };
    const reviews = [{ ...review, author: { kind: "user" as const }, assignment: null, open: state.threads, provenance: null }];
    const all = Array.from({ length: state.threads }, (_, index) => index + 1);
    const status = (at: number) => at > state.closedAfter ? "closed" as const : "open" as const;
    const lines = { start: 0, end: 1 };
    if (action.kind === "discussions") {
      const { from } = action;
      const after = from && "after" in from ? from.after : undefined;
      const before = from && "before" in from ? from.before : undefined;
      const place = after ?? before;
      if (place && place.revision !== state.revision) return { ok: false, error: "conflict" };
      const left = all.filter(at => !action.openOnly || status(at) === "open").filter(at => after ? at > after.message : !before || at < before.message);
      const numbers = before ? left.slice(-16) : left.slice(0, 16);
      const edge = before ? numbers[0] : numbers[numbers.length - 1];
      return { ...ok, result: { kind: "discussions", ...totals, reviews,
        items: numbers.map(at => ({ reviewUid: "review", threadId: `thread-${at}`, snapshot: "tip", at, author: { kind: "user" }, round: 1, status: status(at),
          version: 1, replies: live(), lastReply: state.replies, span: { path: "a.ts", side: "after", lines }, cut: false,
          ...(state.deleted.has(`root-${at}`) ? { preview: "", deleted: true } : { preview: `root-${at}` }) })),
        next: left.length > 16 && edge ? { revision: state.revision, review: 1, message: edge } : null } };
    }
    if (action.kind === "discussionsAt") return { ...ok, result: { kind: "discussionsAt", reviews,
      items: action.threads.map(({ at }) => ({ snapshot: "tip", at, replies: live(), lastReply: state.replies, thread: { root: post(`thread-${at}`, `root-${at}`),
        status: status(at), version: 1, canDecide: false, canMarkReady: false, canReopen: false, canResolve: false } })) } };
    if (action.kind === "discussionPlaces") {
      const { since, after } = action;
      const left = all.filter(at => since === undefined || (state.changed.get(at) ?? 1) > since).filter(at => !after || at > after.message);
      const page = left.slice(0, 50);
      return { ...ok, result: { kind: "discussionPlaces", ...totals, left: [], next: left.length > 50 ? { revision: state.revision, review: 1, message: page[49] } : null,
        items: [{ reviewUid: "review", number: 1, snapshot: "tip",
          threads: page.map(at => ({ threadId: `thread-${at}`, at, open: status(at) === "open", span: { path: "a.ts", side: "after", lines } })) }] } };
    }
    if (action.kind === "deleteComment") {
      state.deleted.add(action.message.messageId);
      state.revision++;
      return { ...ok, result: { kind: "commentDeleted" } };
    }
    if (action.kind !== "review" || action.page.kind === "rounds") return { ok: false, error: "invalid" };
    const { page } = action;
    const first = page.kind === "replies" ? page.after + 1 : Math.max(1, (page.before ?? state.replies + 1) - 16);
    const last = page.kind === "replies" ? Math.min(state.replies, page.after + 16) : (page.before ?? state.replies + 1) - 1;
    return { ...ok, result: { kind: "review", review, assignment: null, span: { first, start: first, end: last },
      next: page.kind === "replies" && last < state.replies ? { kind: "replies", threadId: page.threadId, after: last } : null,
      items: { kind: "replies", rows: Array.from({ length: last - first + 1 }, (_, index) => post(page.threadId, `reply-${first + index}`)) } } };
  };
  const access = async (action: GitReviewAccessAction) => {
    const { late } = state;
    const answered = await answer(action);
    if (action.kind !== "deleteComment") await late;
    return answered;
  };
  return { state, access, post };
}

it("reaches every thread both ways in a bounded window, and forgets everything with the access", async () => {
  const { state, access } = host(140, 1);
  const store = createBranchDiscussions(access, branch);
  const stop = store.start();
  await store.refresh();
  const walk = async (from: number | undefined, where: "newer" | "more") => {
    const met: string[] = [];
    for (let at = from === undefined ? from : key(from); ;) {
      const next = await store.step(at === undefined ? at : store.getSnapshot().spot(at), where);
      if (!next) return met;
      met.push(next);
      at = next;
      expect(store.getSnapshot().items.length).toBeLessThanOrEqual(48);
      expect(store.getSnapshot().thread(next)?.thread.root.revision.body).toBeDefined();
      // Others go on writing meanwhile. What is new stands at the end.
      if (next === key(100) && state.revision === 1) {
        state.revision++;
        state.threads++;
        state.changed.set(state.threads, state.revision);
      }
    }
  };
  const keys = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, index) => key(from + index));
  expect(await walk(undefined, "more")).toEqual(keys(1, 141));
  expect(await walk(141, "newer")).toEqual(keys(1, 140).reverse());
  expect(store.getSnapshot().position(key(1))).toMatchObject({ number: 1 });
  expect(store.getSnapshot()).toMatchObject({ newer: false, more: true, loading: false, failure: undefined });

  // Every one has its place, though few have their text. A change brings only
  // what it changed, and a thread drawn beside others keeps its text.
  expect(store.getSnapshot()).toMatchObject({ complete: true });
  expect(store.getSnapshot().places).toHaveLength(141);
  store.drawThreads?.([key(129), key(1)]);
  await settle();
  state.revision++;
  state.closedAfter = 128;
  for (let at = 129; at <= 141; at++) state.changed.set(at, state.revision);
  state.asked = [];
  await store.refresh();
  expect(state.asked.filter(action => action.kind === "discussionPlaces")).toEqual([expect.objectContaining({ since: 2 })]);
  expect([128, 129].map(at => store.getSnapshot().closed(key(at)))).toEqual([false, true]);
  expect(store.getSnapshot().thread(key(129))).toMatchObject({ thread: { status: "closed" } });
  for (let page = 0; page < 8; page++) await store.turn("more");
  expect(store.getSnapshot().items.map(item => item.key)).not.toContain(key(1));
  expect(store.getSnapshot().thread(key(1))).toBeDefined();
  for (let page = 0; page < 8; page++) await store.turn("newer");
  state.closedAfter = Infinity;
  state.revision++;
  for (let at = 129; at <= 141; at++) state.changed.set(at, state.revision);
  await store.refresh();

  // The count never runs ahead of the rows it counts.
  state.revision++;
  state.threads++;
  const seen: unknown[] = [];
  const unsubscribe = store.subscribe(() => {
    const { open, items } = store.getSnapshot();
    seen.push([open, items[0].replies]);
  });
  state.replies = 2;
  await store.refresh();
  unsubscribe();
  expect(new Set(seen.map(pair => JSON.stringify(pair)))).toEqual(new Set(["[141,1]", "[142,2]"]));

  // Another comparison of the branch holds a thread far down its list, and
  // the way goes on from there.
  const other = createBranchDiscussions(access, branch);
  const stopOther = other.start();
  store.drawThreads?.([key(30)]);
  await settle();
  const item = present(store.getSnapshot().thread(key(30)), "thread");
  const spot = present(store.getSnapshot().spot(key(30)), "place");
  state.replies = 3;
  other.bring?.(key(30), item);
  expect(other.getSnapshot().thread(key(30))).toMatchObject({ replies: 2 });
  await Promise.all([other.refresh(), settle()]);
  expect(other.getSnapshot().items).toHaveLength(16);
  expect(other.getSnapshot().thread(key(30))).toMatchObject({ replies: 3 });
  other.retainReplies([{ key: key(30) }]);
  // It is read again when anything changed, though on no page of the list.
  state.replies = 4;
  state.revision++;
  await other.refresh();
  expect(other.getSnapshot().thread(key(30))).toMatchObject({ replies: 4 });
  expect(await other.step(spot, "newer")).toBe(key(29));
  expect(await other.step(spot, "more")).toBe(key(31));
  // So it does when the list went far away from it meanwhile.
  other.retainReplies([]);
  while (other.getSnapshot().more) await other.turn("more");
  expect(await other.step(spot, "more")).toBe(key(31));
  stopOther();

  store.openReplies(key(1));
  state.denied = true;
  const refused = store.turn("more");
  await Promise.all([refused, settle()]);
  expect(store.getSnapshot()).toMatchObject({ items: [], places: [], open: undefined, failure: "denied" });
  expect(store.getSnapshot().thread(key(1))).toBeUndefined();
  expect(store.getSnapshot().replies(key(1))).toBeUndefined();
  stop();
});

it("keeps a bounded part of long threads and returns to the page a person was at", async () => {
  const { state, access } = host(12, 300);
  const store = createBranchDiscussions(access, branch);
  const stop = store.start();
  await store.refresh();
  const replies = (thread: number) => {
    const found = present(store.getSnapshot().replies(key(thread)), "replies");
    return [found.first, found.first + found.rows.length - 1, found.more];
  };
  store.retainReplies([{ key: key(1) }]);
  store.openReplies(key(1));
  await settle();
  expect(replies(1)).toEqual([285, 300, false]);
  for (let page = 0; page < 9; page++) {
    store.moreReplies(key(1), "earlier");
    await settle();
  }
  expect(replies(1)).toEqual([141, 268, true]);
  store.openReplies(key(1), 275);
  await settle();
  expect(replies(1)).toEqual([269, 284, true]);

  // Two are read side by side. The one that grows gives up its own far side,
  // and when all of it is in view nothing moves until the person asks.
  store.retainReplies([{ key: key(1), first: 269, last: 284 }, { key: key(2), first: 290, last: 300 }]);
  store.openReplies(key(2));
  for (let page = 0; page < 7; page++) {
    store.moreReplies(key(1), "earlier");
    await settle();
  }
  expect([replies(1), replies(2)]).toEqual([[173, 284, true], [285, 300, false]]);
  expect(store.getSnapshot().replies(key(1))).toMatchObject({ full: "earlier", reading: false });
  store.retainReplies([{ key: key(1), first: 173, last: 180 }, { key: key(2), first: 290, last: 300 }]);
  store.moreReplies(key(1), "earlier");
  await settle();
  expect([replies(1), replies(2)]).toEqual([[157, 268, true], [285, 300, false]]);
  expect(store.getSnapshot().replies(key(1))?.full).toBeUndefined();
  store.openReplies(key(1), 156);
  await settle();
  expect(replies(1)).toEqual([141, 156, true]);

  // Ten open at once do not fit. What is needed most stays, and nothing that
  // was let go is read again by itself.
  const open = Array.from({ length: 10 }, (_, index) => key(index + 1));
  store.retainReplies(open.map(key => ({ key })));
  state.asked = [];
  for (const thread of open.slice(1)) {
    store.openReplies(thread);
    await settle();
  }
  expect(state.asked).toHaveLength(9);
  const held = open.filter(thread => store.getSnapshot().replies(thread)?.rows.length);
  expect(held).toHaveLength(8);
  expect(held).toContain(key(1));
  expect(held).toContain(key(10));
  stop();
});

it("keeps every other reply in its place when one is deleted, here or in another window", async () => {
  const { state, access } = host(2, 40);
  const store = createBranchDiscussions(access, branch);
  const stop = store.start();
  await store.refresh();
  store.retainReplies([{ key: key(1), first: 25, last: 40 }]);
  store.openReplies(key(1));
  await settle();
  store.moreReplies(key(1), "earlier");
  await settle();
  const shown = () => present(store.getSnapshot().replies(key(1)), "replies");
  const texts = () => shown().rows.map(post => post.revision.body);
  const without = (...numbers: number[]) => Array.from({ length: 32 }, (_, index) => numbers.includes(index + 9) ? "" : `reply-${index + 9}`);
  expect(texts()).toEqual(without());

  expect(await present(store.remove, "remove")(shown().rows[20])).toBeUndefined();
  expect(texts()).toEqual(without(29));
  await settle();
  expect(shown()).toMatchObject({ first: 9, more: false });
  expect(store.getSnapshot().thread(key(1))).toMatchObject({ replies: 39, lastReply: 40 });

  state.deleted.add("reply-12").add("root-1");
  state.revision++;
  await store.refresh();
  await settle();
  expect(texts()).toEqual(without(12, 29));
  expect(shown()).toMatchObject({ first: 9, more: false });
  expect(store.getSnapshot().thread(key(1))?.thread.root).toMatchObject({ deleted: true, revision: { body: "" } });
  stop();
});

it("brings no deleted text back from what it held or had asked for", async () => {
  const { state, access, post } = host(40, 3);
  const store = createBranchDiscussions(access, branch);
  const stop = store.start();
  await store.refresh();
  const remove = present(store.remove, "remove");
  const row = (at: number) => store.getSnapshot().items.find(item => item.key === key(at));
  const bodies = () => store.getSnapshot().replies(key(2))?.rows.map(post => post.revision.body);

  // A page of each list, a text and replies are on their way with what is
  // deleted before they come.
  let arrive = () => {};
  state.late = new Promise(resolve => { arrive = resolve; });
  state.asked = [];
  const page = store.turn("more");
  store.setFilter({ openOnly: true });
  store.drawThreads?.([key(2)]);
  store.retainReplies([{ key: key(2) }]);
  store.openReplies(key(2));
  await vi.waitFor(() => expect(state.asked.map(({ kind }) => kind).sort()).toEqual(["discussions", "discussions", "discussionsAt", "review"]));
  await remove(post("thread-2", "root-2"));
  await remove(post("thread-2", "reply-3"));
  const returned: unknown[] = [];
  const unsubscribe = store.subscribe(() => {
    const shown = [row(2)?.preview, store.getSnapshot().thread(key(2))?.thread.root.revision.body, bodies()?.[2]].filter(Boolean);
    if (shown.length) returned.push(shown);
  });
  state.late = undefined;
  arrive();
  await page;
  await vi.waitFor(() => {
    expect(row(2)).toMatchObject({ deleted: true });
    expect(store.getSnapshot().thread(key(2))?.thread.root).toMatchObject({ deleted: true });
    expect(bodies()).toEqual(["reply-1", "reply-2", ""]);
  });
  store.setFilter({ openOnly: false });
  expect(row(2)).toMatchObject({ deleted: true });
  await store.refresh();
  expect(returned).toEqual([]);
  unsubscribe();

  // Nothing can be read after this one.
  state.down = true;
  await remove(post("thread-3", "root-3"));
  await store.refresh();
  expect(row(3)).toMatchObject({ deleted: true, preview: "" });
  state.down = false;

  // Folded, and far from the part of the list that is held: nothing here
  // tells that another window deleted one of its replies.
  store.drawThreads?.([]);
  await store.refresh();
  store.openReplies(key(40));
  await settle();
  expect(store.getSnapshot().replies(key(40))?.rows).toHaveLength(3);
  state.deleted.add("reply-2");
  state.revision++;
  await store.refresh();
  expect(store.getSnapshot().replies(key(40))).toBeUndefined();
  store.openReplies(key(40));
  await settle();
  expect(store.getSnapshot().replies(key(40))?.rows.map(post => post.revision.body)).toEqual(["reply-1", "", ""]);
  stop();
});

it("goes back to the open threads that are left when all those shown were closed", async () => {
  const { state, access } = host(100, 0);
  const store = createBranchDiscussions(access, branch);
  const stop = store.start();
  await store.refresh();
  store.setFilter({ openOnly: true });
  await settle();
  for (let page = 0; page < 6; page++) await store.turn("more");
  expect(store.getSnapshot()).toMatchObject({ newer: true, more: false });

  state.closedAfter = 20;
  state.revision++;
  await store.refresh();
  const { items, newer, more, position } = store.getSnapshot();
  expect(items.map(item => item.at)).toEqual(Array.from({ length: 16 }, (_, index) => index + 5));
  expect({ newer, more, last: position(key(20))?.last }).toEqual({ newer: true, more: false, last: true });
  await store.turn("newer");
  expect(store.getSnapshot()).toMatchObject({ newer: false, more: false });
  expect(store.getSnapshot().items).toHaveLength(20);
  stop();
});
