import { describe, expect, it } from "vitest";
import { tasksKey } from "./keys";

describe("the keys of the Tasks window", () => {
  const cmd = { code: "KeyF", shiftKey: false, altKey: false, ctrlKey: false, metaKey: true };
  it("finds by ⌘ and the F key, whatever letter the layout has on it, with nothing else held", () => {
    expect(tasksKey(cmd)).toBe("find");
    expect(tasksKey({ ...cmd, metaKey: false })).toBeNull();
    expect(tasksKey({ ...cmd, shiftKey: true })).toBeNull();
    // ⌃⌘F is the system's full screen.
    expect(tasksKey({ ...cmd, ctrlKey: true })).toBeNull();
    expect(tasksKey({ ...cmd, code: "KeyG" })).toBeNull();
    expect(tasksKey({ ...cmd, code: "KeyK" })).toBe("spotlight");
    expect(tasksKey({ ...cmd, code: "KeyK", shiftKey: true })).toBeNull();
  });
});
