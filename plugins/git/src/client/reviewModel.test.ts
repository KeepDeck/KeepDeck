import type { GitComparison, GitOperations, GitReviewResult, ReviewAssignment, ReviewDraft, ReviewThread } from "@keepdeck/plugin-api";
import { expect, it, vi } from "vitest";
import { createBranchReviewAssignment } from "./branchReviewAssignment";
import type { BranchReviewFiles } from "./branchReviewFiles";
import { createReview, createReviewAccess, AssignmentChanges, ReviewInputs } from "./reviewModel";

const file: GitComparison = {
  scope: "scope", version: "version", before: null, edits: [],
  after: { path: "a", mode: null, oid: null, content: { kind: "text", text: "different\nnow\n" } },
};
const current = { reviewUid: "uid", number: 2 };
const summary = { current, number: 78, snapshot: "s" };
const draft: ReviewDraft = {
  message: { reviewUid: "uid", messageId: "draft" }, body: "note",
  threadId: "thread", round: 2, version: 3,
  anchor: {
    side: "after", path: "a", lines: { start: 0, end: 1 }, quote: "original\n", position: { kind: "missing" },
  },
};
const root: ReviewThread = {
  root: { author: { kind: "user" }, revision: draft }, status: "open", version: 0,
  canMarkReady: true, canDecide: false, canResolve: false, canReopen: false,
};
function reply(result: GitReviewResult) {
  return { ok: true as const, snapshot: "s", result, recipients: [{ pane: "p", assignmentUuid: "seat" }] };
}
const history = reply({ kind: "review", review: summary, assignment: null, items: { kind: "threads", rows: [root] }, next: null });

it("bounds a full page after saving and never carries an invisible selection to publication", async () => {
  const page = Array.from({ length: 16 }, (_, i) => ({
    ...draft, message: { ...draft.message, messageId: String(i) },
  }));
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", items: page, before: null }))
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [], before: null }))
    .mockResolvedValueOnce(reply({ kind: "draft", draft }))
    .mockResolvedValueOnce(reply({ kind: "drafts", items: [draft, ...page.slice(0, 15)], before: 2 }))
    .mockResolvedValueOnce(reply({ kind: "drafts", items: [page[15]], before: null }))
    .mockResolvedValueOnce({ ok: false, error: "denied" });
  const model = createReview({ review }, file);
  await model.refresh();
  model.select(current, false);
  model.toggleDraft("15");
  model.toggleDraft("1");
  model.pick("after", 0, false);
  model.body("Text");
  await model.save();
  expect(model.getSnapshot().drafts).toHaveLength(16);
  expect(model.getSnapshot().selected).toEqual(["draft", "1"]);
  await model.turnDraftPage("older");
  expect(review).toHaveBeenLastCalledWith(file, "s", { kind: "list", before: 2 });
  expect(model.getSnapshot().drafts).toEqual([page[15]]);
  expect(model.getSnapshot().selected).toEqual([]);
  await model.publish();
  expect(review).toHaveBeenCalledTimes(5);
  await model.turnDraftPage("newer");
  expect(review).toHaveBeenLastCalledWith(file, "s", { kind: "list", before: undefined });
  expect(model.getSnapshot()).toMatchObject({ drafts: [], failure: "denied", draftCursors: [] });
  expect(model.getSnapshot().snapshot).toBeUndefined();
});

it("keeps the published review in the picker when its first thread read fails", async () => {
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [draft] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", before: null, items: [] }))
    .mockResolvedValueOnce(reply({ kind: "publication", publication: { id: "batch", reviewUid: "uid", number: 78, round: 2 } }))
    .mockRejectedValueOnce(new Error("unavailable"))
    .mockResolvedValueOnce(reply({ kind: "draft", draft }));
  const model = createReview({ review }, file);
  await model.refresh();
  model.select(current, false);
  model.toggleDraft("draft");
  await model.publish();
  expect(model.getSnapshot()).toMatchObject({
    failure: "unavailable", notice: "published", drafts: [], catalog: [summary], current,
  });
  model.pick("after", 0, false);
  model.body("Continue this review");
  await model.save();
  expect(review.mock.calls[review.mock.calls.length - 1]?.[2]).toMatchObject({ kind: "create", review: current });
});

it("clears a private selection that disappears before the catalog fails", async () => {
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [draft] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", before: null, items: [] }))
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [] }))
    .mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValueOnce(reply({ kind: "draft", draft }));
  const model = createReview({ review }, file);
  await model.refresh();
  model.select(current, false);
  await model.refresh();
  expect(model.getSnapshot().current).toBeUndefined();
  model.pick("after", 0, false);
  model.body("Start a new review");
  await model.save();
  expect(review.mock.calls[review.mock.calls.length - 1]?.[2]).toMatchObject({ kind: "create", review: undefined });
});

it("starts a new review when a replayed save is no longer among the listed drafts", async () => {
  const others = Array.from({ length: 16 }, (_, i) => ({
    ...draft, message: { reviewUid: "other" + i, messageId: "other" + i },
  }));
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: others }))
    .mockResolvedValueOnce(reply({ kind: "reviews", before: null, items: [] }))
    .mockRejectedValueOnce(new Error("lost receipt"))
    .mockResolvedValueOnce(reply({ kind: "draft", draft }))
    .mockResolvedValueOnce(reply({ kind: "drafts", before: 14, items: others }))
    .mockResolvedValueOnce(reply({ kind: "draft", draft: others[0] }));
  const model = createReview({ review }, file);
  await model.refresh();
  model.pick("after", 0, false);
  model.body("note");
  await model.save();
  await model.save();
  expect(review.mock.calls[2]).toEqual(review.mock.calls[3]);
  expect(model.getSnapshot()).toMatchObject({ notice: "saved", current: undefined, selected: [], body: "", drafts: others });
  model.pick("after", 0, false);
  model.body("Another note");
  await model.save();
  expect(review.mock.calls[5][2]).toMatchObject({ kind: "create", review: undefined, body: "Another note" });
});

it("retires the old draft cursors immediately after saving, even if the newest page is unavailable", async () => {
  const saved = { ...draft, body: "New", message: { ...draft.message, messageId: "new" } };
  const catalog = reply({ kind: "reviews", before: null, items: [summary] });
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: 30, items: [] }))
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce(reply({ kind: "drafts", before: 14, items: [draft] }))
    .mockResolvedValueOnce(history)
    .mockResolvedValueOnce(reply({ kind: "draft", draft: saved }))
    .mockRejectedValueOnce(new Error("lost page"))
    .mockResolvedValueOnce(reply({ kind: "drafts", before: 31, items: [saved] }))
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce(history);
  const model = createReview({ review }, file);
  await model.refresh();
  await model.turnDraftPage("older");
  await model.select(current);
  model.pick("after", 0, false);
  model.body("New");
  await model.save();
  expect(model.getSnapshot()).toMatchObject({
    failure: "unavailable", notice: "saved", drafts: [saved], draftCursors: [], selected: ["new"],
  });
  expect(model.getSnapshot().olderDrafts).toBeUndefined();
  await model.turnDraftPage("older");
  await model.turnDraftPage("newer");
  expect(review).toHaveBeenCalledTimes(6);
  await model.refresh();
  expect(model.getSnapshot()).toMatchObject({ olderDrafts: 31, draftCursors: [], drafts: [saved] });
  expect(review.mock.calls.filter(([, , action]) => action.kind === "create")).toHaveLength(1);
});

it("grants explicitly on a published review and reloads the assignment after a lost revocation receipt", async () => {
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [summary], before: null }))
    .mockResolvedValueOnce(history)
    .mockResolvedValueOnce(reply({ kind: "assignment", assignment: { assignmentUuid: "seat", epoch: "first" } }))
    .mockRejectedValueOnce(new Error("lost"))
    .mockResolvedValueOnce(reply({ kind: "review", review: summary, assignment: { assignmentUuid: null, epoch: "second" },
      items: { kind: "threads", rows: [] }, next: null }))
    .mockResolvedValueOnce({ ok: false, error: "conflict" });
  const model = createReview({ review }, file);
  await model.refresh();
  model.toggleRecipient("seat");
  await model.assign("seat");
  expect(review).toHaveBeenCalledTimes(2);
  await model.select(current);
  await model.assign("seat");
  expect(model.getSnapshot().recipients).toEqual([]);
  await model.assign(null);
  await model.assign("seat");
  expect(review).toHaveBeenCalledTimes(5);
  expect(model.getSnapshot().assignment).toBeUndefined();
  await model.select(current);
  await model.assign("seat");
  expect(model.getSnapshot().failure).toBe("conflict");
  expect(review.mock.calls.map(call => call[2]).filter(a => a.kind === "assign")).toEqual([
    { kind: "assign", current, assignmentUuid: "seat", expectedEpoch: null },
    { kind: "assign", current, assignmentUuid: null, expectedEpoch: "first" },
    { kind: "assign", current, assignmentUuid: "seat", expectedEpoch: "second" },
  ]);
});

it("publishes only checked revisions and keeps the same key across an uncertain delivery", async () => {
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [
      draft, { ...draft, message: { reviewUid: "uid", messageId: "private" } },
    ] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [], before: null }))
    .mockRejectedValueOnce(new Error("lost"))
    .mockResolvedValueOnce(reply({ kind: "publication", publication: { id: "batch", reviewUid: "uid", number: 78, round: 2 } }))
    .mockResolvedValueOnce(history)
    .mockResolvedValueOnce(reply({ kind: "deliveries", items: [
      { recipient: { kind: "agent", assignmentUuid: "seat" }, status: "stopped" },
    ] }));
  const model = createReview({ review }, file);
  await model.refresh();
  model.select(current, false);
  model.toggleDraft("draft");
  model.toggleRecipient("seat");
  await model.publish();
  expect(model.getSnapshot().drafts).toHaveLength(2);
  expect(model.getSnapshot().failure).toBe("unavailable");
  await model.publish();
  expect(review.mock.calls[2]).toEqual(review.mock.calls[3]);
  expect(review.mock.calls[3][2]).toEqual({
    kind: "publish", reviewUid: "uid", round: 2, key: expect.any(String),
    selected: [{ messageId: "draft", version: 3 }], recipients: [{ kind: "agent", assignmentUuid: "seat" }],
  });
  const result = model.getSnapshot();
  expect(result.drafts.map(d => d.message.messageId)).toEqual(["private"]);
  expect(result.receipts?.[0].status).toBe("stopped");
  expect(result.threads).toEqual([root]);
});

it("keeps a reply on the published thread and separates changed lines from its original quote", async () => {
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [summary], before: null }))
    .mockResolvedValueOnce(history)
    .mockResolvedValueOnce(reply({ kind: "review", review: summary, assignment: null, items: { kind: "replies", rows: [] }, next: null }))
    .mockResolvedValueOnce(reply({ kind: "review", review: summary, assignment: null, items: { kind: "decisions", rows: [] }, next: null }))
    .mockResolvedValueOnce(reply({ kind: "draft", draft: { ...draft, body: "Question?" } }));
  const model = createReview({ review }, file);
  await model.refresh();
  await model.select(current);
  await model.openThread(root);
  if (!draft.anchor) throw new Error("Missing test anchor");
  expect(model.currentExcerpt(draft.anchor)?.text).toBe("different\n");
  expect(draft.anchor.quote).toBe("original\n");
  model.body("Question?");
  await model.save();
  expect(review.mock.calls[5][2]).toEqual({
    kind: "replyDraft", current, threadId: "thread", key: expect.any(String), body: "Question?",
  });
  expect(model.getSnapshot().selected).toEqual(["draft"]);
});

it("drops a removed Notify recipient on refresh without selecting its replacement", async () => {
  const seat = [{ pane: "p", assignmentUuid: "replacement" }];
  const drafts = reply({ kind: "drafts", before: null, items: [draft] });
  const reviews = reply({ kind: "reviews", items: [], before: null });
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(drafts).mockResolvedValueOnce(reviews)
    .mockResolvedValueOnce({ ...drafts, recipients: [] })
    .mockResolvedValueOnce({ ...reviews, recipients: seat })
    .mockResolvedValue({ ok: false, error: "unavailable" });
  const model = createReview({ review }, file);
  await model.refresh();
  model.select(current, false);
  model.toggleRecipient("seat");
  await model.refresh();
  expect(model.getSnapshot().recipients).toEqual([]);
  model.toggleRecipient("seat");
  model.toggleDraft("draft");
  await model.publish();
  expect(review.mock.calls[review.mock.calls.length - 1]?.[2]).toMatchObject({ kind: "publish", recipients: [] });
  model.toggleRecipient("replacement");
  await model.publish();
  expect(review.mock.calls[review.mock.calls.length - 1]?.[2]).toMatchObject({
    kind: "publish", recipients: [{ kind: "agent", assignmentUuid: "replacement" }],
  });
});

it("keeps an earlier selection in the picker and refreshes the exact round a new comment will target", async () => {
  const first = reply({ kind: "reviews", items: [{ ...summary, number: 98,
    current: { ...current, reviewUid: "newer" } }], before: 98 });
  const drafts = reply({ kind: "drafts", before: null, items: [] });
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(drafts).mockResolvedValueOnce(first)
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [summary], before: null }))
    .mockResolvedValueOnce(history)
    .mockResolvedValueOnce(drafts).mockResolvedValueOnce(first)
    .mockResolvedValueOnce(history)
    .mockResolvedValueOnce(reply({ kind: "draft", draft }));
  const model = createReview({ review }, file);
  await model.refresh();
  await model.earlier();
  await model.select(current);
  await model.refresh();
  const state = model.getSnapshot();
  expect(state.catalog.filter(item => item.current.reviewUid === state.current?.reviewUid)).toEqual([summary]);
  expect(review.mock.calls[review.mock.calls.length - 1]?.[2]).toMatchObject({ kind: "review", reviewUid: current.reviewUid });
  model.pick("after", 0, false);
  model.body("Text");
  await model.save();
  expect(review.mock.calls[review.mock.calls.length - 1]?.[2]).toMatchObject({ kind: "create", review: current });
});

it("bounds unsent text without evicting earlier input or reusing its review or coordinates", () => {
  const inputs = new ReviewInputs();
  const review = vi.fn<GitOperations["review"]>();
  for (let n = 0; n < 8; n++) {
    const model = createReview({ review }, file, inputs);
    model.select(current, false);
    model.body("Text " + n);
  }
  const next = createReview({ review }, file, inputs);
  expect(next.getSnapshot().current).toBeUndefined();
  expect(next.getSnapshot().span).toBeUndefined();
  expect(next.getSnapshot().body).toBe("");
  next.body("Ninth");
  expect(next.getSnapshot().inputLimit).toBe("count");
  expect(next.getSnapshot().recovered.map(note => note.body)).toEqual(Array.from({ length: 8 }, (_, i) => "Text " + i));
  next.discardRecovered(next.getSnapshot().recovered[0].id);
  next.body("Ninth");
  next.body("a".repeat(65537));
  expect(next.getSnapshot()).toMatchObject({ inputLimit: "length", body: "Ninth" });
  next.edit();
  expect(inputs.pending.size).toBe(7);
  expect(review).not.toHaveBeenCalled();
});

it("retires only the saved input when a save completes after a comparison was replaced", async () => {
  const inputs = new ReviewInputs();
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [], before: null }))
    .mockResolvedValueOnce(reply({ kind: "draft", draft }));
  const old = createReview({ review }, file, inputs);
  await old.refresh();
  old.pick("after", 0, false);
  old.body("first");
  const save = old.save();
  const next = createReview({ review }, file, inputs);
  const notify = vi.fn();
  const off = next.subscribe(notify);
  const also = next.subscribe(() => {});
  also();
  next.body("second");
  expect(next.getSnapshot().recovered.map(item => item.body)).toEqual(["first"]);
  notify.mockClear();
  await save;
  expect(notify).toHaveBeenCalledTimes(1);
  expect(next.getSnapshot()).toMatchObject({ recovered: [], body: "second" });
  expect([...inputs.pending.values()].map(item => item.body)).toEqual(["second"]);
  off();
  expect(inputs.removals.size).toBe(0);
});

it("retries a failed receipt check with the same publication, including on Refresh, without republishing", async () => {
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [draft] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [], before: null }))
    .mockResolvedValueOnce(reply({ kind: "publication", publication: { id: "batch", reviewUid: "uid", number: 78, round: 2 } }))
    .mockResolvedValueOnce(history)
    .mockRejectedValueOnce(new Error("network"))
    .mockResolvedValueOnce(reply({ kind: "deliveries", items: [{ recipient: { kind: "user" }, status: "pending" }] }))
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [summary], before: null }))
    .mockResolvedValueOnce(history)
    .mockResolvedValueOnce(reply({ kind: "deliveries", items: [{ recipient: { kind: "user" }, status: "delivered" }] }));
  const model = createReview({ review }, file);
  await model.refresh();
  model.select(current, false);
  model.toggleDraft("draft");
  model.toggleRecipient("seat");
  await model.publish();
  expect(model.getSnapshot()).toMatchObject({
    notice: "published", delivery: { publicationId: "batch" }, deliveryFailure: "unavailable", failure: undefined,
  });
  await model.check();
  expect(model.getSnapshot().receipts?.[0].status).toBe("pending");
  expect(model.getSnapshot().deliveryFailure).toBeUndefined();
  await model.refresh();
  expect(model.getSnapshot().receipts?.[0].status).toBe("delivered");
  const actions = review.mock.calls.map(([, , action]) => action);
  expect(actions.filter(a => a.kind === "publish")).toHaveLength(1);
  expect(actions.filter(a => a.kind === "deliveries")).toEqual(
    Array(3).fill({ kind: "deliveries", publicationId: "batch" }),
  );
});

it("does not restore a revoked assignment from a late thread page or retain observers", async () => {
  const changes = new AssignmentChanges();
  let resolve!: (value: Awaited<ReturnType<GitOperations["review"]>>) => void;
  const review = vi.fn<GitOperations["review"]>().mockImplementationOnce(() => new Promise(done => { resolve = done; }));
  const model = createReview({ review }, file, new ReviewInputs(), changes);
  const stop = model.subscribe(() => {});
  changes.confirm("uid", { assignmentUuid: "seat", epoch: "first" });
  const read = model.select(current);
  const revoked = { assignmentUuid: null, epoch: "second" };
  changes.settle(current, "first", revoked, () => {});
  changes.settle({ ...current, reviewUid: "another" }, "first", undefined, () => {});
  resolve(reply({ kind: "review", review: summary, assignment: { assignmentUuid: "seat", epoch: "first" },
    items: { kind: "threads", rows: [root] }, next: null }));
  await read;
  expect(model.getSnapshot()).toMatchObject({ assignment: revoked, threads: [root] });
  stop();
  expect(changes.listeners.size).toBe(0);
});

it.each(["denied", "conflict", "unavailable"] as const)("does not replay a %s public revocation", async error => {
  const reply = { ok: true as const, recipients: [] };
  const catalog = { ...reply, result: { kind: "reviews" as const, items: [summary], before: null } };
  const reviewAccess = vi.fn<GitOperations["reviewAccess"]>()
    .mockResolvedValueOnce(catalog)
    .mockResolvedValueOnce({ ...reply, result: {
      kind: "review", review: summary, assignment: { assignmentUuid: "prior", epoch: "old" },
      items: { kind: "rounds", rows: [] }, next: null,
    } })
    .mockResolvedValueOnce({ ok: false, error })
    .mockResolvedValueOnce(catalog);
  const model = createReviewAccess({ reviewAccess }, "scope");
  const ready = new Promise<void>(resolve => {
    const stop = model.subscribe(() => {
      if (!model.getSnapshot().loading) { stop(); resolve(); }
    });
  });
  const close = model.start();
  await ready;
  expect(model.getSnapshot().catalog).toHaveLength(1);
  await model.select("other");
  await model.select("uid");
  await Promise.all([model.revoke(), model.revoke()]);
  expect(model.getSnapshot().failure).toBe(error);
  expect(model.getSnapshot().assignment).toBeUndefined();
  if (error === "denied") expect(model.getSnapshot().catalog).toEqual([]);
  await model.revoke();
  await model.refresh();
  await model.revoke();
  expect(reviewAccess.mock.calls.map(([, action]) => action.kind)).toEqual(["reviews", "review", "assign", "reviews"]);
  close();
  await model.refresh();
  expect(reviewAccess).toHaveBeenCalledTimes(4);
});

type AccessAnswer = Awaited<ReturnType<GitOperations["reviewAccess"]>>;
const seat = (epoch: string) => ({ assignmentUuid: "seat", epoch });
const vacant = (epoch: string) => ({ assignmentUuid: null, epoch });

/** Both panels show the first grant, and the catalog's revocation is on its way. */
async function lateRevocation() {
  const changes = new AssignmentChanges();
  const page = (assignment: ReviewAssignment) => reply({
    kind: "review", review: summary, assignment, items: { kind: "threads", rows: [] }, next: null });
  const review = vi.fn<GitOperations["review"]>()
    .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [] }))
    .mockResolvedValueOnce(reply({ kind: "reviews", items: [summary], before: null }))
    .mockResolvedValueOnce(page(seat("first")));
  let answer!: (value: AccessAnswer) => void;
  const reviewAccess = vi.fn<GitOperations["reviewAccess"]>()
    .mockResolvedValueOnce({ ok: true, recipients: [], result: { kind: "reviews", items: [summary], before: null } })
    .mockResolvedValueOnce({ ok: true, recipients: [], result: {
      kind: "review", review: summary, assignment: seat("first"), items: { kind: "rounds", rows: [] }, next: null } })
    .mockImplementationOnce(() => new Promise(done => { answer = done; }));
  const diff = createReview({ review }, file, new ReviewInputs(), changes);
  diff.subscribe(() => {});
  await diff.refresh();
  await diff.select(current);
  const access = createReviewAccess({ reviewAccess }, "scope", changes);
  const close = access.start();
  await vi.waitFor(() => expect(access.getSnapshot().loading).toBe(false));
  await access.select("uid");
  const revoking = access.revoke();
  return {
    access, close, diff, page, review, reviewAccess,
    async deliver(value: AccessAnswer) { answer(value); await revoking; },
  };
}

it.each<[string, string, AccessAnswer]>([
  ["success", "open", { ok: true, recipients: [], result: { kind: "assignment", assignment: vacant("second") } }],
  ["success", "closed", { ok: true, recipients: [], result: { kind: "assignment", assignment: vacant("second") } }],
  ["failure", "closed", { ok: false, error: "unavailable" }],
])("keeps a newer grant when a revocation reports %s late with the catalog %s", async (_, catalog, late) => {
  const { access, close, diff, page, review, reviewAccess, deliver } = await lateRevocation();
  review.mockResolvedValueOnce(page(vacant("second")))
    .mockResolvedValueOnce(reply({ kind: "assignment", assignment: seat("third") }));
  await diff.select(current);
  await diff.assign("seat");
  if (catalog === "closed") close();
  await deliver(late);
  expect(diff.getSnapshot().assignment).toEqual(seat("third"));
  if (catalog === "open") {
    expect(access.getSnapshot()).toMatchObject({ assignment: seat("third"), revoked: false, loading: false });
    // A revocation that really follows still reaches both panels.
    reviewAccess.mockResolvedValueOnce({ ok: true, recipients: [], result: { kind: "assignment", assignment: vacant("fourth") } });
    await access.revoke();
    expect(reviewAccess).toHaveBeenLastCalledWith("scope", { kind: "assign", current, expectedEpoch: "third", assignmentUuid: null });
    expect(access.getSnapshot()).toMatchObject({ assignment: vacant("fourth"), revoked: true });
    expect(diff.getSnapshot().assignment).toEqual(vacant("fourth"));
  }
});

it("does not let a late grant undo the revocation that followed it", async () => {
  const { access, diff, page, review, reviewAccess, deliver } = await lateRevocation();
  await deliver({ ok: true, recipients: [], result: { kind: "assignment", assignment: vacant("second") } });
  expect(diff.getSnapshot().assignment).toEqual(vacant("second"));
  let answer!: (value: ReturnType<typeof page>) => void;
  review.mockImplementationOnce(() => new Promise(done => { answer = done; }));
  const granting = diff.assign("seat");
  reviewAccess.mockResolvedValueOnce({ ok: true, recipients: [], result: {
    kind: "review", review: summary, assignment: seat("third"), items: { kind: "rounds", rows: [] }, next: null } })
    .mockResolvedValueOnce({ ok: true, recipients: [], result: { kind: "assignment", assignment: vacant("fourth") } });
  await access.select("uid");
  await access.revoke();
  answer(reply({ kind: "assignment", assignment: seat("third") }));
  await granting;
  expect(diff.getSnapshot().assignment).toEqual(vacant("fourth"));
  expect(access.getSnapshot().assignment).toEqual(vacant("fourth"));
});


it("shares an explicit branch grant with the diff for exactly one review on the same pair", async () => {
  const other = { ...summary, number: 79, current: { ...current, reviewUid: "another" } };
  const changes = new AssignmentChanges();
  const prior = seat("prior");
  const granted = seat("granted");
  const removed = vacant("removed");
  const page = (review: typeof summary, assignment: ReviewAssignment | null) =>
    reply({ kind: "review", review, assignment, items: { kind: "rounds", rows: [] }, next: null });
  const openedDiff = (review: typeof summary, assignment: ReviewAssignment | null) => createReview({
    review: vi.fn<GitOperations["review"]>()
      .mockResolvedValueOnce(reply({ kind: "drafts", before: null, items: [] }))
      .mockResolvedValueOnce(reply({ kind: "reviews", before: null, items: [other, summary] }))
      .mockResolvedValueOnce(page(review, assignment)),
  }, file, new ReviewInputs(), changes);
  const diff = openedDiff(summary, prior);
  const assignedDiff = openedDiff(other, null);
  const stop = diff.subscribe(() => {});
  const stopAssigned = assignedDiff.subscribe(() => {});
  const review = vi.fn<BranchReviewFiles["review"]>()
    .mockResolvedValueOnce(page(other, null))
    .mockResolvedValueOnce(reply({ kind: "assignment", assignment: granted }))
    .mockResolvedValueOnce(reply({ kind: "assignment", assignment: removed }));
  const branch = createBranchReviewAssignment({ review }, changes);

  try {
    await diff.refresh();
    await diff.select(current);
    await assignedDiff.refresh();
    await assignedDiff.select(other.current);
    expect(assignedDiff.getSnapshot().assignment).toBeNull();
    // The discussion supplies its UID even if its summary is outside the visible catalog page.
    const close = branch.open(other.current.reviewUid, "s");
    try {
      await vi.waitFor(() => expect(branch.getSnapshot().busy).toBe(false));
      await branch.assign("seat");
      expect(diff.getSnapshot().assignment).toEqual(prior);
      expect(assignedDiff.getSnapshot().assignment).toEqual(granted);
      await branch.assign(null);
      expect(assignedDiff.getSnapshot().assignment).toEqual(removed);
      expect(diff.getSnapshot().assignment).toEqual(prior);
      expect(review.mock.calls.map(([, snapshot, action]) => [snapshot, action])).toEqual([
        ["s", { kind: "review", reviewUid: other.current.reviewUid, page: { kind: "rounds", after: 0 } }],
        ["s", { kind: "assign", current: other.current, expectedEpoch: null, assignmentUuid: "seat" }],
        ["s", { kind: "assign", current: other.current, expectedEpoch: granted.epoch, assignmentUuid: null }],
      ]);
    } finally {
      close();
    }
  } finally {
    stop();
    stopAssigned();
  }
  expect(changes.listeners.size).toBe(0);
});

it("drops a prior branch assignment read and requires a fresh read after a refusal", async () => {
  const other = { ...summary, number: 79, current: { ...current, reviewUid: "another" } };
  const page = (review: typeof summary, assignment: ReviewAssignment | null) =>
    reply({ kind: "review", review, assignment, items: { kind: "rounds", rows: [] }, next: null });
  let deliver!: (answer: ReturnType<typeof page>) => void;
  const review = vi.fn<BranchReviewFiles["review"]>()
    .mockImplementationOnce(() => new Promise(resolve => { deliver = resolve; }))
    .mockResolvedValueOnce(page(other, null))
    .mockResolvedValueOnce({ ok: false, error: "denied" })
    .mockResolvedValueOnce(page(other, seat("fresh")));
  const branch = createBranchReviewAssignment({ review });
  branch.open(summary.current.reviewUid, "s", summary.current)();
  const close = branch.open(other.current.reviewUid, "s", other.current);
  try {
    expect(review).toHaveBeenCalledTimes(1);
    deliver(page(summary, seat("old")));
    await vi.waitFor(() => expect(branch.getSnapshot()).toMatchObject({ busy: false, assignment: null }));
    await branch.assign("seat");
    expect(branch.getSnapshot()).toMatchObject({ busy: false, failure: "denied", assignment: undefined });
    await branch.assign("seat");
    expect(review).toHaveBeenCalledTimes(3);
    await branch.refresh();
    expect(branch.getSnapshot()).toMatchObject({ busy: false, failure: undefined, assignment: seat("fresh") });
  } finally {
    close();
  }
  expect(branch.getSnapshot()).toEqual({ busy: false, seats: [] });
});
