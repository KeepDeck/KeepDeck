// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import type { AgentInfo } from "../../domain/agents";
import { useWelcomeFlow } from "../../app/useWelcomeFlow";
import { WelcomeStage } from "./WelcomeStage";
import { present } from "@keepdeck/plugin-api/testing";

// The session index's owner, as the runtime hands it out: a revision a test
// moves, and the needs declared on it.
const index = vi.hoisted(() => {
  const listeners = new Set<() => void>();
  let snapshot = { scanning: false, revision: 0, invalidated: new Set<string>() };
  return {
    needs: 0,
    manager: {
      snapshot: () => snapshot,
      subscribe: (listener: () => void) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      ensureFresh: () => void (index.needs += 1),
    },
    publish: () => {
      snapshot = { ...snapshot, revision: snapshot.revision + 1 };
      for (const listener of listeners) listener();
    },
  };
});
vi.mock("../../app/runtimeContext", async () =>
  (await import("../../app/runtimeContext.test-support")).runtimePartsModule({ sessionIndex: index.manager }));
const projects = vi.hoisted(() => ({ current: [] as { root: string; sessions: number; lastAt: number }[] }));
vi.mock("../../ipc/history", () => ({ recentProjects: () => Promise.resolve({ home: "/Users/me", projects: projects.current }) }));

const agents: AgentInfo[] = [
  { id: "claude", label: "claude", command: "claude", features: [], installed: true, path: "/bin/claude" },
];

describe("WelcomeStage", () => {
  let host: HTMLDivElement;
  let root: Root;
  const onCreate = vi.fn<Parameters<typeof WelcomeStage>[0]["onCreate"]>(async () => ({ kind: "unanswered", reply: { kind: "unavailable" } }));
  let unpin: () => void;
  beforeEach(() => {
    installResizeObserver();
    unpin = pinListViewport("welcome__projects", 400, 600, 52);
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    onCreate.mockClear();
    index.needs = 0;
    projects.current = [];
  });
  afterEach(() => {
    unpin();
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  function Harness() {
    const flow = useWelcomeFlow();
    const props: Parameters<typeof WelcomeStage>[0] = {
      flow,
      agents,
      onCreate,
      save: {
        getSnapshot: () => ({ restoring: false, waitingForHost: false, frozen: null, load: "loaded", failedRevision: null }),
        subscribe: () => () => {},
        savedRevision: () => null,
        subscribeSaved: () => () => {},
        retrySave: () => {},
      },
    };
    return createElement(WelcomeStage, props);
  }
  const mount = () => act(async () => root.render(createElement(Harness)));
  const names = () => [...host.querySelectorAll(".welcome__project-name")].map((n) => n.textContent);

  it("asks the index to be fresh, and fills the list as the index publishes", async () => {
    await mount();
    expect(index.needs).toBe(1);
    expect(names()).toEqual([]);
    projects.current = [{ root: "/Users/me/KeepDeck", sessions: 3, lastAt: Date.now() }];
    await act(async () => index.publish());
    expect(names()).toEqual(["KeepDeck"]);
  });

  it("takes a recent project straight to confirming it", async () => {
    projects.current = [{ root: "/Users/me/KeepDeck", sessions: 3, lastAt: Date.now() }];
    await mount();
    await act(async () => present(host.querySelector<HTMLButtonElement>(".welcome__project"), "the .welcome__project element").click());
    expect(host.querySelector<HTMLInputElement>('fieldset > input')?.value).toBe("KeepDeck");
    // The recent folder names the project and is not attached to it.
    await act(async () => present(host.querySelector<HTMLButtonElement>(".form__create"), "Create project").click());
    expect(onCreate).toHaveBeenCalledExactlyOnceWith({ name: "KeepDeck", folders: [] }, expect.anything());
  });

  it("opens a blank first-run draft directly and returns focus to Welcome on cancel", async () => {
    await mount();
    const newProject = () => present(host.querySelector<HTMLButtonElement>(".welcome__open"), "New project");
    await act(async () => newProject().click());
    const input = present(host.querySelector<HTMLInputElement>("fieldset > input"), "project name");
    expect(input.value).toBe("");
    expect(document.activeElement).toBe(input);
    const cancel = present([...host.querySelectorAll("button")].find((button) => button.textContent === "Cancel"), "Cancel");
    await act(async () => cancel.click());
    expect(host.querySelector(".welcome")).not.toBeNull();
    expect(document.activeElement).toBe(newProject());
  });
});
