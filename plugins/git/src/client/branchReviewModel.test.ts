import assert from "node:assert/strict";
import { expect, it, vi } from "vitest";
import type {
  GitCommitChange, GitCommitPage, GitComparison, GitOperations, GitReviewAction,
  GitReviewAnswer, GitReviewInput, GitReviewResult, ReviewDraft,
} from "@keepdeck/plugin-api";
import { createBranchReviewFiles, type BranchComparison } from "./branchReviewFiles";
import { BranchReviewInputs, createBranchReview, type ReviewAttempts } from "./branchReviewModel";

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
    expect(model.getSnapshot().selected.size).toBe(0);
    model.toggle(saved[0]);
    model.toggle(saved[16]);
    await model.publish();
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
      expect(model.getSnapshot()).toMatchObject({ failure: "denied", loading: false, older: 17 });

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
