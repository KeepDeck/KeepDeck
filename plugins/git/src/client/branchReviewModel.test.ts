import assert from "node:assert/strict";
import { expect, it, vi } from "vitest";
import type {
  GitCommitChange, GitCommitPage, GitComparison, GitOperations, GitReviewAction,
  GitReviewAnswer, GitReviewInput, GitReviewResult, ReviewDraft, ReviewThread, VisibleView,
} from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { createBranchReviewFiles, type BranchComparison } from "./branchReviewFiles";
import { BranchReviewInputs, createBranchReview, reviewInputCheckout, type ReviewAttempts } from "./branchReviewModel";
import { createBranchReviewNotifications, ReviewNotificationMemory } from "./branchReviewNotifications";
import { targetOf } from "./session";

const choice: BranchComparison = { kind: "branch", left: "base", right: "tip", base: { kind: "commit", oid: "base" } };
const round = { reviewUid: "review", number: 1 };

function file(index: number, path: string): GitCommitChange {
  const side = { path, mode: 0o100644, oid: "blob" };
  return { index, kind: "modified", score: null, before: side, after: side };
}

function draft(i: number): ReviewDraft {
  return {
    message: { reviewUid: round.reviewUid, messageId: "draft-" + i },
    threadId: "thread-" + i, round: 1, version: i + 1, body: "Saved draft " + i,
    anchor: {
      path: i % 2 || i === 16 ? "a.ts" : "b.ts", side: i % 2 ? "before" : "after",
      lines: { start: 5, end: 6 }, quote: "a line", position: { kind: "unavailable" },
    },
  };
}

function answer(result: GitReviewResult, snapshot = "snapshot"): GitReviewAnswer {
  return { ok: true, snapshot, recipients: [], result };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return { promise, resolve };
}

it("reopens the input’s file, keeps another editor intact, and retries exact selected versions across pages", async () => {
  const filesByPage = [file(0, "a.ts"), file(1, "b.ts")];
  const saved = Array.from({ length: 17 }, (_, i) => draft(i));
  const attempts: ReviewAttempts = { drafts: new Map(), locations: new Map() };
  const writes: { path: unknown; action: GitReviewAction }[] = [];
  const editorStorage = new Map<string, GitReviewInput>();
  let editorAccess = true;
  let snapshot = "snapshot";
  const reply = (result: GitReviewResult) => answer(result, snapshot);
  let comparisons = 0;
  let latest: GitComparison | undefined;
  let draftSaves = 0;
  let publishAttempts = 0;
  const git: Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewInputs"> = {
    async range(_scope, _version, _choice, next) {
      const value: GitCommitPage = {
        scope: "scope", version: "version", range: { parent: "base", commit: "tip" }, selection: "selection",
        changes: [filesByPage[next ? 1 : 0]], next: next ? null : "more-files",
      };
      return { ok: true, value };
    },
    async compareCommit(_scope, _version, _selection, index) {
      const side = filesByPage[index].after;
      const version = side && { ...side, content: { kind: "text" as const, text: "example\n" } };
      latest = { scope: "scope", version: "version", before: version, after: version, edits: [] };
      comparisons++;
      return { ok: true, value: latest };
    },
    async reviewInputs(_scope, action) {
      if (!editorAccess) return { ok: false, error: "denied" };
      if (action.kind === "privateInputs") {
        return { ok: true, kind: "privateInputs", items: [...editorStorage.values()], revision: "input-revision" };
      }
      if (action.kind === "rememberInput") editorStorage.set(action.input.id, action.input);
      else editorStorage.delete(action.id);
      return { ok: true, kind: "inputChanged", revision: "input-revision" };
    },
    async review(comparison, _snapshot, action) {
      if (comparison !== latest) return { ok: false, error: "denied" };
      if (action.kind === "list") return reply({ kind: "drafts",
        items: action.before ? saved.slice(16) : saved.slice(0, 16), before: action.before ? null : 10 });
      if (action.kind === "reviews") return reply({ kind: "reviews", items: [], before: null });
      if (action.kind === "edit") {
        writes.push({ path: comparison.after?.path, action });
        const old = saved[0];
        draftSaves++;
        if (draftSaves === 1) return { ok: false, error: "unavailable" };
        editorStorage.delete(action.key.slice("branch-input/".length));
        const revised = { ...old, body: action.body, version: old.version + 1 };
        saved[0] = revised;
        return reply({ kind: "draft", draft: revised });
      }
      if (action.kind === "publish") {
        writes.push({ path: comparison.after?.path, action });
        publishAttempts++;
        if (publishAttempts === 1) return { ok: false, error: "unavailable" };
        return reply({ kind: "publication", publication: { id: "receipt", number: 1, reviewUid: round.reviewUid, round: 1 } });
      }
      if (action.kind === "review") return reply({ kind: "review",
        review: { current: round, number: 1, snapshot: "snapshot" }, assignment: null,
        items: { kind: "threads", rows: [] }, next: null });
      throw new Error("Unexpected review operation");
    },
  };
  const list = createBranchReviewFiles(git, "scope", "version", choice, () => {});
  const inputs = new BranchReviewInputs();
  const model = createBranchReview(list, "comparison", inputs, undefined, attempts, "checkout");
  const stopFiles = list.start();
  const stopReview = model.start();
  try {
    await vi.waitFor(() => expect(list.getSnapshot().complete).toBe(true));
    await model.refresh();
    const [a, b] = list.getSnapshot().files;
    list.retain([b]);
    await vi.waitFor(() => expect(list.getSnapshot().data.has(b.key)).toBe(true));
    const aLine = { file: a.key, side: "before", first: 5, end: 6 } as const;
    const aFirst = model.createInput(aLine);
    assert(aFirst);
    model.change(aFirst, "A1");
    const aInput = model.createInput({ ...aLine, first: 7, end: 8 }, undefined, true);
    assert(aInput);
    expect(aInput).toMatchObject({ id: aFirst.id, body: "A1", location: { first: 5, end: 8, side: "before", file: a.key } });
    const bLocation = model.location(saved[0]);
    assert(bLocation);
    const bEdit = model.createInput(bLocation, saved[0]);
    assert(bEdit);
    model.change(bEdit, "B1");
    const bNote = model.createInput(bLocation);
    assert(bNote);
    model.change(bNote, "B2");
    list.retain([a]);
    await vi.waitFor(() => expect(list.getSnapshot().data.has(a.key)).toBe(true));
    expect(list.getSnapshot().data.has(b.key)).toBe(false);

    await model.save(bEdit);
    expect(model.pendingDraft(bEdit.id)).toBe(true);
    await model.save(bEdit);
    expect(writes[0]).toEqual(writes[1]);
    expect(writes[1]).toMatchObject({ path: "b.ts", action: { kind: "edit", body: "B1", expectedVersion: 1 } });
    expect(inputs.getSnapshot().map(({ body, location }) => ({ body, location }))).toEqual([
      { body: "A1", location: aInput.location }, { body: "B2", location: bNote.location },
    ]);
    expect(comparisons).toBeGreaterThan(2);

    await model.older();
    const selected = new Map([["draft-0", 1], ["draft-16", 17]]);
    const choice = { current: round, snapshot: "snapshot", selected, recipients: new Set<string>() };
    await model.publish(choice);
    expect(writes).toHaveLength(2);
    expect(model.getSnapshot().publication).toBeUndefined();
    await model.refresh();
    selected.set("draft-0", 2);
    await model.publish(choice);
    expect(model.getSnapshot().publication?.action.selected).toEqual([
      { messageId: "draft-0", version: 2 }, { messageId: "draft-16", version: 17 },
    ]);
    // Leaving the view between attempts must retain the exact publication.
    stopReview();
    const reopened = createBranchReview(list, "comparison", inputs, undefined, attempts, "checkout");
    const stopReopened = reopened.start();
    try {
      await reopened.refresh();
      await reopened.publish();
      expect(writes[2]?.action).toEqual(writes[3]?.action);
      expect(reopened.getSnapshot().receiptId).toBe("receipt");
      expect(reopened.getSnapshot().drafts.some(item => item.message.messageId === "draft-1")).toBe(true);
      expect(inputs.getSnapshot()).toHaveLength(2);
    } finally { stopReopened(); }
    const restored = new BranchReviewInputs();
    const afterClose = createBranchReview(list, "comparison", restored, round, { drafts: new Map(), locations: new Map() }, "checkout");
    const stopAfterClose = afterClose.start();
    try {
      await afterClose.refresh();
      expect(restored.getSnapshot().map(({ body, location, restored }) => ({ body, location, restored }))).toEqual([
        { body: "A1", location: aInput.location, restored: true },
        { body: "B2", location: bNote.location, restored: true },
      ]);
      editorAccess = false;
      await afterClose.refresh();
      expect(afterClose.getSnapshot()).toMatchObject({ inputsReadable: false, inputFailure: "denied" });
    } finally { stopAfterClose(); }
    editorAccess = true;
    snapshot = "new-snapshot";
    const updated = createBranchReview(list, "new-comparison", restored, round, { drafts: new Map(), locations: new Map() }, "checkout");
    const stopUpdated = updated.start();
    try {
      await updated.refresh();
      expect(restored.getSnapshot()).toHaveLength(2);
      expect(restored.getSnapshot().some(input => updated.inputHere(input) || updated.canOpen(input))).toBe(false);
    } finally { stopUpdated(); }
  } finally { stopReview(); stopFiles(); }
});

it("stops a paged refresh on close and rejects a continuation that makes no progress", async () => {
  const change = file(0, "a.ts");
  const changes = Array.from({ length: 33 }, (_, i) => draft(i));
  const first = answer({ kind: "drafts", items: changes.slice(0, 16), before: 17 });
  const second = answer({ kind: "drafts", items: changes.slice(16, 32), before: 1 });
  const requested = deferred<void>();
  const delayed = deferred<GitReviewAnswer>();
  const read = vi.fn(async (before?: number) => before ? second : first);
  const git: Pick<GitOperations, "range" | "compareCommit" | "review"> = {
    async range() {
      return { ok: true, value: { scope: "scope", version: "version", range: { parent: "base", commit: "tip" },
        selection: "selection", changes: [change], next: null } };
    },
    async compareCommit() {
      const side = change.after && { ...change.after, content: { kind: "text" as const, text: "example\n" } };
      return { ok: true, value: { scope: "scope", version: "version", before: side, after: side, edits: [] } };
    },
    async review(_comparison, _snapshot, action) {
      if (action.kind === "list") return read(action.before);
      if (action.kind === "reviews") return answer({ kind: "reviews", items: [], before: null });
      throw new Error("Unexpected review operation");
    },
  };
  const files = createBranchReviewFiles(git, "scope", "version", choice, () => {});
  const attempts: ReviewAttempts = { drafts: new Map(), locations: new Map() };
  const model = createBranchReview(files, "comparison", new BranchReviewInputs(), undefined, attempts, "checkout");
  const stopFiles = files.start();
  const stop = model.start();
  try {
    await vi.waitFor(() => expect(files.getSnapshot().complete).toBe(true));
    await model.refresh();
    await model.older();
    expect(model.getSnapshot().drafts).toHaveLength(32);
    expect(model.getSnapshot().older).toBe(1);

    read.mockImplementationOnce(() => { requested.resolve(); return delayed.promise; });
    const interrupted = model.refresh();
    await requested.promise;
    stop();
    expect(model.getSnapshot()).toMatchObject({ drafts: [], loading: false, ready: false });
    expect(model.getSnapshot().older).toBeUndefined();
    expect(model.getSnapshot().snapshot).toBeUndefined();

    const stopAgain = model.start();
    try {
      const resumed = model.refresh();
      delayed.resolve(answer({ kind: "drafts", items: changes.slice(0, 16), before: 17 }, "closed-snapshot"));
      await interrupted;
      await resumed;
      expect(model.getSnapshot()).toMatchObject({ snapshot: "snapshot", older: 17, ready: true });
      expect(model.getSnapshot().drafts).toHaveLength(16);
      expect(read.mock.calls.map(([before]) => before)).toEqual([undefined, 17, undefined, undefined]);

      await model.older();
      read.mockResolvedValueOnce(first).mockResolvedValueOnce({ ok: false, error: "denied" });
      await model.refresh();
      expect(model.getSnapshot()).toMatchObject({ failure: "denied", loading: false, drafts: [], older: undefined });

      await model.refresh();
      await model.older();
      read.mockResolvedValueOnce(first).mockResolvedValueOnce(answer({ kind: "drafts", items: [], before: 16 }));
      await model.refresh();
      expect(model.getSnapshot()).toMatchObject({ failure: "unavailable", loading: false, older: 17 });
      expect(model.getSnapshot().drafts).toHaveLength(16);
      await model.older();
      expect(model.getSnapshot().drafts).toHaveLength(32);
    } finally { stopAgain(); }
  } finally { stop(); stopFiles(); }
});

it("reclaims notification space from a closed checkout while preserving an active retry", async () => {
  const memory = new ReviewNotificationMemory();
  const recipient = { kind: "agent", assignmentUuid: "lead" } as const;
  const summary = { current: round, number: 1, snapshot: "snapshot" };
  const composition = {
    seats: [{ assignmentUuid: "lead", pane: "pane" }], selected: new Set(["lead"]), message: "Private request",
  };
  const retryResult = deferred<void>();
  const live = createBranchReviewNotifications(async action => {
    if (action.kind === "notify") return { ok: true, recipients: [], result: { kind: "notification", id: "batch" } };
    if (action.kind === "notificationDeliveries") {
      return { ok: true, recipients: [], result: { kind: "deliveries", items: [{ recipient, status: "stopped" }] } };
    }
    await retryResult.promise;
    return { ok: false, error: "unavailable" };
  }, "live", memory, () => true, () => true);
  await live.send(summary, composition);
  const inFlight = live.retry(round, recipient);

  const lost = vi.fn(async () => ({ ok: false, error: "unavailable" }) as const);
  for (let index = 0; index < 31; index++) {
    const former = createBranchReviewNotifications(lost, "former-" + index, memory, () => true, () => true);
    await former.send(summary, composition);
  }
  const next = createBranchReviewNotifications(lost, "new", memory, () => true, () => true);
  expect(await next.send(summary, composition)).toBe("attemptLimit");
  expect(lost).toHaveBeenCalledTimes(31);
  const [active, lostAttempt] = next.listStored();
  expect(next.discardStored(active.id, "receipt")).toBe(false);
  expect(live.dismiss(round)).toBe(false);
  expect(next.discardStored(lostAttempt.id, "uncertain")).toBe(true);
  await next.send(summary, composition);
  expect(lost).toHaveBeenCalledTimes(32);

  retryResult.resolve();
  await inFlight;
  expect(live.get(round)).toMatchObject({ receipt: { id: "batch" } });
});

const privateInput: GitReviewInput = {
  id: "input", snapshot: "snapshot", round: null, edit: null, path: "a.ts", body: "Unfinished comment",
  quote: "original selection", placement: { kind: "line", file: JSON.stringify(["a.ts", "a.ts"]),
    side: "before", first: 5, end: 6, origin: 5 },
};

it("keeps stored private drafts readable and discardable when the comparison list fails", async () => {
  const saved = draft(1);
  const current = { ...round, number: 2 };
  const catalog = [{ number: 4, current, snapshot: "snapshot" }];
  const missingBlob = vi.fn<GitOperations["compareCommit"]>().mockResolvedValue({ ok: false, error: "unavailable" });
  const access = vi.fn<GitOperations["reviewAccess"]>(async (_scope, action) => {
    if (action.kind === "reviews") return { ok: true, result: { kind: "reviews", items: catalog, before: null }, recipients: [] };
    if (action.kind === "pastDrafts") return { ok: true, result: { kind: "drafts", items: [saved], before: null }, recipients: [] };
    return { ok: true, result: { kind: "draftDiscarded" }, recipients: [] };
  });
  const files = createBranchReviewFiles({
    range: async () => ({ ok: true, value: {
      scope: "scope", version: "version", range: { parent: "base", commit: "tip" }, selection: "selection",
      changes: [file(0, "missing-blob")], next: null,
    } }),
    compareCommit: missingBlob,
    review: async () => ({ ok: false, error: "unavailable" }),
    reviewInputs: async () => ({ ok: true, kind: "privateInputs", items: [], revision: "1" }),
    reviewAccess: access,
  }, "scope", "version", choice, () => {});
  const model = createBranchReview(files, "comparison", new BranchReviewInputs(), round,
    { drafts: new Map(), locations: new Map() }, "checkout");
  const stopFiles = files.start();
  const stop = model.start();
  try {
    await whenListed(files);
    await model.refresh();
    expect(missingBlob).toHaveBeenCalledWith("scope", "version", "selection", 0, expect.any(AbortSignal));
    expect(model.getSnapshot()).toMatchObject({ catalog, past: [saved] });
    expect(await model.discardDraft(saved)).toBe(true);
    expect(access).toHaveBeenLastCalledWith("scope", { kind: "discardDraft", message: saved.message, expectedVersion: saved.version });
    expect(model.getSnapshot().past).toEqual([]);
  } finally { stop(); stopFiles(); }
});

function whenListed(files: ReturnType<typeof createBranchReviewFiles>) {
  if (files.getSnapshot().complete) return Promise.resolve();
  return new Promise<void>(resolve => {
    const unsubscribe = files.subscribe(() => {
      if (!files.getSnapshot().complete) return;
      unsubscribe();
      resolve();
    });
  });
}

it("keeps a distant file draft editable until its current page confirms the file", async () => {
  const rows = Array.from({ length: 4 }, (_, index) => file(index, `file-${index}.ts`));
  const lastRequested = deferred<void>();
  const lastPage = deferred<void>();
  const writeRequested = deferred<void>();
  const writeResponse = deferred<void>();
  const stored = new Map<string, GitReviewInput>();
  const saved: ReviewDraft[] = [];
  const review = vi.fn<GitOperations["review"]>(async (comparison, snapshot, action) => {
    assert(action.kind === "create");
    expect([comparison.version, comparison.after?.path, snapshot]).toEqual(["slow", "file-3.ts", "snapshot"]);
    const item = { ...draft(0), body: action.body };
    saved.push(item);
    stored.delete(action.key.slice("branch-input/".length));
    writeRequested.resolve();
    await writeResponse.promise;
    return answer({ kind: "draft", draft: item });
  });
  const range = vi.fn<GitOperations["range"]>(async (scope, version, _choice, cursor) => {
    const index = Number(cursor ?? 0);
    if (version === "slow" && index === rows.length - 1) {
      lastRequested.resolve();
      await lastPage.promise;
    }
    return { ok: true, value: { scope, version, range: { parent: "base", commit: "tip" }, selection: version,
      changes: [rows[index]], next: index + 1 === rows.length ? null : String(index + 1) } };
  });
  const files = createBranchReviewFiles({ range,
    async compareCommit(scope, version, _selection, index) {
      const { after } = rows[index];
      assert(after);
      const side = { ...after, content: { kind: "text" as const, text: "line\n" } };
      return { ok: true, value: { scope, version, before: side, after: side, edits: [] } };
    },
    review,
    async reviewBranch(_scope, _version, _selection, _snapshot, action) {
      assert.equal(action.kind, "list");
      return answer({ kind: "drafts", items: [...saved], before: null });
    },
    async reviewAccess() { return { ok: true, recipients: [], result: { kind: "reviews", items: [], before: null } }; },
    async reviewInputs(_scope, action) {
      if (action.kind === "privateInputs") return { ok: true, kind: "privateInputs", items: [...stored.values()], revision: "1" };
      assert.equal(action.kind, "rememberInput");
      stored.set(action.input.id, action.input);
      return { ok: true, kind: "inputChanged", revision: "2" };
    },
  }, "scope", "initial", choice, () => {});
  const inputs = new BranchReviewInputs();
  const attempts: ReviewAttempts = { drafts: new Map(), locations: new Map() };
  const model = createBranchReview(files, "comparison", inputs, round, attempts, "checkout");
  const stop = model.start();
  const stopFiles = files.start();
  try {
    await whenListed(files);
    await model.refresh();
    const inventory = files.getSnapshot().files;
    const selected = inventory[3];
    const input = model.createInput({ file: selected.key, first: 0, end: 1, side: "after" });
    assert(input);
    model.change(input, "initial text");

    const refresh = model.refresh(files.readVersion("slow"));
    await lastRequested.promise;
    await refresh;
    expect(model.canWrite()).toBe(true);
    expect(model.canSave(input)).toBe(false);
    expect(model.save(input)).toBeUndefined();
    expect(model.pendingDraft(input.id)).toBe(false);
    expect(review).not.toHaveBeenCalled();
    model.change(input, "edited while waiting");
    expect(input.body).toBe("edited while waiting");
    expect(files.getSnapshot().files).toBe(inventory);

    const confirmed = new Promise<void>(resolve => {
      const unsubscribe = files.subscribeFile(selected.key, () => {
        if (!model.canSave(input)) return;
        unsubscribe();
        resolve();
      });
    });
    lastPage.resolve();
    await confirmed;
    expect(range.mock.calls.filter(([, version]) => version === "slow").map(([, , , cursor]) => cursor))
      .toEqual([undefined, "1", "2", "3"]);
    expect(files.getSnapshot().files).toBe(inventory);

    const write = model.save(input);
    await writeRequested.promise;
    expect(model.pendingDraft(input.id)).toBe(true);
    const next = model.refresh(files.readVersion("next"));
    writeResponse.resolve();
    expect(await write).toBeUndefined();
    await next;
    expect(review).toHaveBeenCalledOnce();
    expect(model.getSnapshot().drafts).toMatchObject([{ body: "edited while waiting" }]);
    expect(inputs.getSnapshot()).toHaveLength(0);
    expect(model.pendingDraft(input.id)).toBe(false);
  } finally {
    stop();
    stopFiles();
  }
});

it.each(["another view", "late Save"] as const)("shows a second-page draft edit from %s after graph refresh", async source => {
  const first = draft(0);
  let edited = { ...draft(1), version: 1 };
  const refreshRequested = deferred<void>();
  const saveRequested = deferred<void>();
  const allowSave = deferred<void>();
  const stored = new Map<string, GitReviewInput>();
  const inputs = new BranchReviewInputs();
  const rows = [file(0, "a.ts"), file(1, "b.ts")];
  const compareCommit = vi.fn<GitOperations["compareCommit"]>(async (scope, version, _, index) => {
    const { after } = rows[index];
    assert(after);
    const side = { ...after, content: { kind: "text" as const, text: "line\n" } };
    return { ok: true, value: { scope, version, before: side, after: side, edits: [] } };
  });
  const review = vi.fn<GitOperations["review"]>(async (_comparison, _snapshot, action) => {
    assert(action.kind === "edit");
    expect(action.message).toEqual(edited.message);
    expect(action.expectedVersion).toBe(1);
    saveRequested.resolve();
    if (source === "late Save") await allowSave.promise;
    edited = { ...edited, body: action.body, version: 2 };
    stored.delete(action.key.slice("branch-input/".length));
    return answer({ kind: "draft", draft: edited });
  });
  const reviewBranch = vi.fn<NonNullable<GitOperations["reviewBranch"]>>(async (_scope, _version, _, __, action) => {
    if (action.kind === "list") return answer({ kind: "drafts", items: [action.before ? edited : first], before: action.before ? null : 1 });
    if (action.kind === "publish") {
      expect(action.selected).toEqual([{ messageId: edited.message.messageId, version: 2 }]);
      return answer({ kind: "publication", publication: { id: "sent", number: 1, reviewUid: round.reviewUid, round: 1 } });
    }
    assert(action.kind === "review");
    return answer({ kind: "review", review: { current: round, number: 1, snapshot: "snapshot" }, assignment: null,
      items: { kind: "threads", rows: [] }, next: null });
  });
  const git = {
    range: vi.fn<GitOperations["range"]>(async (scope, version) => {
      if (version === "refresh") refreshRequested.resolve();
      return { ok: true, value: { scope, version, range: { parent: "base", commit: "tip" }, selection: version, changes: rows, next: null } };
    }),
    compareCommit, review, reviewBranch,
    reviewAccess: vi.fn<NonNullable<GitOperations["reviewAccess"]>>(async () =>
      ({ ok: true, recipients: [], result: { kind: "reviews", items: [], before: null } })),
    reviewInputs: vi.fn<NonNullable<GitOperations["reviewInputs"]>>(async (_scope, action) => {
      if (action.kind === "privateInputs") return { ok: true, kind: "privateInputs", items: [...stored.values()], revision: "1" };
      if (action.kind === "rememberInput") stored.set(action.input.id, action.input);
      else stored.delete(action.id);
      return { ok: true, kind: "inputChanged", revision: "2" };
    }),
  };
  const attempts = { drafts: new Map(), locations: new Map() } satisfies ReviewAttempts;
  async function open(scope: string) {
    const files = createBranchReviewFiles(git, scope, "initial", choice, () => {});
    const model = createBranchReview(files, "comparison", inputs, round, attempts, "checkout");
    const stop = model.start();
    const stopFiles = files.start();
    await whenListed(files);
    await model.refresh();
    await model.older();
    return { files, model, close() { stop(); stopFiles(); } };
  }
  const current = await open("main");
  const other = source === "another view" ? await open("other") : undefined;
  try {
    const location = current.model.location(first);
    assert(location);
    const unsaved = current.model.createInput(location);
    assert(unsaved);
    current.model.change(unsaved, "Unfinished note");
    unsaved.caret = { start: 2, end: 5, direction: "forward" };
    const author = other?.model ?? current.model;
    const original = author.getSnapshot().drafts[1];
    expect(original).toMatchObject({ version: 1, body: "Saved draft 1" });
    const editAt = author.location(original);
    assert(editAt);
    const edit = author.createInput(editAt, original);
    assert(edit);
    author.change(edit, "Version two");
    const save = author.save(edit);
    await saveRequested.promise;
    if (other) expect(await save).toMatchObject({ version: 2 });
    const comparisons = compareCommit.mock.calls.length;
    const refresh = current.model.refresh(current.files.readVersion("refresh"));
    await refreshRequested.promise;
    allowSave.resolve();
    if (!other) expect(await save).toBeUndefined();
    await refresh;
    expect(current.model.getSnapshot().drafts).toEqual([first, edited]);
    expect(edited).toMatchObject({ version: 2, body: "Version two" });
    expect(current.model.pendingDraft(edit.id)).toBe(false);
    expect(inputs.getSnapshot()).toEqual([unsaved]);
    expect(inputs.getSnapshot()[0]).toBe(unsaved);
    expect(unsaved).toMatchObject({ body: "Unfinished note", caret: { start: 2, end: 5 } });
    expect(reviewBranch.mock.calls.filter(([, version]) => version === "refresh").map(([, , , , action]) => action))
      .toEqual([{ kind: "list", before: undefined }, { kind: "list", before: 1 }]);
    expect(compareCommit).toHaveBeenCalledTimes(comparisons);
    const revised = current.model.getSnapshot().drafts[1];
    const revisedAt = current.model.location(revised);
    assert(revisedAt);
    const nextEdit = current.model.createInput(revisedAt, revised);
    assert(nextEdit);
    expect(nextEdit).toMatchObject({ body: "Version two", edit: { version: 2 } });
    expect(await current.model.discard(nextEdit)).toBe(true);
    await current.model.publish({ current: round, snapshot: "snapshot",
      selected: new Map([[revised.message.messageId, revised.version]]), recipients: new Set() });
    expect(reviewBranch.mock.calls.some(([, , , , action]) => action.kind === "publish")).toBe(true);
  } finally {
    allowSave.resolve();
    other?.close();
    current.close();
  }
});

it("refreshes permissions throughout the loaded discussion list and drops it on denied private input access", async () => {
  const current = { ...round, number: 2 };
  const summary = { current, number: 1, snapshot: "snapshot" };
  let ready = false;
  let extraReply = false;
  let olderDiscarded = false;
  const thread = (i: number): ReviewThread => ({
    root: { author: { kind: "user" }, revision: draft(i) },
    status: ready ? "ready" : "open", version: ready ? 2 : 1, canMarkReady: false, canDecide: ready, canResolve: !ready, canReopen: false,
  });
  const oldRequested = deferred<void>();
  const oldAnswer = deferred<GitReviewAnswer>();
  const savedInputs = new Map<string, GitReviewInput>();
  let allowed = true;
  const reviewBranch = vi.fn<NonNullable<GitOperations["reviewBranch"]>>(async (_scope, version, _, _snapshot, action) => {
    if (version === "late") {
      oldRequested.resolve();
      return oldAnswer.promise;
    }
    if (action.kind === "list") return answer({ kind: "drafts", items: [draft(action.before ? 1 : 0)], before: action.before ? null : 1 });
    if (action.kind === "transition") return { ok: false, error: "conflict" };
    assert(action.kind === "review");
    const { page } = action;
    return answer({ kind: "review", review: summary, assignment: null, next: page.after ? null : { ...page, after: 1 },
      items: page.kind === "threads" ? { kind: "threads", rows: [thread(page.after)] } :
        { kind: "replies", rows: [thread(page.after + 2).root, ...(extraReply && page.after === 1 ? [thread(4).root] : [])] } });
  });
  const files = createBranchReviewFiles({
    async range(scope, version) {
      return { ok: true, value: { scope, version, range: { parent: "base", commit: "tip" }, selection: version,
        changes: [], next: null } };
    },
    compareCommit: vi.fn<GitOperations["compareCommit"]>(),
    review: vi.fn<GitOperations["review"]>(),
    reviewBranch,
    async reviewAccess(_scope, action) {
      if (action.kind === "reviews") return { ok: true, recipients: [], result: { kind: "reviews", items: [summary], before: null } };
      assert(action.kind === "pastDrafts");
      const items = action.before ? (olderDiscarded ? [] : [draft(6)]) : [draft(5)];
      return { ok: true, recipients: [], result: { kind: "drafts", items, before: action.before ? null : 1 } };
    },
    async reviewInputs(_scope, action) {
      if (!allowed) return { ok: false, error: "denied" };
      if (action.kind === "privateInputs") {
        return { ok: true, kind: "privateInputs", items: [...savedInputs.values()], revision: "1" };
      }
      assert(action.kind === "rememberInput");
      savedInputs.set(action.input.id, action.input);
      return { ok: true, kind: "inputChanged", revision: "2" };
    },
  }, "scope", "initial", choice, () => {});
  const inputs = new BranchReviewInputs();
  const model = createBranchReview(files, "comparison", inputs, current,
    { drafts: new Map(), locations: new Map() }, "checkout");
  const loaded = (i: number) => present(model.thread("thread-" + i), "thread " + i);
  const stop = model.start();
  const stopFiles = files.start();
  try {
    await whenListed(files);
    await model.refresh();
    await model.older();
    await model.moreThreads();
    await model.morePastDrafts();
    expect(model.getSnapshot().past).toEqual([draft(5), draft(6)]);
    ready = true;
    // The fix was marked ready elsewhere while this window still offered Resolve.
    const listed = model.getSnapshot();
    await model.submit(loaded(1), { kind: "resolve" });
    expect(model.getSnapshot().failure).toBe("conflict");
    expect(loaded(0)).toMatchObject({ status: "open", version: 1 });
    expect(loaded(1)).toMatchObject({ status: "ready", version: 2, canDecide: true, canResolve: false });
    // The stream lays its notes out again when either of these is replaced.
    expect(model.getSnapshot().roots).toBe(listed.roots);
    expect(model.getSnapshot().current).toBe(listed.current);
    olderDiscarded = true;
    await model.refresh(files.readVersion("ready"));
    for (const i of [0, 1]) expect(loaded(i)).toMatchObject({ status: "ready", version: 2, canDecide: true });
    expect(model.getSnapshot().past).toEqual([draft(5)]);
    const beforeOpen = reviewBranch.mock.calls.length;
    await model.openThread(loaded(1));
    expect(model.getSnapshot().openThread?.thread).toMatchObject({ status: "ready", version: 2, canDecide: true });
    expect(reviewBranch.mock.calls.slice(beforeOpen).map(([, , , , action]) => action)).toEqual([
      { kind: "review", reviewUid: round.reviewUid, page: { kind: "threads", after: 1 } },
      { kind: "review", reviewUid: round.reviewUid, page: { kind: "replies", threadId: "thread-1", after: 0 } },
    ]);
    await model.moreReplies();
    expect(model.getSnapshot().openThread?.replies).toHaveLength(2);
    const reply = model.replyInput(loaded(1));
    assert(reply);
    model.change(reply, "An unsent reply");

    extraReply = true;
    await model.refresh(files.readVersion("refresh"));
    expect(model.getSnapshot().drafts).toHaveLength(2);
    expect(model.getSnapshot().roots).toHaveLength(2);
    expect(model.getSnapshot().openThread?.replies).toHaveLength(3);
    expect(inputs.getSnapshot()[0]).toBe(reply);
    expect(reply.body).toBe("An unsent reply");
    expect(reviewBranch.mock.calls.filter(([, version]) => version === "refresh").map(([, , , , action]) => action)).toEqual([
      { kind: "list", before: undefined }, { kind: "list", before: 1 },
      { kind: "review", reviewUid: round.reviewUid, page: { kind: "threads", after: 0 } },
      { kind: "review", reviewUid: round.reviewUid, page: { kind: "threads", after: 1 } },
      { kind: "review", reviewUid: round.reviewUid, page: { kind: "replies", threadId: "thread-1", after: 1 } },
    ]);

    reviewBranch.mockClear();
    await model.refresh();
    expect(reviewBranch.mock.calls.map(([, , , , action]) => action)).toEqual(expect.arrayContaining([
      { kind: "list", before: 1 }, { kind: "review", reviewUid: round.reviewUid, page: { kind: "replies", threadId: "thread-1", after: 1 } },
    ]));

    const late = model.refresh(files.readVersion("late"));
    await oldRequested.promise;
    allowed = false;
    await model.refresh(files.readVersion("denied"));
    const denied = model.getSnapshot();
    expect(denied).toMatchObject({ catalog: [], drafts: [], roots: [], inputsReadable: false, inputFailure: "denied", ready: false });
    expect(denied.openThread).toBeUndefined();
    oldAnswer.resolve(answer({ kind: "drafts", items: [draft(10)], before: null }));
    await late;
    expect(model.getSnapshot()).toBe(denied);
  } finally {
    stop();
    stopFiles();
  }
});

it("copies saved replies and moves unfinished replies into a round with an empty diff", async () => {
  const current = { ...round, number: 2 };
  const summary = { current, number: 1, snapshot: "empty-snapshot" };
  const root = draft(1);
  const thread: ReviewThread = { root: { author: { kind: "user" }, revision: root }, status: "open", version: 1,
    canMarkReady: false, canDecide: false, canResolve: false, canReopen: false };
  const saved: ReviewDraft = { ...draft(2), isReply: true, threadId: root.threadId, anchor: root.anchor };
  const pending: GitReviewInput = { ...privateInput, round, placement: { kind: "reply", threadId: root.threadId } };
  const reply = (result: GitReviewResult) => answer(result, summary.snapshot);
  const inputs = new BranchReviewInputs();
  const openFile = vi.fn<GitOperations["compareCommit"]>();
  const replies: Extract<GitReviewAction, { kind: "replyDraft" }>[] = [];
  const files = createBranchReviewFiles({
    range: async () => ({ ok: true, value: {
      scope: "scope", version: "version", range: { parent: "base", commit: "tip" }, selection: "empty",
      changes: [], next: null,
    } }),
    compareCommit: openFile,
    review: async () => ({ ok: false, error: "unavailable" }),
    reviewBranch: async (_scope, _version, selection, snapshot, action) => {
      expect(selection).toBe("empty");
      if (action.kind === "list") return reply({ kind: "drafts", items: [], before: null });
      expect(snapshot).toBe(summary.snapshot);
      if (action.kind === "review") return reply({ kind: "review", review: summary, assignment: null,
        items: { kind: "threads", rows: [thread] }, next: null });
      assert(action.kind === "replyDraft");
      replies.push(action);
      return reply({ kind: "draft", draft: { ...saved, message: { ...saved.message, messageId: action.key },
        round: current.number, body: action.body } });
    },
    reviewAccess: async (_scope, action) => ({ ok: true, recipients: [], result: action.kind === "reviews"
      ? { kind: "reviews", items: [summary], before: null }
      : { kind: "drafts", items: [saved], before: null } }),
    reviewInputs: async (_scope, action) => action.kind === "privateInputs"
      ? { ok: true, kind: "privateInputs", items: [pending], revision: "1" }
      : { ok: true, kind: "inputChanged", revision: "2" },
  }, "scope", "version", choice, () => {});
  const model = createBranchReview(files, "comparison", inputs, round, { drafts: new Map(), locations: new Map() }, "checkout");
  const stopFiles = files.start();
  const stop = model.start();
  try {
    await whenListed(files);
    await model.refresh();
    expect(model.getSnapshot()).toMatchObject({ ready: true, snapshot: summary.snapshot, current, roots: [thread.root] });
    const source = { kind: "saved", draft: saved } as const;
    expect(model.canTransfer(source)).toBe(true);
    expect(await model.confirmTransfer(source, current, "copy-reply")).toHaveProperty("draft");
    const [input] = inputs.getSnapshot();
    const moved = await model.confirmTransfer({ kind: "input", input }, current, "move-reply");
    expect(moved).toMatchObject({ input: { id: pending.id, threadId: root.threadId, snapshot: summary.snapshot, round: current } });
    expect(replies).toMatchObject([{ threadId: root.threadId, current, body: saved.body }]);
    if (inputs.getSnapshot()[0]?.storage !== "stored") {
      await new Promise<void>(resolve => {
        const unsubscribe = inputs.subscribe(() => {
          if (inputs.getSnapshot()[0]?.storage !== "stored") return;
          unsubscribe();
          resolve();
        });
      });
    }
    expect(await model.save(inputs.getSnapshot()[0])).toBeDefined();
    expect(replies).toMatchObject([{ threadId: root.threadId }, { threadId: root.threadId, current, body: pending.body }]);
    expect(openFile).not.toHaveBeenCalled();
  } finally { stop(); stopFiles(); }
});

async function openRecovery(
  inputs: BranchReviewInputs, comparison: string, checkout: string, snapshot: string, reviewInputs: GitOperations["reviewInputs"],
) {
  const git: Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewInputs"> = {
    reviewInputs,
    async range() {
      return { ok: true, value: { scope: comparison, version: "version", range: { parent: "base", commit: "tip" },
        selection: "selection", changes: [file(0, "a.ts")], next: null } };
    },
    async compareCommit() {
      const side = { path: "a.ts", mode: 0o100644, oid: "blob", content: { kind: "text" as const, text: "example\n" } };
      return { ok: true, value: { scope: comparison, version: "version", before: side, after: side, edits: [] } };
    },
    async review(_comparison, _snapshot, action) {
      if (action.kind === "list") return answer({ kind: "drafts", items: [], before: null }, snapshot);
      if (action.kind === "reviews") return answer({ kind: "reviews", items: [], before: null }, snapshot);
      throw new Error("Unexpected review operation");
    },
  };
  const files = createBranchReviewFiles(git, comparison, "version", choice, () => {});
  const model = createBranchReview(files, comparison, inputs, undefined, { drafts: new Map(), locations: new Map() }, checkout);
  const stopFiles = files.start();
  const stopModel = model.start();
  const close = () => { stopModel(); stopFiles(); };
  try {
    await vi.waitFor(() => expect(files.getSnapshot().complete).toBe(true));
    await model.refresh();
    return { model, close };
  } catch (error) {
    close();
    throw error;
  }
}

it.each([true, false])("reconciles a revoked Discard response (committed %s) without writing the text again", async committed => {
  const inputs = new BranchReviewInputs();
  let stored: GitReviewInput | undefined = privateInput;
  let firstDiscard = true;
  const reviewInputs = vi.fn<NonNullable<GitOperations["reviewInputs"]>>(async (_scope, action) => {
    if (action.kind === "privateInputs") {
      return { ok: true, kind: "privateInputs", items: stored ? [stored] : [], revision: "revision" };
    }
    if (action.kind === "rememberInput") stored = action.input;
    else if (firstDiscard) {
      firstDiscard = false;
      if (committed) stored = undefined;
      return { ok: false, error: "denied" };
    } else stored = undefined;
    return { ok: true, kind: "inputChanged", revision: "next" };
  });
  const { model, close } = await openRecovery(inputs, "comparison", "checkout", "snapshot", reviewInputs);
  try {
    const [editor] = inputs.getSnapshot();
    assert(editor);
    expect(await model.discard(editor)).toBe(false);
    expect(model.getSnapshot().inputsReadable).toBe(false);
    await model.refresh();
    expect(inputs.getSnapshot().map(item => item.id)).toEqual(committed ? [] : [editor.id]);
    model.change(editor, "A late change");
    expect(model.save(editor)).toBeUndefined();
    await model.retryInput(editor);
    expect(stored).toBeUndefined();
    expect(inputs.getSnapshot()).toHaveLength(0);
    const mutations = reviewInputs.mock.calls.map(([, action]) => action.kind).filter(kind => kind !== "privateInputs");
    expect(mutations).toEqual(committed ? ["discardInput"] : ["discardInput", "discardInput"]);
  } finally { close(); }
});

it("keeps recovery visible across team views of one checkout and never attaches it to a new snapshot", async () => {
  const panel: VisibleView = {
    place: "panel", interactive: true, selectedPaneId: null,
    workspace: { id: "workspace", instance: "instance", cwd: "/repo", name: "Reviews", panes: [], teams: [
      { id: "first", name: "First", cwd: "/repo" },
      { id: "second", name: "Second", cwd: "/repo" },
      { id: "other", name: "Other", cwd: "/other" },
    ] },
  };
  const first = targetOf(panel, "first");
  const second = targetOf(panel, "second");
  const other = targetOf(panel, "other");
  assert(first && second && other && first !== second);
  const checkout = (target: string) => reviewInputCheckout(panel.workspace.id, target === other ? "other" : "shared", target);
  const inputs = new BranchReviewInputs();
  let allowed = true;
  const privateInputs: GitOperations["reviewInputs"] = async (scope, action) => {
    assert.equal(action.kind, "privateInputs");
    if (!allowed) return { ok: false, error: "denied" };
    return { ok: true, kind: "privateInputs", items: scope === other ? [] : [privateInput], revision: "revision" };
  };

  const original = await openRecovery(inputs, first, checkout(first), "snapshot", privateInputs);
  const [recovered] = inputs.getSnapshot().filter(input => input.checkout === checkout(first));
  try {
    assert(recovered);
    expect(original.model.canOpen(recovered)).toBe(true);
  } finally { original.close(); }

  const latest = await openRecovery(inputs, second, checkout(second), "new-snapshot", privateInputs);
  try {
    expect(latest.model.getSnapshot().inputsReadable).toBe(true);
    const visible = inputs.getSnapshot().filter(input => input.checkout === checkout(second));
    expect(visible).toHaveLength(1);
    const [editor] = visible;
    expect(editor).toMatchObject({ id: privateInput.id, body: privateInput.body, quote: privateInput.quote, snapshot: "snapshot" });
    expect(latest.model.canOpen(editor)).toBe(false);
    expect(latest.model.inputHere(editor)).toBe(false);
    allowed = false;
    await latest.model.refresh();
    expect(latest.model.getSnapshot()).toMatchObject({ inputsReadable: false, inputFailure: "denied" });
    allowed = true;
    await latest.model.refresh();
    expect(latest.model.getSnapshot().inputsReadable).toBe(true);
  } finally { latest.close(); }

  const separate = await openRecovery(inputs, other, checkout(other), "snapshot", privateInputs);
  try {
    expect(separate.model.getSnapshot().inputsReadable).toBe(true);
    expect(inputs.getSnapshot().filter(input => input.checkout === checkout(other))).toHaveLength(0);
    expect(separate.model.canOpen(recovered)).toBe(false);
    expect(separate.model.inputHere(recovered)).toBe(false);
    expect(await separate.model.discard(recovered)).toBe(false);
  } finally { separate.close(); }

  const returned = await openRecovery(inputs, first, checkout(first), "snapshot", privateInputs);
  try {
    expect(inputs.getSnapshot().filter(input => returned.model.canOpen(input))).toEqual([recovered]);
  } finally { returned.close(); }
});
