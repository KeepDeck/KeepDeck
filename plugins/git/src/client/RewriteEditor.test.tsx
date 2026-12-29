// @vitest-environment happy-dom
import type { GitOperations, GitSnapshot, GitRewriteStep } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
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
  return { host, start, plan: git.planIntegration, button, close() { act(() => root.unmount()); host.remove(); } };
}

it("rechecks the reordered selection and keeps new interactive plans preview-only", async () => {
  const { host, start, plan, button, close } = fixture(snapshot);
  try {
    plan.mockResolvedValueOnce({ ok: true, value: { ...common, token: "old", rewrite: { steps, groups } } });
    await act(async () => button("Open").click());
    expect(host.textContent).toContain("rewrites shared history");
    const down = present(host.querySelector<HTMLButtonElement>('[aria-label="Move aaaaaaaaaa down"]'), "move");
    act(() => down.click());
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    const action = present(host.querySelector("select"), "action");
    act(() => { action.value = "drop"; action.dispatchEvent(new Event("change", { bubbles: true })); });
    const revised: GitRewriteStep[] = [{ oid: b, action: "drop", message: null }, { oid: a, action: "pick", message: null }];
    plan.mockResolvedValueOnce({ ok: true, value: { ...common, token: "approved", rewrite: {
      steps: revised, groups: [{ members: [a], message: "One" }],
    } } });
    await act(async () => button("Review plan").click());
    expect(plan).toHaveBeenLastCalledWith("scope", "version", "rebase", base, null, { kind: "plan", steps: revised });
    expect(host.textContent).toContain("Dropped commits · bbbbbbbbbb");
    expect(host.textContent).toContain("Preview only");
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    expect(start).not.toHaveBeenCalled();
  } finally { close(); }
});

it("shows a clean detached edit and rechecks the replacement message before continuation", async () => {
  const { host, button, plan, close } = fixture({ ...snapshot, head: { kind: "detached", oid: base },
    repository: { refs: [], graphVersion: "g", upstream: null, ahead: null, behind: null, resolved: [],
      operation: { kind: "rewrite", status: { kind: "paused", branch: "topic", target: base, oid: a, id: "paused",
        group: 1, total: 2, message: "One", conflict: false, blocked: false, canContinue: true, canAbort: false } } } });
  try {
    expect(button("Review abort").disabled).toBe(true);
    const resume = { id: "paused", group: 1, abort: false, stamp: "verified" };
    plan.mockResolvedValue({ ok: true, value: { ...common, token: "new", rewrite: { steps, groups, resume } } });
    await act(async () => button("Review continuation").click());
    expect(button("Continue rebase").disabled).toBe(false);
    const field = present(host.querySelector("textarea"), "message");
    const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
    act(() => { set.call(field, "Revised"); field.dispatchEvent(new Event("input", { bubbles: true })); });
    expect(host.querySelector("[data-git-plan]")).toBeNull();
    await act(async () => button("Review plan").click());
    expect(plan).toHaveBeenLastCalledWith("scope", "version", "rebase", base, null,
      { kind: "resume", id: "paused", abort: false, message: "Revised" });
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
