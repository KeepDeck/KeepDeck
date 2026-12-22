// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useInlineRename, type InlineRename } from "./useInlineRename";
import { inertBackground } from "./inertBackground";
import { present } from "@keepdeck/plugin-api/testing";

let api: InlineRename;
let commit: ReturnType<typeof vi.fn>;

function Probe() {
  api = useInlineRename(commit as (key: string, name: string) => void);
  return null;
}

/** A stand-in for the rename input, inside the app tree rather than beside
 * it — which is what decides whether a modal layer covers it. */
function field(): HTMLElement {
  return present(document.getElementById("host"), "the host element");
}

describe("useInlineRename", () => {
  let root: Root;

  beforeEach(() => {
    commit = vi.fn();
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the host element"));
    act(() => root.render(createElement(Probe)));
  });
  afterEach(() => {
    act(() => root.unmount());
  });

  it("start seeds the draft with the current name", () => {
    act(() => api.start("ws-1", "my-api"));
    expect(api.editing).toBe("ws-1");
    expect(api.inputProps.value).toBe("my-api");
  });

  it("Enter commits the trimmed draft against the edited key and leaves edit mode", () => {
    act(() => api.start("ws-1", "old"));
    act(() => api.inputProps.onChange({ target: { value: "  new name  " } }));
    act(() => api.inputProps.onKeyDown({ key: "Enter" }));
    // With the name the edit began from: "unchanged" is measured from there.
    expect(commit).toHaveBeenCalledWith("ws-1", "new name", "old");
    expect(api.editing).toBeNull();
  });

  it("opened again on a name refused, it is still an edit of the one the subject has", () => {
    act(() => api.start("ws-1", "too long", "old"));
    expect(api.inputProps.value).toBe("too long");
    act(() => api.inputProps.onKeyDown({ key: "Enter" }));
    expect(commit).toHaveBeenCalledWith("ws-1", "too long", "old");
  });

  it("a refused name left as it is is sent no more by leaving the field, which stays open; changed, it is", () => {
    act(() => api.start("ws-1", "too long", "old"));
    act(() => api.inputProps.onBlur({ currentTarget: field() }));
    expect(commit).not.toHaveBeenCalled();
    expect(api.editing).toBe("ws-1");
    act(() => api.inputProps.onChange({ target: { value: "short" } }));
    act(() => api.inputProps.onBlur({ currentTarget: field() }));
    expect(commit.mock.calls).toEqual([["ws-1", "short", "old"]]);
    expect(api.editing).toBeNull();
  });

  it("takes the keyboard as it opens, but not back from a field the person went on to", () => {
    const elsewhere = document.body.appendChild(document.createElement("textarea"));
    elsewhere.focus();
    act(() => api.start("ws-1", "old"));
    expect(api.focus).toBeGreaterThan(0);
    act(() => api.start("ws-1", "too long", "old"));
    expect(api.focus).toBe(0);
    elsewhere.blur();
    act(() => api.start("ws-1", "too long", "old"));
    expect(api.focus).toBeGreaterThan(0);
  });

  it("asked for again while it is open, it takes the keyboard and keeps what is typed", () => {
    act(() => api.start("ws-1", "too long", "old"));
    const before = api.focus;
    act(() => api.start("ws-1", "old"));
    expect(api.inputProps.value).toBe("too long");
    expect(api.focus).toBeGreaterThan(before);
  });

  it("does not commit on a composing IME's Enter, and keeps its Escape from the layers around it", () => {
    act(() => api.start("ws-1", "old"));
    // As a browser's event has them: on its prototype, not its own.
    const native = (fields: { isComposing: boolean; keyCode: number }): typeof fields => Object.create(fields);
    for (const nativeEvent of [native({ isComposing: true, keyCode: 13 }), native({ isComposing: false, keyCode: 229 })]) {
      act(() => api.inputProps.onKeyDown({ key: "Enter", nativeEvent }));
      expect(commit).not.toHaveBeenCalled();
      expect(api.editing).toBe("ws-1");
    }
    const stopPropagation = vi.fn();
    act(() => api.inputProps.onKeyDown({ key: "Escape", stopPropagation }));
    expect(stopPropagation).toHaveBeenCalled();
    expect(api.editing).toBeNull();
  });

  it("an emptied draft still commits — empty means reset-to-auto, not keep-old", () => {
    // The two hand-rolled widgets disagreed here: the pane reset, the rail
    // silently kept the old name. The contract is committed once, in the hook.
    act(() => api.start("ws-1", "old"));
    act(() => api.inputProps.onChange({ target: { value: "   " } }));
    act(() => api.inputProps.onBlur({ currentTarget: field() }));
    expect(commit).toHaveBeenCalledWith("ws-1", "", "old");
  });

  it("Escape cancels without committing", () => {
    act(() => api.start("ws-1", "old"));
    act(() => api.inputProps.onChange({ target: { value: "typed" } }));
    act(() => api.inputProps.onKeyDown({ key: "Escape" }));
    expect(commit).not.toHaveBeenCalled();
    expect(api.editing).toBeNull();
  });

  it("blur commits exactly once; a later blur without an edit session is a no-op", () => {
    act(() => api.start("ws-1", "old"));
    act(() => api.inputProps.onBlur({ currentTarget: field() }));
    act(() => api.inputProps.onBlur({ currentTarget: field() }));
    expect(commit).toHaveBeenCalledTimes(1);
  });

  it("a modal layer taking the keyboard cancels the rename instead of writing it", () => {
    const input = field();
    act(() => api.start("ws-1", "old"));
    act(() => api.inputProps.onChange({ target: { value: "half typed" } }));

    const layer = document.createElement("div");
    document.body.appendChild(layer);
    const release = inertBackground(layer);
    act(() => api.inputProps.onBlur({ currentTarget: input }));
    release();

    // Opening a dialog blurs the field through `inert`. Reading that as "the
    // user finished typing" wrote a half-entered name; losing the draft is
    // recoverable, silently renaming an agent is not.
    expect(commit).not.toHaveBeenCalled();
    expect(api.editing).toBeNull();
  });
});
