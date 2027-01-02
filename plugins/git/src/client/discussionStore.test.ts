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
  const state = { threads, replies, revision: 1, denied: false, asked: [] as GitReviewAccessAction[] };
  const post = (thread: string, messageId: string): ReviewPost => ({ author: { kind: "user" }, revision: {
    message: { reviewUid: "review", messageId }, threadId: thread, anchor: null, version: 1, round: 1, body: messageId } });
  const review = { number: 1, snapshot: "tip", current: { reviewUid: "review", number: 1 } };
  const access = async (action: GitReviewAccessAction): Promise<GitReviewAccessAnswer> => {
    state.asked.push(action);
    await Promise.resolve();
    if (state.denied) return { ok: false, error: "denied" };
    const ok = { ok: true as const, recipients: [] };
    const totals = { open: state.threads, revision: state.revision };
    if (action.kind === "openDiscussions") return { ...ok, result: { kind: "openDiscussions", ...totals } };
    if (action.kind === "discussions") {
      const { after } = action;
      if (after && after.revision !== state.revision) return { ok: false, error: "conflict" };
      const from = after?.message ?? 0;
      const numbers = Array.from({ length: Math.min(16, state.threads - from) }, (_, index) => from + index + 1);
      return { ...ok, result: { kind: "discussions", ...totals,
        reviews: [{ ...review, author: { kind: "user" }, assignment: null, open: state.threads, provenance: null }],
        items: numbers.map(number => ({ snapshot: "tip", at: number, replies: state.replies, thread: { root: post(`thread-${number}`, `root-${number}`), status: "open",
          version: 1, canDecide: false, canMarkReady: false, canReopen: false, canResolve: false } })),
        next: from + 16 < state.threads ? { revision: state.revision, review: 1, message: from + 16 } : null } };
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

it("starts over when something changed between pages, and forgets everything with the access", async () => {
  const { state, access } = host(40, 1);
  const store = createBranchDiscussions(access, branch);
  const stop = store.start();
  await store.refresh();
  const keys = () => store.getSnapshot().items.map(item => item.key);
  expect(keys()).toHaveLength(16);
  await store.turn("more");
  expect(keys()).toEqual(Array.from({ length: 32 }, (_, index) => key(index + 1)));

  state.revision++;
  state.asked = [];
  await store.turn("more");
  expect(store.getSnapshot()).toMatchObject({ restarted: true, loading: false, failure: undefined });
  expect(keys()).toHaveLength(32);
  // One refused page and the two it holds, all of one state.
  expect(state.asked).toHaveLength(3);
  state.asked = [];
  await store.refresh();
  expect(state.asked.map(action => action.kind)).toEqual(["openDiscussions", "openDiscussions"]);

  // Another comparison of the branch holds a thread far down its list, which
  // has been answered since.
  const other = createBranchDiscussions(access, branch);
  const stopOther = other.start();
  const item = present(store.getSnapshot().thread(key(30)), "thread");
  state.replies = 2;
  state.asked = [];
  other.bring?.(key(30), item);
  expect(other.getSnapshot().thread(key(30))).toMatchObject({ replies: 1 });
  await Promise.all([other.refresh(), settle()]);
  expect(other.getSnapshot().items).toHaveLength(16);
  expect(other.getSnapshot().thread(key(30))).toMatchObject({ replies: 2 });
  expect(state.asked.filter(action => action.kind === "discussions")).toHaveLength(2);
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
  store.retainReplies([key(1)]);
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

  // Ten open at once do not fit. What is needed most stays, and nothing that
  // was let go is read again by itself.
  const open = Array.from({ length: 10 }, (_, index) => key(index + 1));
  store.retainReplies(open);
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
