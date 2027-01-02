// @vitest-environment happy-dom
import { act, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import type { GitOperations, GitReference, GitReviewAccessAction, GitReviewAction, GitReviewAnswer, GitReviewInput, GitReviewResult, GitSnapshot, ReviewAssignment, ReviewDraft, ReviewPost, ReviewProvenance, ReviewThread } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { BranchReviewStream } from "./BranchReviewStream";
import { NextReviewRound } from "./NextReviewRound";
import { createBranchReviewFiles } from "./branchReviewFiles";
import { BranchReviewInputs, createBranchReview } from "./branchReviewModel";
import { BranchReview, BranchReviewMemory } from "./BranchReview";
import { createBranchDiscussions } from "./discussionStore";
import { threadKey, type DiscussedThread, type DiscussionsView, type InlineDiscussions, type ThreadReplies } from "./branchReviewThreads";
import type { BranchHistoryState } from "./branchHistory";
import { referenceIndex } from "./navigationModel";

it("evicts old Review view state while keeping input and unresolved operations", () => {
  const memory = new BranchReviewMemory();
  const first = memory.reading("first");
  first.view.filter = "src";
  const input = {
    id: "input", comparison: "first", checkout: "worktree", path: "file.ts", snapshot: "first", body: "unfinished",
    location: { file: "file.ts", side: "after" as const, first: 0, end: 1 }, origin: 0,
  };
  first.inputs.put(input);
  first.attempts.drafts.set(input.id, { kind: "create", side: "after", first: 0, end: 1, body: input.body, key: "create-1" });
  const publication = { snapshot: "first", action: { kind: "publish" as const, key: "publish-1", reviewUid: "review", round: 1,
    selected: [{ messageId: "draft", version: 1 }], recipients: [] } };
  first.attempts.publication = publication;
  for (let index = 0; index < 64; index++) memory.reading(String(index));

  const reopened = memory.reading("first");
  expect(reopened.view.filter).toBe("");
  expect(reopened.inputs.getSnapshot()).toContain(input);
  expect(reopened.attempts.drafts.get(input.id)?.key).toBe("create-1");
  expect(reopened.attempts.publication).toBe(publication);
  expect(memory.reading("different").attempts.publication).toBeUndefined();
  reopened.attempts.publication = undefined;
  expect(first.attempts.publication).toBeUndefined();
});

it("keeps the open comparison and reply while the Git graph changes", async () => {
  const round = { reviewUid: "second-review", number: 1 };
  const summary = { current: round, number: 2, snapshot: "tip" };
  let latest: typeof summary & { provenance: ReviewProvenance | null } = { ...summary, provenance: null };
  const earlier = { ...summary, number: 1, current: { ...round, reviewUid: "first-review" } };
  const seats = [{ assignmentUuid: "seat", pane: "pane-1" }, { assignmentUuid: "peer", pane: "pane-2" }];
  const panes = [
    { id: "pane-1", name: "Artem", agentType: "codex", team: "git", role: "lead" },
    { id: "pane-2", name: "Mira", agentType: "codex", team: "git", role: "reviewer" },
  ];
  const teams = [{ id: "git", name: "Git plugin" }];
  let assignment: ReviewAssignment | null = null;
  const thread: ReviewThread = {
    root: { author: { kind: "user" }, revision: {
      message: { reviewUid: round.reviewUid, messageId: "question" }, threadId: "question", anchor: null,
      version: 1, round: 1, body: "A question about the branch",
    } },
    status: "open", version: 1, canDecide: false, canResolve: false, canMarkReady: false, canReopen: false,
  };
  const replies = ["Earlier reply", "Later reply"].map((body, index) => ({
    ...thread.root,
    revision: { ...thread.root.revision, message: { reviewUid: round.reviewUid, messageId: `reply-${index}` }, body },
  }));
  const files = Array.from({ length: 28 }, (_, index) => {
    const side = { path: `file-${index}.ts`, mode: 0o100644 };
    return { index, kind: "modified" as const, score: null, before: { ...side, oid: "before" }, after: { ...side, oid: "after" } };
  });
  let releaseOld!: (result: Awaited<ReturnType<GitOperations["range"]>>) => void;
  const late = new Promise<Awaited<ReturnType<GitOperations["range"]>>>(resolve => { releaseOld = resolve; });
  let releaseRange!: () => void;
  const pending = new Promise<void>(resolve => { releaseRange = resolve; });
  let live = "tip";
  const git = {
    range: vi.fn<GitOperations["range"]>(async (scope, version, choice) => {
      if (version === "late") return late;
      if (version === "stale") return { ok: false, error: "stale" };
      if (version === "refresh") await pending;
      if (version === "revoked") return { ok: false, error: "revoked" };
      if (choice.kind !== "branch") return { ok: false, error: "stale" };
      return { ok: true, value: { scope, version, range: { parent: choice.left, commit: choice.right },
        selection: `${version}/${choice.right}`, changes: files, next: null } };
    }),
    async compareCommit(scope, version, _, index) {
      const { before, after } = files[index];
      return { ok: true, value: { scope, version,
        before: { ...before, content: { kind: "text", text: "previous line\n" } },
        after: { ...after, content: { kind: "text", text: "changed line\n" } },
        edits: [{ before: 0, after: 0, removed: 1, added: 1 }],
      } };
    },
    async review() { return { ok: false, error: "unavailable" }; },
    async reviewAccess(_scope, action) {
      const ok = { ok: true as const, recipients: seats };
      const open = { open: 1, revision: latest.current.number };
      if (action.kind === "openDiscussions") return { ...ok, result: { kind: "openDiscussions", ...open } };
      if (action.kind === "discussedReviews") return { ...ok, result: { kind: "discussedReviews", ...open, items: [], next: null } };
      if (action.kind === "discussions") return { ...ok, result: { kind: "discussions", ...open, next: null,
        reviews: [{ ...latest, author: { kind: "user" }, assignment, open: 1 }], items: [{ reviewUid: round.reviewUid, threadId: "question", snapshot: "tip", at: 1, author: { kind: "user" }, round: 1,
          status: "open", version: 1, replies: 2, lastReply: 2, span: null, preview: thread.root.revision.body, cut: false }] } };
      if (action.kind === "discussionsAt") return { ...ok, result: { kind: "discussionsAt", reviews: [{ ...latest, author: { kind: "user" }, assignment, open: 1 }],
        items: [{ snapshot: "tip", at: 1, replies: 2, lastReply: 2, thread }] } };
      // It is on the whole review, and has no place among the lines.
      if (action.kind === "discussionPlaces") return { ...ok, result: { kind: "discussionPlaces", ...open, left: [], items: [], next: null } };
      if (action.kind === "review") {
        const first = action.page.kind === "earlierReplies" ? 1 : 2;
        return { ...ok, result: { kind: "review", review: summary, assignment, next: null,
          span: { first, start: first, end: 2 }, items: { kind: "replies", rows: replies.slice(first - 1) } } };
      }
      return { ...ok, result: { kind: "reviews", items: [latest, earlier], before: null } };
    },
    reviewBranch: vi.fn<NonNullable<GitOperations["reviewBranch"]>>(async (_scope, _version, selection, _, action) => {
      if (!selection.endsWith("/" + live)) return { ok: false, error: "conflict" };
      const response = (result: GitReviewResult): GitReviewAnswer => ({ ok: true, snapshot: live, recipients: seats, result });
      if (action.kind === "list") return response({ kind: "drafts", items: [], before: null });
      if (action.kind === "review" && action.reviewUid === round.reviewUid) {
        const { page } = action;
        return response({ kind: "review", review: summary, assignment,
          next: page.kind === "replies" && page.after === 0 ? { ...page, after: 1 } : null,
          items: page.kind === "threads" ? { kind: "threads", rows: [thread] }
            : page.kind === "rounds" ? { kind: "rounds", rows: [] } : { kind: "replies", rows: [replies[page.after]] } });
      }
      if (action.kind === "assign" && action.current.reviewUid === round.reviewUid &&
          action.current.number === round.number && action.expectedEpoch === (assignment?.epoch ?? null)) {
        assignment = { assignmentUuid: action.assignmentUuid, epoch: action.assignmentUuid ? "first-grant" : "removed" };
        return response({ kind: "assignment", assignment });
      }
      return { ok: false, error: "invalid" };
    }),
  } satisfies Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewAccess" | "reviewBranch">;
  const memory = new BranchReviewMemory();
  const invalidate = vi.fn();
  const graph = { referenceGroups: () => referenceIndex().groups, branch: { choose() {}, retry() {} } };
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  installResizeObserver();
  const restore = pinListViewport("kdg-stream-scroll", 300);
  const button = (label: string, scope: ParentNode = host) => present([...scope.querySelectorAll("button")]
    .find(node => node.textContent === label || node.getAttribute("aria-label") === label), label);
  const click = (label: string, scope?: ParentNode) => act(async () => button(label, scope).click());
  const regions = (label: string) => present(host.querySelector<HTMLElement>(`[aria-label="${label}"]`), label);
  function render(version: string, worktree = "clean", refs: GitReference[] = []) {
    const base = { kind: "commit", oid: "base" } as const;
    const target = { base, head: live };
    const branch: BranchHistoryState = { target, label: "Base", choice: base, loading: false,
      summary: { scope: "scope", version, target, headOnly: 1, baseOnly: 0, mergeBase: { kind: "unique", oid: "base" }, shallow: false } };
    const snapshot: GitSnapshot = { scope: "scope", version: worktree, head: { kind: "branch", branch: "topic", oid: live },
      changes: [], submodulesUnchecked: false, repository: { graphVersion: version, upstream: null, ahead: null, behind: null,
        refs, resolved: [], operation: { kind: "none" } } };
    return act(async () => root.render(<BranchReview identity="topic" checkout="checkout" memory={memory} git={git} graph={graph}
      snapshot={snapshot} branch={branch} panes={panes} teams={teams} copy={async () => {}} invalidate={invalidate} back={() => {}} />));
  }
  try {
    await render("initial");
    const diff = regions("Branch changes");
    await act(async () => {
      diff.scrollTop = 850;
      diff.dispatchEvent(new Event("scroll"));
    });
    const scrolled = diff.scrollTop;
    expect(scrolled).toBeGreaterThan(0);
    expect(diff.textContent).toContain("changed line");
    expect(diff.textContent).toContain("+1");
    await click("Continue review #2");
    const setValue = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "textarea setter");
    await click("Discussions · 1");
    await act(async () => present(regions("Published discussions").querySelector<HTMLElement>("[data-listed]"), "listed discussion").click());
    await click("Reply");
    const editor = present(regions("Published discussions").querySelector("textarea"), "reply editor");
    await act(async () => {
      setValue.call(editor, "Type here");
      editor.dispatchEvent(new Event("input", { bubbles: true }));
      editor.focus();
      editor.setSelectionRange(2, 5);
    });
    function expectOpenReply() {
      expect(regions("Branch changes")).toBe(diff);
      expect(diff.scrollTop).toBe(scrolled);
      expect(diff.textContent).toContain("changed line");
      expect(diff.textContent).toContain("+1");
      expect(button("Files · 28")).toBeTruthy();
      expect(regions("Published discussions").textContent).toContain("Later reply");
      expect(regions("Published discussions").querySelector("textarea")).toBe(editor);
      expect(document.activeElement).toBe(editor);
      expect([editor.value, editor.selectionStart, editor.selectionEnd]).toEqual(["Type here", 2, 5]);
    }

    await click("Assign #2");
    const implementer = () => present(document.querySelector<HTMLElement>(".kdg-implementer-panel"), "implementer panel");
    const panelButton = (label: string) => present(
      [...implementer().querySelectorAll("button")].find(node => node.textContent === label || node.getAttribute("aria-label") === label), label);
    expect(implementer().textContent).toContain("Implementer · Review #2");
    expect(panelButton("Assign").disabled).toBe(true);
    await act(async () => present(implementer().querySelector<HTMLInputElement>("input[type=radio]"), "candidate").click());
    expect(assignment).toBeNull();
    await act(async () => panelButton("Assign").click());
    expect(implementer().textContent).toContain("Assigned to lead · Artem · Git plugin");
    expect(button("Implementer #2 · lead · Artem · Git plugin").getAttribute("aria-label")).toContain("Change implementer for Review #2");
    await act(async () => panelButton("Close implementer").click());
    await click("Assign…");
    expect(implementer().textContent).toContain("Assigned to lead · Artem · Git plugin");
    await act(async () => panelButton("Remove").click());
    expect(implementer().textContent).toContain("Implementer removed.");
    expect(button("Assign #2")).toBeTruthy();
    await act(async () => panelButton("Close implementer").click());
    await act(async () => editor.focus());
    expectOpenReply();

    await render("initial", "edited");
    expect(git.range).toHaveBeenCalledOnce();
    expectOpenReply();
    await render("late");
    expectOpenReply();
    await render("stale");
    expectOpenReply();
    expect(button("Post reply").disabled).toBe(true);
    await render("refresh");
    expectOpenReply();
    expect(button("Post reply").disabled).toBe(true);
    await act(async () => releaseRange());
    expectOpenReply();
    expect(button("Post reply").disabled).toBe(false);
    expect(git.reviewBranch).toHaveBeenCalledWith("scope", "refresh", "refresh/tip", null, { kind: "list", before: undefined });
    await act(async () => releaseOld({ ok: false, error: "revoked" }));
    expect(invalidate).not.toHaveBeenCalled();
    expectOpenReply();

    live = "new-tip";
    await render("head");
    expectOpenReply();
    expect(button("Post reply").disabled).toBe(true);
    expect(git.range).toHaveBeenLastCalledWith("scope", "head", { kind: "branch", left: "base", right: "tip",
      base: { kind: "commit", oid: "base" } }, undefined);
    await click("Review latest");
    expect(regions("Branch changes")).not.toBe(diff);
    expect(git.range).toHaveBeenLastCalledWith("scope", "head", { kind: "branch", left: "base", right: "new-tip",
      base: { kind: "commit", oid: "base" } }, undefined);

    // The round went on with the branch while this comparison stayed open.
    const main = (oid: string): GitReference[] => [{ name: "refs/heads/main", oid, commit: oid, symbolic: null, upstream: null }];
    const bytes = (name: string) => [...new TextEncoder().encode(name)];
    live = "third-tip";
    latest = { ...summary, current: { ...round, number: 2 }, snapshot: live, provenance: { kind: "branch", before: "base", after: live,
      base: { oid: "base", reference: bytes("refs/heads/main") }, branch: bytes("topic") } };
    await render("third", "clean", main("moved"));
    await click("Discussions · 1");
    await act(async () => present(regions("Published discussions").querySelector<HTMLElement>("[data-listed]"), "listed discussion").click());
    expect(regions("Published discussions").textContent).toContain("can’t be opened to decide");
    expect(regions("Published discussions").textContent).not.toContain("Open round 2");
    await render("fourth", "clean", main("base"));
    await click("Open round 2 to decide");
    await click("Back to previous comparison");
    expect(git.range).toHaveBeenLastCalledWith("scope", "fourth", { kind: "branch", left: "base", right: "new-tip",
      base: { kind: "commit", oid: "base" } }, undefined);
    expect(regions("Published discussions").textContent).toContain("A question about the branch");
    expect(document.body.textContent).not.toContain("Back to previous comparison");
    await click("Open round 2 to decide");
    expect(git.range).toHaveBeenLastCalledWith("scope", "fourth", { kind: "branch", left: "base", right: "third-tip",
      base: { kind: "ref", name: "refs/heads/main", oid: "base" } }, undefined);
    expect(regions("Published discussions").textContent).toContain("A question about the branch");
    // Its quotation is still from where it was started. The round is here now.
    expect(regions("Published discussions").textContent).toContain("Started on another version of the code.");
    expect(regions("Published discussions").textContent).not.toContain("is on another version of the code");
    await render("revoked");
    expect(regions("Branch changes").textContent).not.toContain("changed line");
    expect(button("Files · 0")).toBeTruthy();
    expect(invalidate).toHaveBeenCalledExactlyOnceWith("scope", "revoked");
  } finally {
    act(() => root.unmount());
    host.remove();
    restore();
  }
});

it("notifies after publishing without recipients and preserves an uncertain attempt across review changes", async () => {
  const a = { current: { reviewUid: "a", number: 1 }, number: 1, snapshot: "tip" };
  const b = { current: { reviewUid: "b", number: 1 }, number: 2, snapshot: "tip" };
  const draft: ReviewDraft = {
    message: { reviewUid: a.current.reviewUid, messageId: "draft" }, threadId: "draft",
    version: 1, round: 1, body: "Private until published", anchor: null,
  };
  const oldLead = { kind: "agent", assignmentUuid: "lead-before" } as const;
  const newLead = { kind: "agent", assignmentUuid: "lead-after" } as const;
  const peer = { kind: "agent", assignmentUuid: "peer" } as const;
  let lead: string = oldLead.assignmentUuid;
  const seats = () => [{ assignmentUuid: lead, pane: "lead-pane" }, { assignmentUuid: peer.assignmentUuid, pane: "peer-pane" }];
  const panes = [
    { id: "lead-pane", name: "Artem", agentType: "codex", team: "git", role: "lead" },
    { id: "peer-pane", name: "Mira", agentType: "codex", team: "git", role: "reviewer" },
  ];
  const teams = [{ id: "git", name: "Git plugin" }];
  const attempts: Extract<GitReviewAccessAction, { kind: "notify" }>[] = [];
  const publications: Extract<GitReviewAction, { kind: "publish" }>[] = [];
  const reports: string[] = [];
  const retries: Extract<GitReviewAccessAction, { kind: "retryNotification" }>[] = [];
  const catalog = () => publications.length ? [b, a] : [b];
  let allowRetry = false;
  let finishDeniedRetry!: () => void;
  const deniedRetry = new Promise<void>(resolve => { finishDeniedRetry = resolve; });
  const git: Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewAccess" | "reviewBranch"> = {
    async range() {
      return { ok: true, value: {
        scope: "scope", version: "version", range: { parent: "base", commit: "tip" },
        selection: "selection", changes: [], next: null,
      } };
    },
    async compareCommit() { return { ok: false, error: "unavailable" }; },
    async review() { return { ok: false, error: "unavailable" }; },
    async reviewBranch(_scope, _version, _selection, _snapshot, action) {
      let result: GitReviewResult;
      switch (action.kind) {
        case "list":
          result = { kind: "drafts", items: publications.length ? [] : [draft], before: null };
          break;
        case "publish":
          publications.push(action);
          result = { kind: "publication", publication: { id: "publication-a", reviewUid: "a", number: 1, round: 1 } };
          break;
        case "review":
          result = { kind: "review", review: action.reviewUid === "a" ? a : b, assignment: null,
            items: { kind: "threads", rows: [] }, next: null };
          break;
        default: return { ok: false, error: "invalid" };
      }
      return { ok: true, snapshot: "tip", recipients: seats(), result };
    },
    async reviewAccess(_scope, action) {
      switch (action.kind) {
        case "reviews":
          return { ok: true, recipients: seats(), result: { kind: "reviews", items: catalog(), before: null } };
        case "pastDrafts":
          return { ok: true, recipients: [], result: { kind: "drafts", items: [], before: null } };
        case "notify":
          attempts.push(action);
          if (attempts.length === 1) return { ok: false, error: "unavailable" };
          return { ok: true, recipients: [], result: { kind: "notification", id: action.current.reviewUid } };
        case "notificationDeliveries":
          reports.push(action.notificationId);
          return { ok: true, recipients: [], result: { kind: "deliveries", items: action.notificationId === "a"
            ? [{ recipient: oldLead, status: "stopped" }, { recipient: peer, status: "delivered" }]
            : [{ recipient: newLead, status: "delivered" }] } };
        case "retryNotification":
          retries.push(action);
          if (!allowRetry) {
            await deniedRetry;
            return { ok: false, error: "denied" };
          }
          return { ok: true, recipients: [], result: { kind: "notification", id: action.notificationId,
            delivery: { recipient: action.recipient, status: "pending" } } };
        default: return { ok: false, error: "invalid" };
      }
    },
  };
  const files = createBranchReviewFiles(git, "scope", "version",
    { kind: "branch", left: "base", right: "tip", base: { kind: "commit", oid: "base" } }, () => {});
  const memory = new BranchReviewMemory();
  const { inputs, attempts: draftAttempts, view } = memory.reading("comparison");
  const model = createBranchReview(files, "comparison", inputs, a.current, draftAttempts, "checkout", undefined, memory.notifications);
  const stopFiles = files.start();
  const stopModel = model.start();
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  installResizeObserver();
  const panel = () => present(document.querySelector<HTMLElement>(".kdg-finish-panel"), "notification panel");
  const button = (label: string, scope: ParentNode = host) => present([...scope.querySelectorAll("button")]
    .find(node => node.textContent === label || node.getAttribute("aria-label") === label), label);
  const click = (label: string, scope?: ParentNode) => act(async () => button(label, scope).click());
  const setValue = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "textarea setter");
  const typeMessage = (message: string) => act(async () => {
    const field = present(panel().querySelector("textarea"), "notification message");
    setValue.call(field, message);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const selectLead = async () => {
    await click("Find people", panel());
    await click("lead · Artem · Git plugin", panel());
  };
  try {
    await act(async () => {
      root.render(<BranchReviewStream comparison="comparison" files={files} model={model} inputs={inputs}
        view={view} panes={panes} teams={teams} related={() => true} copy={async () => {}} restart={() => {}} back={() => {}} header={null} />);
      await model.refresh(files.readVersion("version"));
    });
    await click("Finish review · 1");
    await click("Publish 1 comment", panel());
    expect(document.querySelector(".kdg-finish-panel")).toBeNull();
    expect(publications[0]).toMatchObject({ recipients: [], selected: [{ messageId: "draft", version: 1 }] });
    expect(publications[0].notificationMessage).toBeUndefined();
    expect(button("Finish review · 0")).toBeTruthy();

    await click("Notify people");
    await typeMessage("Discard this text");
    await click("Cancel", panel());
    await click("Notify people");
    expect(panel().querySelector("textarea")?.value).toBe("");
    await selectLead();
    await click("Find people", panel());
    await click("reviewer · Mira · Git plugin", panel());
    await typeMessage("é".repeat(2049));
    expect(button("Send notification", panel()).disabled).toBe(true);
    const message = "  Please review the café change.\n";
    await typeMessage(message);
    await click("Send notification", panel());
    await click("Close notification", panel());

    await act(async () => { await model.select(b.current); });
    lead = newLead.assignmentUuid;
    await click("Notify people");
    expect(panel().textContent).toContain("Published review #2 · Round 1");
    await selectLead();
    await click("Send notification", panel());
    expect(attempts[1]).toMatchObject({ current: b.current, recipients: [newLead] });
    await click("Close notification", panel());

    await act(async () => { await model.select(a.current); });
    await click("Notify people");
    expect(panel().querySelector("textarea")?.value).toBe(message);
    expect(panel().querySelector("textarea")?.readOnly).toBe(true);
    await click("Retry notification", panel());
    expect(attempts[0]).toMatchObject({ current: a.current, recipients: [oldLead, peer], notificationMessage: message });
    expect(attempts[2]).toEqual(attempts[0]);
    expect(panel().textContent).toContain("reviewer · Mira · Git plugin · Delivered to inbox");
    const retry = "Retry delivery to Agent · lead-bef";
    expect(panel().querySelectorAll('[aria-label^="Retry delivery to"]')).toHaveLength(1);
    await click(retry, panel());
    expect(button("Done", panel()).disabled).toBe(true);
    await click("Done", panel());
    expect(panel().textContent).toContain("Retrying…");
    await act(async () => finishDeniedRetry());
    expect(button("Done", panel()).disabled).toBe(false);
    expect(panel().querySelector('[role="alert"]')).toBeTruthy();
    allowRetry = true;
    await click(retry, panel());
    expect(retries).toEqual([
      { kind: "retryNotification", notificationId: "a", recipient: oldLead },
      { kind: "retryNotification", notificationId: "a", recipient: oldLead },
    ]);
    expect(panel().textContent).toContain("Agent · lead-bef · Pending");
    expect(reports).toEqual(["b", "a"]);
    await click("Done", panel());
    expect(publications).toHaveLength(1);
  } finally {
    await act(async () => root.unmount());
    stopModel();
    stopFiles();
    host.remove();
  }
});

it("keeps historical branch discussions and replies accessible after confirming the next round", async () => {
  const first = { reviewUid: "review", number: 1 };
  const second = { ...first, number: 2 };
  const openAnchor = {
    path: "current.ts", side: "after", lines: { start: 0, end: 1 }, quote: "moved selection",
    position: { kind: "moved", lines: { start: 1, end: 2 } },
  } as const;
  const closedAnchor = { ...openAnchor, path: "removed.ts", quote: "removed selection", position: { kind: "missing" } } as const;
  const makeThread = (id: string, anchor: ReviewDraft["anchor"], status: ReviewThread["status"]): ReviewThread => ({
    root: { author: { kind: "user" }, revision: {
      message: { reviewUid: first.reviewUid, messageId: id }, threadId: id, round: 1, version: 1, body: id, anchor,
    } },
    status, version: 1, canMarkReady: false, canDecide: false, canResolve: false, canReopen: status === "closed",
  });
  const discussion = makeThread("Check this calculation", openAnchor, "open");
  let closed = makeThread("Remove the old helper", closedAnchor, "closed");
  let summary = { current: first, number: 12, snapshot: "first" };
  let saved: ReviewDraft | undefined;
  let published: ReviewDraft | undefined;
  let publications = 0;
  const deliveryMessage = "  Please review the revised café note.\n";
  let holdDiscussions = false;
  let releaseDiscussions!: () => void;
  const delayedDiscussions = new Promise<void>(resolve => { releaseDiscussions = resolve; });
  const lead = { kind: "agent", assignmentUuid: "lead-seat" } as const;
  const seats = [{ assignmentUuid: lead.assignmentUuid, pane: "lead-pane" }, { assignmentUuid: "other-seat", pane: "other-pane" }];
  const panes = [
    { id: "lead-pane", name: "Artem", agentType: "codex", team: "git", role: "lead" },
    { id: "other-pane", name: "Reviewer", agentType: "codex", team: "other", role: "lead" },
  ];
  const teams = [{ id: "git", name: "Git plugin" }, { id: "other", name: "Other team" }];
  let original: ReviewDraft | undefined = {
    ...closed.root.revision, anchor: closedAnchor, body: "Old private note",
    message: { reviewUid: first.reviewUid, messageId: "old-private" }, threadId: "old-private",
  };
  let copied: ReviewDraft | undefined;
  const creates: Extract<GitReviewAction, { kind: "create" }>[] = [];
  const discards: number[] = [];
  const originalInput: GitReviewInput = {
    id: "1c559c0f-021c-43d0-aaf0-f24e66573bde", body: "From the earlier round", path: "current.ts",
    quote: "moved selection", snapshot: "first", round: first,
    placement: { kind: "reply", threadId: discussion.root.revision.threadId }, edit: null,
  };
  const editorStorage = new Map([[originalInput.id, originalInput]]);
  const file = { path: "current.ts", mode: 0o100644, oid: "blob" };
  const before = { ...file, path: "previous.ts" };
  const response = (result: GitReviewResult): GitReviewAnswer => ({ ok: true, snapshot: "second", result, recipients: seats });
  const git: Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewAccess" | "reviewInputs" | "reviewBranch"> = {
    async range() {
      return { ok: true, value: {
        scope: "scope", version: "version", range: { parent: "base", commit: "tip" }, selection: "selection",
        changes: [{ index: 0, kind: "renamed", score: 70, before, after: file }], next: null,
      } };
    },
    async compareCommit() {
      return { ok: true, value: {
        scope: "scope", version: "version",
        before: { ...before, content: { kind: "text", text: "moved selection\n" } },
        after: { ...file, content: { kind: "text", text: `new code\nnew code\n${"x".repeat(16 * 1024 - 1)}\nmoved selection\n` } },
        edits: [{ before: 0, after: 0, removed: 0, added: 3 }],
      } };
    },
    async reviewAccess(_scope, action) {
      if (action.kind === "reviews") return { ok: true, result: { kind: "reviews", items: [summary], before: null }, recipients: [] };
      if (action.kind === "pastDrafts" && action.reviewUid === first.reviewUid) {
        return { ok: true, result: { kind: "drafts", items: original ? [original] : [], before: null }, recipients: [] };
      }
      if (action.kind === "discardDraft" && original && action.message.messageId === original.message.messageId &&
          action.expectedVersion === original.version) {
        discards.push(action.expectedVersion);
        original = undefined;
        return { ok: true, result: { kind: "draftDiscarded" }, recipients: [] };
      }
      return { ok: false, error: "conflict" };
    },
    async reviewInputs(_scope, action) {
      if (action.kind === "privateInputs") {
        return { ok: true, kind: "privateInputs", items: [...editorStorage.values()], revision: "input-revision" };
      }
      if (action.kind === "rememberInput") editorStorage.set(action.input.id, action.input);
      else editorStorage.delete(action.id);
      return { ok: true, kind: "inputChanged", revision: "input-revision" };
    },
    review: (_file, snapshot, action) => review(snapshot, action),
    reviewBranch: (_scope, _version, _selection, snapshot, action) => review(snapshot, action),
  };
  async function review(snapshot: string | null, action: GitReviewAction): Promise<GitReviewAnswer> {
    if (action.kind === "list") return response({ kind: "drafts", items: [saved, copied].filter(item => item !== undefined), before: null });
    if (action.kind === "reviews") return response({ kind: "reviews", items: [summary], before: null });
    if (action.kind === "previewRound") {
      const proposed = { kind: "branch", before: "base", after: "tip", branch: null, base: null } as const;
      return response({ kind: "roundPreview", preview: { previous: { ...proposed, after: "prior" }, proposed, change: "continue" } });
    }
    if (action.kind === "confirmRound") {
      summary = { ...summary, current: second, snapshot: "second" };
      return response({ kind: "round", current: second });
    }
    if (action.kind === "review" && action.page.kind === "threads" && holdDiscussions) {
      holdDiscussions = false;
      await delayedDiscussions;
      return { ok: false, error: "unavailable" };
    }
    if (action.kind === "deliveries" && action.publicationId === "batch") {
      return response({ kind: "deliveries", items: [{ recipient: lead, status: "delivered" }] });
    }
    if (action.kind === "review") return response({
      kind: "review", review: summary, assignment: null, next: null,
      items: action.page.kind === "threads" ? { kind: "threads", rows: [discussion, closed] } : {
        kind: "replies",
        rows: published && action.page.kind === "replies" && action.page.threadId === published.threadId
          ? [{ revision: published, author: { kind: "user" } }] : [],
      },
    });
    if (action.kind === "create" && action.review?.number === second.number && snapshot === summary.snapshot) {
      creates.push(action);
      copied = { ...closed.root.revision, message: { reviewUid: first.reviewUid, messageId: "copy" },
        threadId: "copy", round: second.number, body: action.body, anchor: {
          path: file.path, side: action.side, lines: { start: action.first, end: action.end }, quote: "new code\n",
          position: { kind: "exact", lines: { start: action.first, end: action.end } },
        } };
      return response({ kind: "draft", draft: copied });
    }
    if (action.kind === "replyDraft" && snapshot === summary.snapshot && action.current.number === second.number &&
      action.threadId === discussion.root.revision.threadId) {
      editorStorage.delete(action.key.slice("branch-input/".length));
      saved = { ...discussion.root.revision, message: { reviewUid: first.reviewUid, messageId: published ? "next-reply" : "reply" },
        isReply: true, round: second.number, body: action.body };
      return response({ kind: "draft", draft: saved });
    }
    if (action.kind === "publish" && saved && action.round === second.number &&
      action.selected.some(item => item.messageId === saved?.message.messageId && item.version === saved.version)) {
      expect(action.selected).toEqual([{ messageId: saved.message.messageId, version: saved.version }]);
      expect(action.recipients).toEqual([lead]);
      expect(action.notificationMessage).toBe(deliveryMessage);
      publications++;
      holdDiscussions = true;
      published = saved;
      saved = undefined;
      return response({ kind: "publication", publication: { id: "batch", number: 12, reviewUid: second.reviewUid, round: 2 } });
    }
    if (action.kind === "transition" && action.action.kind === "reopen" && action.threadId === closed.root.revision.threadId &&
      action.current.number === second.number && action.expectedVersion === closed.version) {
      closed = { ...closed, status: "open", version: 2, canReopen: false };
      return response({ kind: "decision", decision: {
        current: second, threadId: action.threadId, version: 2, author: { kind: "user" }, action: action.action,
      } });
    }
    return { ok: false, error: "conflict" };
  }
  const files = createBranchReviewFiles(git, "scope", "version",
    { kind: "branch", left: "base", right: "tip", base: { kind: "commit", oid: "base" } }, () => {});
  let inputs = new BranchReviewInputs();
  let model = createBranchReview(files, "comparison", inputs, first, { drafts: new Map(), locations: new Map() }, "checkout");
  const stopFiles = files.start();
  let stopModel = model.start();
  const newView = () => ({ mode: "inline" as const, filter: "", viewed: new Set<string>(), closed: new Set<string>(),
    collapseAll: false, hideViewed: false });
  let view = newView();
  function Stream() {
    const state = useSyncExternalStore(model.subscribe, model.getSnapshot);
    return <BranchReviewStream comparison="comparison" files={files} model={model} inputs={inputs}
      view={view} panes={panes} teams={teams} related={() => true} copy={async () => {}} restart={() => {}} back={() => {}} header={null}
      nextRound={state.current && state.snapshot && <NextReviewRound current={state.current} snapshot={state.snapshot}
        request={(snapshot, action) => files.review(undefined, snapshot, action)} onPresented={current => void model.select(current)}
        onNewReview={() => void model.select()} />} />;
  }
  installResizeObserver();
  const restore = pinListViewport("kdg-stream-scroll", 300);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const region = () => present(host.querySelector<HTMLElement>('[aria-label="Published discussions"]'), "discussions");
  function click(label: string, scope: HTMLElement = host) {
    return act(async () => present([...scope.querySelectorAll("button")].find(button => button.textContent === label), label).click());
  }
  function open(status: string) {
    const row = [...region().querySelectorAll("article")].find(item => item.textContent?.includes(status));
    return click("Open discussion", present(row, status));
  }
  try {
    await act(async () => { root.render(<Stream />); });
    await act(async () => { await model.refresh(); });
    await click("Compare for next round");
    await click("Present as next round");
    expect(model.getSnapshot().current).toEqual(second);
    const diff = present(host.querySelector('[aria-label="Branch changes"]'), "branch changes");
    expect(diff.textContent).not.toContain("Check this calculation");
    const sidebar = present(host.querySelector<HTMLElement>('[aria-label="Review navigation"]'), "review navigation");
    await click("Drafts · 2", sidebar);
    const past = present(sidebar.querySelector<HTMLElement>('[aria-label="Saved drafts from earlier rounds"]'), "earlier drafts");
    expect(past.textContent).toContain("Old private note");
    expect(past.querySelector("pre")?.textContent).toBe("removed selection");
    await click("Choose destination", past);
    const fileKey = files.getSnapshot().files[0].key;
    expect(model.transferDestination({ file: fileKey, side: "after", first: 2, end: 3 })?.quote.length).toBe(16 * 1024);
    expect(model.transferDestination({ file: fileKey, side: "after", first: 2, end: 4 })).toBeUndefined();
    const preview = present(host.querySelector<HTMLElement>('[aria-label="Transfer to the current round"]'), "transfer preview");
    await act(async () => present(host.querySelector<HTMLButtonElement>('[aria-label="Comment on after line 2"]'), "duplicate line").click());
    expect([...preview.querySelectorAll("pre")].map(node => node.textContent)).toEqual(["removed selection", "new code\n"]);
    expect(preview.textContent).toContain("Destination · Round 2 · current.ts");
    expect(creates).toHaveLength(0);
    await click("Copy to current round", preview);
    expect(creates).toMatchObject([{ first: 1, end: 2, side: "after", body: "Old private note", review: second }]);
    expect(original?.body).toBe("Old private note");
    await click("Discard saved draft", past);
    await click("Cancel", past);
    expect(discards).toHaveLength(0);
    await click("Discard saved draft", past);
    await click("Confirm discard", past);
    expect(discards).toEqual([1]);
    expect(model.getSnapshot().past).toEqual([]);
    const oldInput = present([...sidebar.querySelectorAll<HTMLElement>("details")]
      .find(node => node.textContent?.includes("From the earlier round")), "previous input");
    await act(async () => present(oldInput.querySelector("summary"), "previous inputs").click());
    await click("Choose destination", oldInput);
    const replyTransfer = present(host.querySelector<HTMLElement>('[aria-label="Transfer to the current round"]'), "reply transfer");
    expect(replyTransfer.textContent).toContain("Same discussion · Open");
    expect(replyTransfer.textContent).toContain("Check this calculation");
    await click("Move unsaved input", replyTransfer);
    expect(editorStorage.get(originalInput.id)).toMatchObject({ round: second, snapshot: "second", placement: originalInput.placement });
    expect(saved).toBeUndefined();
    await click("Files · 1", sidebar);
    await click("Back to changes");
    await click("Discussions");
    await open("Round 1 · Closed");
    expect(region().querySelector("pre")?.textContent).toBe("removed selection");
    await click("Reopen", region());
    expect(region().textContent).toContain("Round 1 · Open");
    await click("All discussions");
    await open("Check this calculation");
    expect(region().querySelector("pre")?.textContent).toBe("moved selection");
    const input = present(region().querySelector("textarea"), "reply editor");
    expect(input.value).toBe("From the earlier round");
    const setValue = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "textarea setter");
    await act(async () => {
      setValue.call(input, "Fixed in this round");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(editorStorage.size).toBe(1);
    await act(async () => { root.render(null); stopModel(); });
    inputs = new BranchReviewInputs();
    model = createBranchReview(files, "comparison", inputs, undefined, { drafts: new Map(), locations: new Map() }, "checkout");
    stopModel = model.start();
    view = newView();
    await act(async () => { root.render(<Stream />); });
    await act(async () => { await model.refresh(); });
    await click("Split");
    const recoveredSidebar = present(host.querySelector<HTMLElement>('[aria-label="Review navigation"]'), "review navigation");
    await click("Drafts · 2", recoveredSidebar);
    await click("current.ts · Reply", recoveredSidebar);
    const recovered = present(region().querySelector("textarea"), "recovered reply editor");
    expect(recovered.value).toBe("Fixed in this round");
    await click("Inline");
    expect(region().querySelector("textarea")?.value).toBe("Fixed in this round");
    await click("Finish review · 1");
    const earlierFinish = present(document.querySelector<HTMLElement>(".kdg-finish-panel"), "one saved draft");
    expect(earlierFinish.querySelector('input[type="checkbox"]')).toBeNull();
    await click("Cancel", earlierFinish);
    await click("Save draft", region());
    expect(region().textContent).toContain("Fixed in this round");
    expect(editorStorage.size).toBe(0);
    expect(host.querySelector('[aria-label="Branch changes"]')?.textContent).not.toContain("Fixed in this round");
    await click("Finish review · 2");
    const finish = present(document.querySelector<HTMLElement>(".kdg-finish-panel"), "finish review");
    function checkbox(body: string) {
      const row = present([...document.querySelectorAll<HTMLElement>(".kdg-finish-comment")]
        .find(item => item.textContent?.includes(body)), body);
      return present(row.querySelector<HTMLInputElement>('input[type="checkbox"]'), "draft selection");
    }
    expect(checkbox("Fixed in this round").checked).toBe(true);
    await act(async () => checkbox("Old private note").click());

    // A different view can save a revision while this confirmation is open.
    const originalReply = present(saved, "saved reply");
    saved = { ...originalReply, body: "Revised in another view", version: originalReply.version + 1 };
    await act(async () => { await model.refresh(); });
    expect(checkbox("Revised in another view").checked).toBe(false);
    expect(checkbox("Old private note").checked).toBe(false);
    await click("Cancel", finish);
    await click("Finish review · 2");
    const reopenedFinish = present(document.querySelector<HTMLElement>(".kdg-finish-panel"), "reopened finish review");
    expect(checkbox("Revised in another view").checked).toBe(true);
    expect(checkbox("Old private note").checked).toBe(false);
    await click("Find people", reopenedFinish);
    const search = present(reopenedFinish.querySelector<HTMLInputElement>('input[type="search"]'), "recipient search");
    const setSearch = present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set, "input setter");
    await act(async () => {
      setSearch.call(search, "git plugin");
      search.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(reopenedFinish.textContent).not.toContain("Other team");
    await click("lead · Artem · Git plugin", reopenedFinish);
    const noticeText = present(reopenedFinish.querySelector("textarea"), "publish notification message");
    expect(noticeText.value).toBe("");
    await act(async () => {
      setValue.call(noticeText, deliveryMessage);
      noticeText.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(publications).toBe(0);
    await click("Publish & notify", reopenedFinish);
    expect(model.getSnapshot()).toMatchObject({ receiptId: "batch", loading: false, discussionUpdate: "checking" });
    expect(model.getSnapshot().drafts.map(item => item.message.messageId)).toEqual(["copy"]);
    expect(host.textContent).toContain("Delivered to inbox · 1 of 1");
    expect(region().textContent).not.toContain("Private reply draft");
    expect(region().textContent).toContain("Check this calculation");

    await click("Finish review · 1");
    const single = present(document.querySelector<HTMLElement>(".kdg-finish-panel"), "single draft review");
    expect(single.querySelector('input[type="checkbox"]')).toBeNull();
    expect(single.textContent).toContain("Old private note");
    await click("Cancel", single);
    await click("Reply", region());
    const next = present(region().querySelector("textarea"), "new reply editor");
    await act(async () => {
      setValue.call(next, "A new private reply");
      next.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Save draft", region());
    expect(model.getSnapshot()).toMatchObject({ receiptId: "batch", discussionUpdate: "checking" });
    expect(model.getSnapshot().drafts.some(draft => draft.body === "A new private reply")).toBe(true);
    await act(async () => { releaseDiscussions(); });
    expect(model.getSnapshot()).toMatchObject({ receiptId: "batch", discussionUpdate: "unavailable" });
    expect(model.canWrite()).toBe(true);
    await click("Refresh discussions");
    expect(region().textContent).toContain("A new private reply");
    expect(region().textContent).toContain("Revised in another view");
    expect(publications).toBe(1);
  } finally {
    releaseDiscussions();
    act(() => root.unmount());
    host.remove();
    restore();
    stopModel();
    stopFiles();
  }
});

// At the list's end nothing scrolls a file further up, so one the list does
// not ask for there would read "Reading file…" for good.
it("reads every file in view, however many short ones fit", async () => {
  const files = Array.from({ length: 40 }, (_, index) => {
    const side = { path: `image-${index}.png`, mode: 0o100644 };
    return { index, kind: "modified" as const, score: null, before: { ...side, oid: "before" }, after: { ...side, oid: "after" } };
  });
  const asked = new Set<number>();
  const git = {
    async range(scope, version, choice) {
      if (choice.kind !== "branch") return { ok: false, error: "stale" };
      return { ok: true, value: { scope, version, range: { parent: choice.left, commit: choice.right },
        selection: "selection", changes: files, next: null } };
    },
    async compareCommit(scope, version, _, index) {
      asked.add(index);
      const { before, after } = files[index];
      return { ok: true, value: { scope, version, before: { ...before, content: { kind: "binary", size: 1 } },
        after: { ...after, content: { kind: "binary", size: 2 } }, edits: null } };
    },
    async review() { return { ok: false, error: "unavailable" }; },
  } satisfies Pick<GitOperations, "range" | "compareCommit" | "review">;
  const source = createBranchReviewFiles(git, "scope", "version",
    { kind: "branch", left: "base", right: "tip", base: { kind: "commit", oid: "base" } }, () => {});
  const inputs = new BranchReviewInputs();
  const model = createBranchReview(source, "comparison", inputs, undefined, { drafts: new Map(), locations: new Map() }, "checkout");
  const view = { filter: "", hideViewed: false, mode: "inline" as const, viewed: new Set<string>(),
    closed: new Set<string>(), collapseAll: false };
  installResizeObserver();
  // A header and an info row of 28px each: seventeen files show in 900px.
  const restore = pinListViewport("kdg-stream-scroll", 900, 800, 28);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const stopFiles = source.start();
  try {
    await act(async () => {
      root.render(<BranchReviewStream comparison="comparison" files={source} model={model} inputs={inputs} view={view}
        panes={[]} related={() => true} copy={async () => {}} restart={() => {}} back={() => {}} header={null} />);
    });
    await vi.waitFor(() => expect(asked).toContain(16));
    expect([...asked].filter(index => index < 17)).toHaveLength(17);
    // Still only what the view shows, not the whole list.
    expect(asked.size).toBeLessThan(24);
  } finally {
    act(() => root.unmount());
    host.remove();
    restore();
    stopFiles();
  }
});

it("opens a draft from folded context and keeps the unsent edit focused across layouts", async () => {
  const round = { reviewUid: "review", number: 1 };
  const path = "source.txt";
  const before = { path, mode: 0o100644, oid: "before" };
  const after = { ...before, oid: "after" };
  const source = Array.from({ length: 240 }, (_, line) => `source line ${line + 1}\n`);
  const changed = [45, 178];
  const lines = { start: 108, end: 111 };
  const draft: ReviewDraft = {
    message: { reviewUid: round.reviewUid, messageId: "draft" }, threadId: "draft",
    round: round.number, version: 1, body: "Saved draft",
    anchor: { path, side: "after", lines, position: { kind: "exact", lines }, quote: source.slice(lines.start, lines.end).join("") },
  };
  const git: Pick<GitOperations, "range" | "compareCommit" | "review"> = {
    async range() {
      return { ok: true, value: { scope: "scope", version: "version", range: { parent: "base", commit: "tip" },
        selection: "selection", next: null, changes: [{ index: 0, kind: "modified", score: null, before, after }] } };
    },
    async compareCommit() {
      return { ok: true, value: {
        scope: "scope", version: "version",
        before: { ...before, content: { kind: "text", text: source.join("") } },
        after: { ...after, content: { kind: "text", text: source.map((text, line) => changed.includes(line) ? "updated\n" : text).join("") } },
        edits: changed.map(line => ({ before: line, after: line, removed: 1, added: 1 })),
      } };
    },
    async review(_file, _snapshot, action) {
      if (action.kind === "list") return { ok: true, snapshot: "tip", recipients: [], result: { kind: "drafts", items: [draft], before: null } };
      if (action.kind === "reviews") return { ok: true, snapshot: "tip", recipients: [], result: { kind: "reviews", items: [], before: null } };
      return { ok: false, error: "invalid" };
    },
  };
  const files = createBranchReviewFiles(git, "scope", "version",
    { kind: "branch", left: "base", right: "tip", base: { kind: "commit", oid: "base" } }, () => {});
  const inputs = new BranchReviewInputs();
  const model = createBranchReview(files, "comparison", inputs, round, { drafts: new Map(), locations: new Map() }, "checkout");
  const view = { mode: "inline" as const, filter: "", viewed: new Set<string>(), closed: new Set<string>(),
    collapseAll: false, hideViewed: false };
  installResizeObserver();
  const restore = pinListViewport("kdg-stream-scroll", 300, 800, 28);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const stopFiles = files.start();
  const stopModel = model.start();
  function click(text: string, scope: ParentNode = host) {
    return act(async () => present([...scope.querySelectorAll("button")].find(button => button.textContent === text), text).click());
  }
  try {
    await act(async () => root.render(<BranchReviewStream comparison="comparison" files={files} model={model} inputs={inputs}
      view={view} panes={[]} related={() => true} copy={async () => {}} restart={() => {}} back={() => {}} header={null} />));
    await act(async () => { await model.refresh(); });
    const diff = present(host.querySelector<HTMLElement>('[aria-label="Branch changes"]'), "branch changes");
    await click("Drafts · 1");
    await click("source.txt · After 109–111");
    const note = present(diff.querySelector<HTMLElement>("[data-note-focus]"), "draft in folded context");
    expect(document.activeElement).toBe(note);
    for (const line of [109, 110, 111]) {
      expect(diff.textContent).toContain(`source line ${line}`);
    }
    await click("Edit draft", note);
    const editor = present(diff.querySelector("textarea"), "draft editor");
    const setValue = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "textarea setter");
    await act(async () => {
      setValue.call(editor, "Changed privately");
      editor.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => {
      editor.setSelectionRange(2, 7);
      document.dispatchEvent(new Event("selectionchange"));
    });
    for (const layout of ["Split", "Inline"]) {
      await click(layout);
      const current = present(diff.querySelector("textarea"), "draft editor after switching layouts");
      expect(current.value).toBe("Changed privately");
      expect(document.activeElement).toBe(current);
      expect([current.selectionStart, current.selectionEnd]).toEqual([2, 7]);
    }
    expect(model.getSnapshot().drafts[0].body).toBe("Saved draft");
  } finally {
    act(() => root.unmount());
    host.remove();
    restore();
    stopModel();
    stopFiles();
  }
});

it("answers one of two discussions on a line and keeps the unsent text over folding and layouts", async () => {
  const path = "source.txt";
  const side = { path, mode: 0o100644 };
  const source = Array.from({ length: 60 }, (_, line) => `source line ${line + 1}\n`);
  const git: Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewAccess"> = {
    async range() {
      return { ok: true, value: { scope: "scope", version: "version", range: { parent: "base", commit: "tip" }, selection: "selection",
        next: null, changes: [{ index: 0, kind: "modified", score: null, before: { ...side, oid: "before" }, after: { ...side, oid: "after" } }] } };
    },
    async compareCommit() {
      return { ok: true, value: { scope: "scope", version: "version",
        before: { ...side, oid: "before", content: { kind: "text", text: source.join("") } },
        after: { ...side, oid: "after", content: { kind: "text", text: source.map((text, line) => line === 20 ? "updated\n" : text).join("") } },
        edits: [{ before: 20, after: 20, removed: 1, added: 1 }] } };
    },
    async review(_file, _snapshot, action) {
      if (action.kind === "list") return { ok: true, snapshot: "tip", recipients: [], result: { kind: "drafts", items: [], before: null } };
      if (action.kind === "reviews") return { ok: true, snapshot: "tip", recipients: [], result: { kind: "reviews", items: [], before: null } };
      sent.push(action);
      if (action.kind === "replyDraft") return { ok: true, snapshot: "tip", recipients: [], result: { kind: "draft",
        draft: { ...post(action.current.reviewUid, "draft").revision, body: action.body } } };
      if (action.kind === "publish" && !lost) {
        lost = true;
        return { ok: false, error: "unavailable" };
      }
      if (action.kind === "publish") return { ok: true, snapshot: "tip", recipients: [],
        result: { kind: "publication", publication: { id: "publication", reviewUid: action.reviewUid, number: 2, round: 1 } } };
      return { ok: false, error: "invalid" };
    },
    async reviewAccess(_scope, action) {
      const recipients = ["lead", "peer"].map(assignmentUuid => ({ assignmentUuid, pane: assignmentUuid + "-pane" }));
      if (action.kind === "reviews") return { ok: true, recipients, result: { kind: "reviews", items: [], before: null } };
      if (action.kind === "pastDrafts") return { ok: true, recipients, result: { kind: "drafts", items: [], before: null } };
      if (action.kind === "notificationDeliveries") return { ok: true, recipients, result: { kind: "deliveries",
        items: [{ recipient: { kind: "agent", assignmentUuid: "peer" }, status: "delivered" }] } };
      if (action.kind !== "notify") return { ok: false, error: "invalid" };
      asked.push(action);
      return asked.length === 1 ? { ok: false, error: "unavailable" }
        : { ok: true, recipients, result: { kind: "notification", id: "question" } };
    },
  };
  const asked: GitReviewAccessAction[] = [];
  const panes = [
    { id: "lead-pane", name: "Artem", agentType: "codex", team: "git", role: "lead" },
    { id: "peer-pane", name: "Mira", agentType: "codex", team: "git", role: "reviewer" },
  ];
  const sent: GitReviewAction[] = [];
  let lost = false;
  // Two reviews may give their threads the same id.
  const post = (reviewUid: string, messageId: string): ReviewPost => ({ author: { kind: "user" }, revision: {
    message: { reviewUid, messageId }, threadId: "thread", anchor: null, version: 1, round: 1, body: `${reviewUid} ${messageId}` } });
  const discussed = (reviewUid: string, number: number): DiscussedThread => ({ replies: 40, snapshot: "tip", review: { number, snapshot: "tip", current: { reviewUid, number: 1 } },
    thread: { root: post(reviewUid, "root"), status: "open", version: 1,
      canDecide: false, canMarkReady: false, canReopen: false, canResolve: false } });
  const threads = new Map([1, 2].map(number => [threadKey(`review-${number}`, "thread"), discussed(`review-${number}`, number)]));
  const [firstKey, secondKey] = [...threads.keys()];
  const run = (first: number, last: number): ThreadReplies => ({ first, more: last < 40,
    rows: Array.from({ length: last - first + 1 }, (_, index) => post("review-2", `reply-${first + index}`)) });
  let replies = new Map<string, ThreadReplies>();
  const view = (): DiscussionsView => ({ places, complete: true, closed: () => false, unread: () => false, thread: key => threads.get(key), replies: key => replies.get(key) });
  const places = [...threads.keys()].map(key => ({ key, path, side: "after" as const, first: 20, end: 21, snapshot: "tip" }));
  let current = view();
  const listeners = new Set<() => void>();
  const discussions: InlineDiscussions = {
    subscribe(listener) { listeners.add(listener); return () => { listeners.delete(listener); }; },
    getSnapshot: () => current,
    retainReplies: vi.fn(), openReplies: vi.fn(), moreReplies: vi.fn(), changed: vi.fn(), remove: vi.fn(async () => undefined),
  };
  const arrive = (next: ThreadReplies) => act(async () => {
    replies = new Map([[secondKey, next]]);
    current = view();
    for (const listener of listeners) listener();
  });
  const files = createBranchReviewFiles(git, "scope", "version",
    { kind: "branch", left: "base", right: "tip", base: { kind: "commit", oid: "base" } }, () => {});
  const inputs = new BranchReviewInputs();
  const model = createBranchReview(files, "comparison", inputs, undefined, { drafts: new Map(), locations: new Map() }, "checkout");
  installResizeObserver();
  const restore = pinListViewport("kdg-stream-scroll", 300, 800, 28);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const stopFiles = files.start();
  const stopModel = model.start();
  const click = (label: string, scope: ParentNode = host) => act(async () => present([...scope.querySelectorAll("button")]
    .find(button => button.textContent === label || button.getAttribute("aria-label") === label), label).click());
  try {
    await act(async () => root.render(<BranchReviewStream comparison="comparison" files={files} model={model} inputs={inputs}
      discussions={discussions} view={{ mode: "inline", filter: "", viewed: new Set(), closed: new Set(), collapseAll: false, hideViewed: false }}
      panes={panes} teams={[{ id: "git", name: "Git plugin" }]} related={() => true} copy={async () => {}} restart={() => {}} back={() => {}} header={null} />));
    await act(async () => { await model.refresh(); });
    const diff = present(host.querySelector<HTMLElement>('[aria-label="Branch changes"]'), "branch changes");
    const second = () => present(diff.querySelector<HTMLElement>('[aria-label="Discussion in review #2, Open"]'), "second discussion");
    const field = () => present(second().querySelector("textarea"), "reply");
    expect(discussions.openReplies).not.toHaveBeenCalled();
    await click("Show 40 replies", second());
    expect(discussions.openReplies).toHaveBeenCalledExactlyOnceWith(secondKey, undefined);
    expect(discussions.retainReplies).toHaveBeenLastCalledWith([{ key: secondKey }]);
    await arrive(run(25, 40));
    expect(second().querySelectorAll("[data-reply]")).toHaveLength(16);

    // Deleting asks first, and keeps the focus whatever the answer.
    const last = () => present(second().querySelector<HTMLElement>('[data-reply="40"]'), "last reply");
    await click("Delete", last());
    expect(document.activeElement?.textContent).toBe("Cancel");
    await click("Cancel", last());
    expect(document.activeElement?.textContent).toBe("Delete");
    expect(discussions.remove).not.toHaveBeenCalled();
    await click("Delete", last());
    await click("Delete comment", last());
    expect(discussions.remove).toHaveBeenCalledExactlyOnceWith(replies.get(secondKey)?.rows[15]);
    expect(last().contains(document.activeElement)).toBe(true);

    await click("Reply", second());
    expect(document.activeElement).toBe(field());
    const setValue = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "textarea setter");
    await act(async () => {
      setValue.call(field(), "Unsent answer");
      field().dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Split");
    expect(field().value).toBe("Unsent answer");
    expect(document.activeElement).toBe(field());
    await arrive(run(1, 40));
    expect(document.activeElement).toBe(field());
    await click("Hide 40 replies", second());
    expect(second().textContent).toContain("Unsent reply");
    await click("Show 40 replies", second());
    expect(field().value).toBe("Unsent answer");

    // An agent is asked about this discussion alone. The question outlives its
    // form and a lost answer, and the unsent reply stays.
    const round = { reviewUid: "review-2", number: 1 };
    const panel = () => present(document.querySelector<HTMLElement>(".kdg-finish-panel"), "question to an agent");
    const question = () => present(panel().querySelector("textarea"), "question");
    const typeQuestion = () => act(async () => {
      setValue.call(question(), "Is this enough?");
      question().dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Ask agent…", second());
    await typeQuestion();
    await click("Close notification", panel());
    await click("Ask agent…", second());
    expect(question().value).toBe("Is this enough?");
    await click("Cancel", panel());
    await click("Ask agent…", second());
    expect(question().value).toBe("");
    await typeQuestion();
    for (const name of ["lead · Artem · Git plugin", "reviewer · Mira · Git plugin"]) {
      await click("Find people", panel());
      await click(name, panel());
    }
    await click("Ask agent", panel());
    await click("Retry notification", panel());
    expect(asked[0]).toEqual({ kind: "notify", current: round, threadId: "thread", key: expect.any(String),
      recipients: [{ kind: "agent", assignmentUuid: "peer" }], notificationMessage: "Is this enough?" });
    expect(asked.slice(1)).toEqual([asked[0]]);
    expect(panel().textContent).toContain("Delivered to inbox");
    expect(model.notifications.get(round)).toBeUndefined();
    await click("Done", panel());
    expect(field().value).toBe("Unsent answer");
    expect(sent).toEqual([]);

    // The publication may have happened: the same one is asked for again.
    await click("Post reply", second());
    await click("Try again", second());
    expect(sent[0]).toMatchObject({ kind: "replyDraft", current: round, threadId: "thread", body: "Unsent answer" });
    expect(sent[1]).toMatchObject({ kind: "publish", reviewUid: "review-2", round: 1, selected: [{ messageId: "draft", version: 1 }], recipients: [] });
    expect(sent.slice(2)).toEqual([sent[1]]);
    expect(second().querySelector("textarea")).toBeNull();
    expect(discussions.changed).toHaveBeenCalledExactlyOnceWith(secondKey);
    expect(discussions.openReplies).not.toHaveBeenCalledWith(firstKey);
  } finally {
    act(() => root.unmount());
    host.remove();
    restore();
    stopModel();
    stopFiles();
  }
});

it("leads from the list to either of two discussions of one line, whichever version they were started on", async () => {
  const path = "source.txt";
  const side = { path, mode: 0o100644 };
  const source = Array.from({ length: 60 }, (_, line) => `source line ${line + 1}\n`);
  const base = { kind: "commit" as const, oid: "base" };
  const post = (number: number, messageId: string): ReviewPost => ({ author: { kind: "user" }, revision: {
    message: { reviewUid: `review-${number}`, messageId }, threadId: "thread", version: 1, round: 1, body: `Review ${number} ${messageId}`,
    anchor: { path, side: "after", lines: { start: 20, end: 21 }, quote: `line as review ${number} saw it`, position: { kind: "unavailable" } } } });
  // The older review was made one commit ago and has come to no new round.
  const snapshots = ["", "before", "tip"];
  const reviews = [2, 1].map(number => ({ number, snapshot: snapshots[number], current: { reviewUid: `review-${number}`, number: 1 },
    author: { kind: "user" as const }, assignment: null, open: 1, provenance: null }));
  const published = new Map([[1, 1], [2, 1]]);
  // The second review came to a new round since this was asked.
  const older = post(2, "older");
  older.revision.threadId = "older";
  let accepted = false;
  const decided = (canDecide: boolean): ReviewThread => ({ root: older, status: accepted ? "closed" : "ready", version: accepted ? 3 : 2,
    canDecide: canDecide && !accepted, canMarkReady: false, canReopen: canDecide && accepted, canResolve: false });
  // It stands far behind the first page of its review.
  const stepPages: number[] = [];
  let revision = 1;
  const asked: GitReviewAccessAction[] = [];
  const git: Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewAccess"> = {
    async range() {
      return { ok: true, value: { scope: "scope", version: "version", range: { parent: "base", commit: "tip" }, selection: "selection",
        next: null, changes: [{ index: 0, kind: "modified", score: null, before: { ...side, oid: "before" }, after: { ...side, oid: "after" } }] } };
    },
    async compareCommit() {
      return { ok: true, value: { scope: "scope", version: "version",
        before: { ...side, oid: "before", content: { kind: "text", text: source.join("") } },
        after: { ...side, oid: "after", content: { kind: "text", text: source.map((text, line) => line === 20 ? "updated\n" : text).join("") } },
        edits: [{ before: 20, after: 20, removed: 1, added: 1 }] } };
    },
    async review(_file, _snapshot, action) {
      const ok = { ok: true as const, snapshot: "tip", recipients: [] };
      if (action.kind === "list") return { ...ok, result: { kind: "drafts", items: [], before: null } };
      if (action.kind === "reviews") return { ...ok, result: { kind: "reviews", items: [], before: null } };
      if (action.kind === "replyDraft") return { ...ok, result: { kind: "draft", draft: { ...post(2, "answer").revision, body: action.body } } };
      if (action.kind === "review" && action.page.kind === "threads") {
        const { after } = action.page;
        stepPages.push(after);
        return { ...ok, result: { kind: "review", review: reviews[0], assignment: null, next: after < 32 ? { kind: "threads", after: after + 16 } : null,
          items: { kind: "threads", rows: after >= 32 && after < 40 ? [decided(true)] : [] } } };
      }
      if (action.kind === "transition" && action.threadId === "older" && action.action.kind === "accept" && action.expectedVersion === 2) {
        accepted = true;
        revision++;
        return { ...ok, result: { kind: "decision", decision: { current: action.current, threadId: "older", version: 3,
          author: { kind: "user" }, action: action.action } } };
      }
      if (action.kind === "publish") {
        published.set(2, 2);
        revision++;
        return { ...ok, result: { kind: "publication", publication: { id: "publication", reviewUid: action.reviewUid, number: 2, round: 1 } } };
      }
      return { ok: false, error: "invalid" };
    },
    async reviewAccess(_scope, action) {
      asked.push(action);
      const ok = { ok: true as const, recipients: [] };
      if (action.kind === "reviews") return { ...ok, result: { kind: "reviews", items: reviews, before: null } };
      if (action.kind === "openDiscussions") return { ...ok, result: { kind: "openDiscussions", open: action.of.kind === "branch" ? 2 : 0, revision } };
      if (action.kind === "discussedReviews") return { ...ok, result: { kind: "discussedReviews", open: 2, revision, next: null,
        items: action.of.kind === "branch" ? reviews : [] } };
      const threads = [...reviews.map(({ number, snapshot }) => ({ snapshot, at: 1, replies: published.get(number) ?? 0, lastReply: published.get(number) ?? 0,
        thread: { root: post(number, "root"), status: "open" as const, version: 1, canDecide: false, canMarkReady: false, canReopen: false, canResolve: false } })),
        { snapshot: "before", at: 40, replies: 0, lastReply: 0, thread: decided(false) }];
      const span = { path, side: "after" as const, lines: { start: 20, end: 21 } };
      const of = ({ thread: { root } }: typeof threads[number]) => ({ reviewUid: root.revision.message.reviewUid, threadId: root.revision.threadId });
      if (action.kind === "discussions") return { ...ok, result: { kind: "discussions", open: 2, revision, next: null, reviews,
        items: threads.map(item => ({ ...of(item), snapshot: item.snapshot, at: item.at, replies: item.replies, lastReply: item.lastReply, span, cut: false,
          author: item.thread.root.author, round: 1, status: item.thread.status, version: item.thread.version, preview: item.thread.root.revision.body })) } };
      if (action.kind === "discussionsAt") return { ...ok, result: { kind: "discussionsAt", reviews,
        items: threads.filter(item => action.threads.some(({ reviewUid, at }) => reviewUid === of(item).reviewUid && at === item.at)) } };
      if (action.kind === "discussionPlaces") return { ...ok, result: { kind: "discussionPlaces", open: 2, revision, left: [], next: null,
        items: threads.map(item => ({ reviewUid: of(item).reviewUid, number: reviews.find(({ current }) => current.reviewUid === of(item).reviewUid)?.number ?? 0, snapshot: item.snapshot,
          threads: [{ threadId: of(item).threadId, at: item.at, open: item.thread.status !== "closed", span }] })) } };
      if (action.kind === "review" && action.page.kind !== "rounds") {
        const review = present(reviews.find(item => item.current.reviewUid === action.reviewUid), "review");
        const rows = Array.from({ length: published.get(review.number) ?? 0 }, (_, index) => post(review.number, index ? "answer" : "reply"));
        const first = action.page.kind === "replies" ? action.page.after + 1 : 1;
        const left = rows.slice(first - 1);
        return { ...ok, result: { kind: "review", review, assignment: null, next: null, items: { kind: "replies", rows: left },
          span: left.length ? { first, start: first, end: rows.length } : undefined } };
      }
      return { ok: false, error: "invalid" };
    },
  };
  const files = createBranchReviewFiles(git, "scope", "version", { kind: "branch", left: "base", right: "tip", base }, () => {});
  const inputs = new BranchReviewInputs();
  const model = createBranchReview(files, "comparison", inputs, undefined, { drafts: new Map(), locations: new Map() }, "checkout");
  const discussions = createBranchDiscussions(files.reviewAccess, { kind: "branch", head: "tip", branch: "topic", base });
  installResizeObserver();
  const restore = pinListViewport("kdg-stream-scroll", 300, 800, 28);
  const restoreFiles = pinListViewport("kdg-stream-file-list", 300, 200, 28);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const stop = [files.start(), model.start(), discussions.start()];
  const button = (label: string, scope: ParentNode = host) => present([...scope.querySelectorAll("button")]
    .find(item => item.textContent === label || item.getAttribute("aria-label") === label), label);
  const click = (label: string, scope: ParentNode = host) => act(async () => button(label, scope).click());
  const panel = () => present(host.querySelector<HTMLElement>('[aria-label="Published discussions"]'), "discussions");
  const row = (text: string) => present([...panel().querySelectorAll<HTMLElement>("[data-listed]")].find(item => item.textContent?.includes(text)), text);
  try {
    await act(async () => root.render(<BranchReviewStream comparison="comparison" files={files} model={model} inputs={inputs}
      discussions={discussions} view={{ mode: "inline", filter: "", viewed: new Set(), closed: new Set(), collapseAll: true, hideViewed: false }}
      panes={[]} related={() => true} copy={async () => {}} restart={() => {}} back={() => {}} header={null} />));
    await act(async () => { await model.refresh(); await discussions.refresh(); });
    const diff = present(host.querySelector<HTMLElement>('[aria-label="Branch changes"]'), "branch changes");
    expect(diff.querySelector(".kdg-thread")).toBeNull();

    // No review is chosen, there is no draft, and the file is folded.
    await click("Discussions · 2");
    expect(row("Review 1 root").textContent).toContain("Another version");
    expect(row("Review 2 root").textContent).not.toContain("Another version");
    await act(async () => row("Review 1 root").click());
    expect(panel().textContent).toContain("line as review 1 saw it");
    expect(panel().textContent).toContain("Review 1 reply");
    expect(panel().textContent).toContain("is on another version of the code");
    expect([...panel().querySelectorAll("button")].map(item => item.textContent)).not.toContain("Reply");
    await click("All discussions", panel());
    expect(document.activeElement).toBe(row("Review 1 root"));

    await act(async () => row("Review 2 root").click());
    const thread = () => present(diff.querySelector<HTMLElement>(".kdg-thread"), "thread under its line");
    expect(diff.querySelectorAll(".kdg-thread")).toHaveLength(1);
    expect(thread().textContent).toContain("Review 2 reply");
    expect(thread().contains(document.activeElement)).toBe(true);
    expect(review()).toBeUndefined();
    expect(asked.filter(action => action.kind === "review")).toHaveLength(2);

    await click("Reply", thread());
    const field = present(thread().querySelector("textarea"), "reply");
    const setValue = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "textarea setter");
    await act(async () => {
      setValue.call(field, "Done");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Post reply", thread());
    expect(thread().querySelectorAll("[data-reply]")).toHaveLength(2);
    expect(thread().textContent).toContain("Review 2 answer");

    // Quoted from an earlier version, but its round is the one in the diff.
    await click("Discussions · 2");
    await act(async () => row("Review 2 older").click());
    await click(review() ? "Show steps" : "Choose review #2 to decide", panel());
    expect(new Set(stepPages)).toEqual(new Set([0, 39]));
    await click("Accept", panel());
    expect(accepted).toBe(true);
    expect(panel().querySelector(".kdg-stream-discussion strong")?.textContent).toContain("Closed");
    button("Reopen", panel());
    await click("Back to changes");
    await click("Back to reading");
    expect(host.querySelector('[aria-label="Published discussions"]')).toBeNull();

    // One by one, in the order of the list: at a quotation or under a line.
    expect(present(host.querySelector('[aria-label="Go through discussions"]'), "steps").textContent).toBe("3 / 3");
    expect(button("Next discussion").disabled).toBe(true);
    await click("Previous discussion");
    expect(panel().textContent).toContain("line as review 1 saw it");
    const up = (target: Element) => act(async () => {
      target.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", altKey: true, bubbles: true, cancelable: true }));
    });
    await up(present(document.activeElement, "focus"));
    expect(host.querySelector('[aria-label="Published discussions"]')).toBeNull();
    expect(thread().contains(document.activeElement)).toBe(true);
    expect(button("Previous discussion").disabled).toBe(true);
    expect(host.querySelector('.kdg-stream-file-link [aria-label="1 open discussion"]')).not.toBeNull();
  } finally {
    act(() => root.unmount());
    host.remove();
    restoreFiles();
    restore();
    for (const end of stop) end();
  }
  function review() { return model.getSnapshot().current; }
});
