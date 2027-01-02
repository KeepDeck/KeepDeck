import { expect, it } from "vitest";
import type { GitReviewAccessAction, GitReviewAccessAnswer, ReviewPost } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { threadKey } from "./branchReviewThreads";
import { createBranchDiscussions } from "./discussionStore";

const branch = { kind: "branch" as const, head: "tip", branch: "topic", base: { kind: "commit" as const, oid: "base" } };
const settle = () => new Promise<void>(resolve => { setTimeout(resolve); });
const key = (thread: number) => threadKey("review", `thread-${thread}`);

/** A review with so many threads, the newest last, each with so many replies. */
function host(threads: number, replies: number) {
  const state = { threads, replies, closedAfter: Infinity, revision: 1, denied: false, asked: [] as GitReviewAccessAction[] };
  const post = (thread: string, messageId: string): ReviewPost => ({ author: { kind: "user" }, revision: {
    message: { reviewUid: "review", messageId }, threadId: thread, anchor: null, version: 1, round: 1, body: messageId } });
  const review = { number: 1, snapshot: "tip", current: { reviewUid: "review", number: 1 } };
  const access = async (action: GitReviewAccessAction): Promise<GitReviewAccessAnswer> => {
    state.asked.push(action);
    await Promise.resolve();
    if (state.denied) return { ok: false, error: "denied" };
    const ok = { ok: true as const, recipients: [] };
    const totals = { open: Math.min(state.threads, state.closedAfter), revision: state.revision };
    if (action.kind === "openDiscussions") return { ...ok, result: { kind: "openDiscussions", ...totals } };
    if (action.kind === "discussions") {
      const { of, from } = action;
      const after = from && "after" in from ? from.after : undefined;
      const before = from && "before" in from ? from.before : undefined;
      const place = after ?? before;
      if (place && place.revision !== state.revision) return { ok: false, error: "conflict" };
      const all = of.kind === "threads" ? of.threads.map(({ at }) => at) : Array.from({ length: state.threads }, (_, index) => index + 1);
      const left = all.filter(at => !action.openOnly || at <= state.closedAfter).filter(at => after ? at > after.message : !before || at < before.message);
      const numbers = before ? left.slice(-16) : left.slice(0, 16);
      const edge = before ? numbers[0] : numbers[numbers.length - 1];
      return { ...ok, result: { kind: "discussions", ...totals,
        reviews: [{ ...review, author: { kind: "user" }, assignment: null, open: state.threads, provenance: null }],
        items: numbers.map(number => ({ snapshot: "tip", at: number, replies: state.replies, thread: { root: post(`thread-${number}`, `root-${number}`), status: "open",
          version: 1, canDecide: false, canMarkReady: false, canReopen: false, canResolve: false } })),
        next: left.length > 16 && edge ? { revision: state.revision, review: 1, message: edge } : null } };
    }
    if (action.kind !== "review" || action.page.kind === "rounds") return { ok: false, error: "invalid" };
    const { page } = action;
    const first = page.kind === "replies" ? page.after + 1 : Math.max(1, (page.before ?? state.replies + 1) - 16);
    const last = page.kind === "replies" ? Math.min(state.replies, page.after + 16) : (page.before ?? state.replies + 1) - 1;
    return { ...ok, result: { kind: "review", review, assignment: null, span: { first, start: first, end: last },
      next: page.kind === "replies" && last < state.replies ? { kind: "replies", threadId: page.threadId, after: last } : null,
      items: { kind: "replies", rows: Array.from({ length: last - first + 1 }, (_, index) => post(page.threadId, `reply-${first + index}`)) } } };
  };
  return { state, access };
}

it("reaches every thread both ways in a bounded window, and forgets everything with the access", async () => {
  const { state, access } = host(140, 1);
  const store = createBranchDiscussions(access, branch);
  const stop = store.start();
  await store.refresh();
  const walk = async (from: number | undefined, where: "newer" | "more") => {
    const met: string[] = [];
    for (let at = from === undefined ? from : key(from); ;) {
      const next = await store.step(at === undefined ? at : store.getSnapshot().thread(at), where);
      if (!next) return met;
      met.push(next);
      at = next;
      expect(store.getSnapshot().items.length).toBeLessThanOrEqual(48);
      // Others go on writing meanwhile. What is new stands at the end.
      if (next === key(100) && state.revision === 1) {
        state.revision++;
        state.threads++;
      }
    }
  };
  const keys = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, index) => key(from + index));
  expect(await walk(undefined, "more")).toEqual(keys(1, 141));
  expect(await walk(141, "newer")).toEqual(keys(1, 140).reverse());
  expect(store.getSnapshot().position(key(1))).toMatchObject({ number: 1 });
  expect(store.getSnapshot()).toMatchObject({ newer: false, more: true, loading: false, failure: undefined });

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
  const item = present(store.getSnapshot().thread(key(30)), "thread");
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
  expect(await other.step(item, "newer")).toBe(key(29));
  expect(await other.step(item, "more")).toBe(key(31));
  // So it does when the list went far away from it meanwhile.
  other.retainReplies([]);
  while (other.getSnapshot().more) await other.turn("more");
  expect(other.getSnapshot().thread(key(30))).toBeUndefined();
  expect(await other.step(item, "more")).toBe(key(31));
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
