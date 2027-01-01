// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { WorkspaceForm } from "./WorkspaceForm";
import type { NewWorkspaceDraft } from "../../app/applicationController";
import type { WorkspaceSave } from "../../app/useWorkspaceCreation";
import { present } from "@keepdeck/plugin-api/testing";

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

  const render = async (props: Partial<Parameters<typeof WorkspaceForm>[0]> = {}) =>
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
          inspectDir: async () => ({ isRepo: false, branch: null }),
          ...props,
        }),
      ),
    );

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

  it("submits a name without folders after the folder picker is canceled", async () => {
    await render({ pickFolder: async () => null });
    expect(nameInput().value).toBe("");
    type(nameInput(), "   ");
    expect(button("Create project").disabled).toBe(true);
    submit();
    expect(created).toHaveLength(0);

    type(nameInput(), "Mi Pad");
    await act(async () => button("Add folder…").click());
    expect(button("Create project").disabled).toBe(false);
    await act(async () => button("Create project").click());
    expect(created).toEqual([{ name: "Mi Pad", folders: [] }]);
  });

  it("submits one named project with the selected paths in order", async () => {
    const paths = ["/repo/kernel", "/repo/k0"];
    const choices = [...paths];
    await render({ pickFolder: async () => choices.shift() ?? null, onCancel: vi.fn() });
    type(nameInput(), "Mi Pad");
    while (choices.length) await act(async () => button("Add folder…").click());
    await act(async () => button("Create project").click());
    expect(created).toEqual([{ name: "Mi Pad", folders: paths }]);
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
});
