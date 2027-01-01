// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { WorkspaceForm } from "./WorkspaceForm";
import type { NewWorkspaceDraft } from "../../app/applicationController";
import type { WorkspaceSave } from "../../app/useWorkspaceCreation";
import { present } from "@keepdeck/plugin-api/testing";

const worktreeInput = () =>
  present(document.querySelector<HTMLInputElement>('input[aria-label="Worktree directory"]'), "element 'input[aria-label=\"Worktree directory\"]'");
const clearBtn = () =>
  document.querySelector<HTMLButtonElement>(".form__field-btn");
const button = (text: string) =>
  present(Array.from(document.querySelectorAll("button")).find((b) => b.textContent?.trim() === text), text);
const nameInput = () => present(document.querySelector<HTMLInputElement>("fieldset > input"), "project name");

const save: WorkspaceSave = {
  getSnapshot: () => ({ restoring: false, waitingForHost: false, frozen: null, load: "loaded", failedRevision: null }),
  subscribe: () => () => {},
  savedRevision: () => null,
  subscribeSaved: () => () => {},
  retrySave: () => {},
};

/** Type into a controlled React input: set via the native setter (bypassing
 * React's value tracker) and fire a bubbling `input` event. */
function type(el: HTMLInputElement, text: string) {
  const set = present(present(Object.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    "value",
  ), "input value property descriptor").set, "input value setter");
  act(() => {
    set.call(el, text);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

const submit = () =>
  act(() => {
    present(document
      .querySelector("form"), "element \"form\"")
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });

describe("WorkspaceForm", () => {
  let host: HTMLElement;
  let root: Root;
  let created: NewWorkspaceDraft[];

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    created = [];
  });
  afterEach(() => act(() => root.unmount()));

  const render = async (
    props: Partial<Parameters<typeof WorkspaceForm>[0]> = {},
    isRepo = false,
  ) =>
    act(async () =>
      root.render(
        createElement(WorkspaceForm, {
          onCreate: async (draft) => {
            created.push(draft);
            return { kind: "accepted", op: 1, minted: { workspace: "ws-1", team: null, panes: [] } };
          },
          save,
          onCreated: () => {},
          pickFolder: async () => "/repo",
          inspectDir: async () => ({ isRepo, branch: null }),
          ...props,
        }),
      ),
    );

  /** Mount with a chosen working directory (via the picker, as in the app). */
  const mount = async (isRepo: boolean) => {
    await render({}, isRepo);
    await act(async () => button("Add folder…").click());
    type(nameInput(), "Mi Pad");
  };

  /** One Escape at the window, as `useEscape` hears it. */
  const escape = (): KeyboardEvent => {
    const event = new KeyboardEvent("keydown", {
      key: "Escape",
      cancelable: true,
    });
    act(() => {
      window.dispatchEvent(event);
    });
    return event;
  };

  it("submits one named project with the selected paths in order", async () => {
    const paths = ["/repo/kernel", "/repo/k0", "/notes"];
    const choices = [...paths];
    await render({ pickFolder: async () => choices.shift() ?? null, onCancel: vi.fn() });
    expect(nameInput().value).toBe("");
    expect(button("Create project").disabled).toBe(true);
    type(nameInput(), "Mi Pad");
    submit();
    expect(created).toHaveLength(0);

    while (choices.length) await act(async () => button("Add folder…").click());
    await act(async () => button("Create project").click());
    expect(created).toEqual([{ name: "Mi Pad", folders: paths, worktreeBaseDir: "" }]);
  });

  it("Escape cancels when there is a workspace to return to", async () => {
    const onCancel = vi.fn();
    await render({ onCancel });

    expect(escape().defaultPrevented).toBe(true);
    expect(onCancel).toHaveBeenCalledOnce();
  });

  it("Escape is left alone on the first-run form, which has nothing to cancel", async () => {
    await render();

    // No `onCancel` at all on the zero-workspace screen. Claiming the press
    // there swallowed Escape window-wide and dismissed nothing.
    expect(escape().defaultPrevented).toBe(false);
  });

  it("submits the worktree field as typed — what blank means is the domain's rule", async () => {
    await mount(false);
    type(worktreeInput(), "  /base/worktrees  ");
    await act(async () => button("Create project").click());
    expect(created[0].worktreeBaseDir).toBe("  /base/worktrees  ");
  });

  it("clears the field via the inline ✕", async () => {
    await mount(false);
    type(worktreeInput(), "/base/worktrees");
    expect(clearBtn()).not.toBeNull();

    act(() => present(clearBtn(), "Clear button").click());
    expect(worktreeInput().value).toBe("");
    await act(async () => button("Create project").click());
    expect(created[0].worktreeBaseDir).toBe("");
  });

  it("submits a Git project with a whitespace-only worktree field", async () => {
    // The isolation question belonged to the batch this form used to spawn.
    // Nothing runs at create time now, so a blank path in a git repo is just a
    // blank path — the "+ Team" dialog asks where a team works, and it can
    // answer for the team it is actually making.
    await mount(true);
    type(worktreeInput(), "   ");
    await act(async () => button("Create project").click());
    expect(created).toEqual([{ name: "Mi Pad", folders: ["/repo"], worktreeBaseDir: "   " }]);
    expect(document.body.textContent).not.toContain("No worktree isolation");
  });

  it("does not expose a setup command field", async () => {
    await mount(false);
    const setupInput = () =>
      document.querySelector('input[aria-label="Worktree setup command"]');
    expect(setupInput()).toBeNull();

    type(worktreeInput(), "/wt");
    expect(setupInput()).toBeNull();
    await act(async () => button("Create project").click());
    expect(created[0].worktreeBaseDir).toBe("/wt");
  });
});
