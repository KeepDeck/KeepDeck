// @vitest-environment happy-dom
import type { GitOperations, GitSnapshot, GitRewriteStep } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { pickerNamed } from "@keepdeck/ui-kit/dropdown.test-support";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { IntegrationPreview, useIntegration } from "./IntegrationPreview";
import { OperationStatus } from "./OperationStatus";

const a = "a".repeat(40);
const b = "b".repeat(40);
const base = "0".repeat(40);
const steps: GitRewriteStep[] = [a, b].map(oid => ({ oid, action: "pick", message: null }));
const commits = [{ oid: a, subject: "One" }, { oid: b, subject: "Two" }];
const groups = commits.map(row => ({ members: [row.oid], message: row.subject }));
const snapshot: GitSnapshot = { scope: "scope", version: "version", changes: [], submodulesUnchecked: false,
  head: { kind: "branch", branch: "topic", oid: b }, repository: null };
const common = { scope: "scope", version: "version", reference: null, target: base, branch: "topic", head: b,
  relation: "current" as const, published: true, kind: "rebase" as const, commits };

function fixture(state: GitSnapshot) {
  const git = { planIntegration: vi.fn<GitOperations["planIntegration"]>() };
  const start = vi.fn();
  function Panel() {
    const { preview, open, close, edit } = useIntegration(git, state, true, "panel");
    return <>
      <button onClick={() => open({ kind: "rebase", oid: base, reference: null, rewrite: { kind: "plan", steps: null } })}>Open</button>
      <OperationStatus snapshot={state} review={open} drafts={false} controls={{ busy: false, apply: vi.fn() }} conflicts={0} />
      {preview && <IntegrationPreview preview={preview} busy={false} replan={open} close={close} start={start} edit={edit} />}
    </>;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(<Panel />));
  const button = (text: string) => present([...host.querySelectorAll("button")].find(b => b.textContent === text), text);
  return { host, start, plan: git.planIntegration, button,
    update(next: GitSnapshot) { state = next; act(() => root.render(<Panel />)); },
    close() { act(() => root.unmount()); host.remove(); } };
}

const actionPicker = (host: HTMLElement, oid: string) =>
  present(pickerNamed("Action for " + oid.slice(0, 10), host), "action");
const mouse = (target: Element) =>
  act(() => { target.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 })); });

/** Opens a commit's action menu and presses the option, as a pointer does. */
function pickAction(host: HTMLElement, oid: string, name: string) {
  mouse(actionPicker(host, oid));
  mouse(present([...document.querySelectorAll('[role="option"]')]
    .find(option => option.textContent === name), name));
}

it("keeps a replacement message through pick, edit and a repeated choice, on that commit only", async () => {
  const { host, button, plan, close } = fixture(snapshot);
  try {
    const draft: GitRewriteStep[] = [{ oid: a, action: "pick", message: "Mine" }, { oid: b, action: "pick", message: null }];
    plan.mockResolvedValue({ ok: true, value: { ...common, token: "draft", rewrite: { steps: draft, groups } } });
    await act(async () => button("Open").click());
    pickAction(host, a, "Pick");
    expect(button("Start interactive rebase").getAttribute("data-git-plan")).toBe("draft");
    // By keyboard: Enter or Space on a button is a click of no mouse presses, and the arrows walk the focused list.
    const trigger = actionPicker(host, a);
    act(() => trigger.click());
    act(() => { document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true })); });
    const focused = document.activeElement;
    if (!(focused instanceof HTMLElement)) throw new Error("expected a focused option");
    act(() => focused.click());
    expect(document.activeElement).toBe(trigger);
    expect(trigger.textContent).toBe("Edit");
    pickAction(host, a, "Edit");
    await act(async () => button("Review plan").click());
    expect(plan).toHaveBeenLastCalledWith("scope", "version", "rebase", base, null,
      { kind: "plan", steps: [{ oid: a, action: "edit", message: "Mine" }, draft[1]] });
  } finally { close(); }
});

it("requires a fresh review after reordering and dropping a commit", async () => {
  const { host, start, plan, button, close } = fixture(snapshot);
  try {
    plan.mockResolvedValueOnce({ ok: true, value: { ...common, token: "old", rewrite: { steps, groups } } });
    await act(async () => button("Open").click());
    expect(host.textContent).toContain("rewrites shared history");
    const down = present(host.querySelector<HTMLButtonElement>('[aria-label="Move aaaaaaaaaa down"]'), "move");
    act(() => down.click());
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    pickAction(host, b, "Drop");
    const revised: GitRewriteStep[] = [{ oid: b, action: "drop", message: null }, { oid: a, action: "pick", message: null }];
    plan.mockResolvedValueOnce({ ok: true, value: { ...common, token: "approved", rewrite: {
      steps: revised, groups: [{ members: [a], message: "One" }],
    } } });
    await act(async () => button("Review plan").click());
    expect(plan).toHaveBeenLastCalledWith("scope", "version", "rebase", base, null, { kind: "plan", steps: revised });
    expect(host.textContent).toContain("Dropped commits · bbbbbbbbbb");
    expect(start).not.toHaveBeenCalled();
    act(() => button("Start interactive rebase").click());
    expect(start).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ token: "approved",
      rewrite: expect.objectContaining({ steps: revised }) }), expect.anything());
  } finally { close(); }
});

it("keeps a draft with an empty message editable until a replacement is reviewed", async () => {
  const { host, button, plan, close } = fixture(snapshot);
  try {
    plan.mockResolvedValueOnce({ ok: true, value: { ...common, token: "draft", rewrite: {
      steps, groups: [{ members: [a], message: "" }, { members: [b], message: "Two" }], needsMessage: true,
    } } });
    await act(async () => button("Open").click());
    expect(host.textContent).toContain("Each commit needs a message");
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    const field = present(host.querySelector("textarea"), "message");
    const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
    act(() => { set.call(field, "One"); field.dispatchEvent(new Event("input", { bubbles: true })); });
    const revised: GitRewriteStep[] = [{ oid: a, action: "pick", message: "One" }, { oid: b, action: "pick", message: null }];
    plan.mockResolvedValueOnce({ ok: true, value: { ...common, token: "approved", rewrite: { steps: revised, groups } } });
    await act(async () => button("Review plan").click());
    expect(plan).toHaveBeenLastCalledWith("scope", "version", "rebase", base, null, { kind: "plan", steps: revised });
    expect(button("Start interactive rebase").getAttribute("data-git-plan")).toBe("approved");
  } finally { close(); }
});

it("shows a clean detached edit and rechecks the replacement message before continuation", async () => {
  const { host, button, plan, close } = fixture({ ...snapshot, head: { kind: "detached", oid: base },
    repository: { refs: [], graphVersion: "g", upstream: null, ahead: null, behind: null, resolved: [],
      operation: { kind: "rewrite", status: { kind: "paused", branch: "topic", target: base, oid: a, id: "paused",
        group: 1, total: 2, message: "", conflict: false, blocked: false, canContinue: true, canAbort: false } } } });
  try {
    expect(button("Review abort").disabled).toBe(true);
    const resume = { id: "paused", group: 1, abort: false, stamp: "verified" };
    plan.mockResolvedValueOnce({ ok: true, value: { ...common, token: "legacy", rewrite: {
      steps, groups: [{ members: [a], message: "" }, { members: [b], message: "Two" }], resume, needsMessage: true,
    } } });
    await act(async () => button("Review continuation").click());
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    expect(host.textContent).toContain("Enter a non-empty message");
    const field = present(host.querySelector("textarea"), "message");
    const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
    act(() => { set.call(field, "Revised"); field.dispatchEvent(new Event("input", { bubbles: true })); });
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    plan.mockResolvedValueOnce({ ok: true, value: { ...common, token: "new", rewrite: {
      steps, groups: [{ members: [a], message: "Revised" }, { members: [b], message: "Two" }], resume,
    } } });
    await act(async () => button("Review plan").click());
    expect(plan).toHaveBeenLastCalledWith("scope", "version", "rebase", base, null,
      { kind: "resume", id: "paused", abort: false, message: "Revised" });
    expect(button("Continue rebase").getAttribute("data-git-plan")).toBe("new");
  } finally { close(); }
});

it("keeps a continuation draft but retires the approval when only abort eligibility changes", async () => {
  const paused = (canAbort: boolean, group = 1): GitSnapshot => ({ ...snapshot, head: { kind: "detached", oid: base },
    repository: { refs: [], graphVersion: "g", upstream: null, ahead: null, behind: null, resolved: [],
      operation: { kind: "rewrite", status: { kind: "paused", branch: "topic", target: base, oid: a, id: "paused",
        group, total: 2, message: "One", conflict: false, blocked: false, canContinue: true, canAbort } } } });
  const { host, button, plan, close, update } = fixture(paused(true));
  try {
    const resume = { id: "paused", group: 1, abort: false, stamp: "verified" };
    plan.mockResolvedValue({ ok: true, value: { ...common, token: "check", rewrite: { steps, groups, resume } } });
    await act(async () => button("Review continuation").click());
    const field = present(host.querySelector("textarea"), "message");
    const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
    act(() => { set.call(field, "Handwritten"); field.dispatchEvent(new Event("input", { bubbles: true })); });
    await act(async () => button("Review plan").click());
    expect(button("Continue rebase").getAttribute("data-git-plan")).toBe("check");
    update(paused(false));
    expect(button("Review abort").disabled).toBe(true);
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    expect(host.querySelector("textarea")?.value).toBe("Handwritten");
    expect(plan).toHaveBeenCalledTimes(2);
    await act(async () => button("Review continuation").click());
    expect(plan).toHaveBeenLastCalledWith("scope", "version", "rebase", base, null,
      { kind: "resume", id: "paused", abort: false, message: "Handwritten" });
    update(paused(true, 2));
    expect(host.querySelector("textarea, [data-git-plan]")).toBeNull();
  } finally { close(); }
});

it("offers only abort when a change could not be replayed", () => {
  const { host, button, close } = fixture({ ...snapshot, head: { kind: "detached", oid: base },
    repository: { refs: [], graphVersion: "g", upstream: null, ahead: null, behind: null, resolved: [],
      operation: { kind: "rewrite", status: { kind: "paused", branch: "topic", target: base, oid: a, id: "paused",
        group: 1, total: 2, message: "One", conflict: false, blocked: true, canContinue: false, canAbort: true } } } });
  try {
    expect(host.textContent).toContain("Git could not apply this change");
    expect(host.textContent).not.toContain("Review continuation");
    expect(button("Review abort").disabled).toBe(false);
  } finally { close(); }
});

it("reviews the exact interruption on the current branch before clearing the reminder", async () => {
  const { host, button, plan, start, close } = fixture({ ...snapshot,
    repository: { refs: [], graphVersion: "g", upstream: null, ahead: null, behind: null, resolved: [],
      operation: { kind: "rewrite", status: { kind: "recoverable", id: "receipt" } } } });
  try {
    const review = { ...common, target: b, published: false, commits: [], token: "clear" };
    plan.mockResolvedValueOnce({ ok: true, value: { ...review, rewrite: { steps: [], groups: [], acknowledge: "other" } } });
    await act(async () => button("Review recovery").click());
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    plan.mockResolvedValueOnce({ ok: true, value: { ...review, rewrite: { steps: [], groups: [], acknowledge: "receipt" } } });
    await act(async () => button("Review recovery").click());
    expect(plan).toHaveBeenLastCalledWith("scope", "version", "rebase", b, null, { kind: "acknowledge", id: "receipt" });
    expect(host.textContent).toContain("outcome of the rebase remains unknown");
    expect(host.querySelector(".kdg-rewrite")).toBeNull();
    expect(start).not.toHaveBeenCalled();
    act(() => button("Clear interrupted rebase").click());
    expect(start).toHaveBeenCalledOnce();
  } finally { close(); }
});
