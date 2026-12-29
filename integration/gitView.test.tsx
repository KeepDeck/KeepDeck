// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import type { GitHead, GitSnapshot, ViewContribution, VisibleView } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { gitView } from "../plugins/git/src/client/view";
import { createPluginViews } from "../src/app/pluginViews";
import { createGitOperations } from "../src/app/plugins/gitOperations";
import { createContributionRegistry } from "../src/plugins/registries/contributions";

it("keeps the Git draft through a document move but drops it when the workspace is removed", async () => {
  installResizeObserver();
  const restore = pinListViewport("kdg-working", 300, 360, 28);
  const frame = document.createElement("iframe");
  document.body.append(frame);
  const detached = present(frame.contentDocument, "detached document");
  const secondWindow = present(detached.defaultView, "detached window");
  let host = document.createElement("div");
  document.body.append(host);
  let root = createRoot(host);
  const move = async (target: Document) => {
    await act(async () => root.unmount());
    host.remove();
    host = target.createElement("div");
    target.body.append(host);
    root = createRoot(host);
  };
  const head: GitHead = { kind: "branch", branch: "topic", oid: "a".repeat(40) };
  const roots = new Map([["ws", { instance: "one", cwd: "/repo", assignedAt: 1, teams: {} }]]);
  let number = 0;
  let path = "first.txt";
  const ipc = {
    bind: vi.fn(async () => "owner-" + ++number),
    revoke: vi.fn(async () => {}),
    discover: vi.fn(async () => ({ scope: "scope-" + number, extent: "checkout" as const, head, linked: false })),
    snapshot: vi.fn(async (_owner: string, scope: string): Promise<GitSnapshot> => ({
      scope, version: scope, head,
      repository: { graphVersion: "v", refs: [], upstream: "origin/topic", ahead: 1, behind: 0, operation: { kind: "none" } },
      changes: [{ path, staged: "?", unstaged: "?", detail: { kind: "untracked" } }],
    })),
    wait: vi.fn(() => new Promise<never>(() => {})),
    graph: vi.fn(), tree: vi.fn(), changes: vi.fn(), compareCommit: vi.fn(), file: vi.fn(), compareLocal: vi.fn(),
  };
  const activation = createGitOperations(() => roots, ipc)(() => true);
  const registry = createContributionRegistry<ViewContribution>();
  const report = vi.fn();
  const views = createPluginViews(registry, instance => roots.get("ws")?.instance === instance, report);
  const handle = registry.add("keepdeck.git", gitView(activation.service));
  const registration = present(registry.list()[0], "Git registration");
  const field = () => present(host.querySelector("textarea"), "draft");
  const show = async (place: VisibleView["place"], interactive = true) => {
    const { instance, cwd } = present(roots.get("ws"), "live workspace");
    await act(async () => {
      views.present({ registration, facts: {
        place, interactive, selectedPaneId: null,
        workspace: { id: "ws", name: "Workspace", instance, cwd, teams: [], panes: [] },
      }, onOpenPreview() {} });
      const { content } = present(views.stateFor(registration, instance, []).renderer, "renderer");
      if ("crash" in content) throw new Error(content.crash.detail);
      root.render(<content.Component />);
    });
  };
  try {
    expect(registration.entry.detachable).toBe(true);
    expect(ipc.bind).not.toHaveBeenCalled();
    await show("panel");
    expect(host.textContent).toContain("first.txt");
    await act(async () => {
      const set = present(Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set, "value setter");
      set.call(field(), "A draft");
      field().dispatchEvent(new Event("input", { bubbles: true }));
    });
    await move(detached);
    await show("window", false);
    expect(field().value).toBe("A draft");
    expect(field().disabled).toBe(true);
    await show("window");
    expect(field().disabled).toBe(false);
    expect(ipc.discover).toHaveBeenCalledTimes(1);
    path = "renamed.txt";
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    expect(ipc.snapshot).toHaveBeenCalledTimes(1);
    await act(async () => { secondWindow.dispatchEvent(new secondWindow.Event("focus")); });
    expect(host.textContent).toContain("renamed.txt");
    expect(ipc.snapshot).toHaveBeenCalledTimes(2);
    expect(ipc.wait).toHaveBeenCalledTimes(1);
    await act(async () => views.present(null));
    await act(async () => { secondWindow.dispatchEvent(new secondWindow.Event("focus")); });
    expect(ipc.snapshot).toHaveBeenCalledTimes(2);
    expect(host.textContent).toBe("");
    expect(ipc.revoke).toHaveBeenCalledWith("owner-1");
    await move(document);
    path = "second.txt";
    await show("panel");
    expect(host.textContent).toContain("second.txt");
    expect(field().value).toBe("A draft");
    roots.set("ws", { instance: "two", cwd: "/repo", assignedAt: 2, teams: {} });
    await act(async () => views.removeStale());
    await show("panel");
    expect(field().value).toBe("");
    expect(report).not.toHaveBeenCalled();
  } finally {
    await act(async () => {
      root.unmount();
      handle.dispose();
      activation.revoke();
    });
    host.remove();
    frame.remove();
    restore();
  }
});
