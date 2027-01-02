import { describe, expect, it } from "vitest";
import type { Project } from "../domain/deck";
import { createProjectInstance } from "../domain/projectInstance";
import { deckPresence } from "./deckPresence";

const project = (id: string): Project => ({
  id,
  instance: createProjectInstance(),
  name: id,
  folders: [{ id: "root", path: `/repo/${id}` }],
  worktreeBaseDir: null,
  panes: [],
});

describe("deckPresence", () => {
  it("shows Welcome on an empty deck before confirmation", () => {
    expect(deckPresence([], false).welcome).toBe(true);
    expect(deckPresence([project("ws-1")], false).welcome).toBe(false);
  });

  it("keeps New Project on the welcome form until the first creation is confirmed", () => {
    expect(deckPresence([], false).newProject).toBe("welcome");
    expect(deckPresence([project("ws-1")], false, true).newProject).toBe("welcome");
    expect(deckPresence([project("ws-1")], false).newProject).toBe("form");
  });

  it("says when every project is archived — and only then", () => {
    const put = (w: Project): Project => ({ ...w, archived: { at: "2026-11-16T00:00:00.000Z", phase: "archived" } });
    expect(deckPresence([put(project("ws-1")), put(project("ws-2"))], false).allArchived).toBe(true);
    expect(deckPresence([put(project("ws-1")), project("ws-2")], false).allArchived).toBe(false);
    // No project at all is the welcome screen, not an archive.
    expect(deckPresence([], false).allArchived).toBe(false);
    // And New Project still opens the form over it.
    expect(deckPresence([put(project("ws-1"))], true)).toMatchObject({ welcome: false, newProject: "form", formOpen: true });
  });

  it("puts the create form on screen only when asked for and over a deck", () => {
    expect(deckPresence([project("ws-1")], true).formOpen).toBe(true);
    expect(deckPresence([project("ws-1")], false).formOpen).toBe(false);
    // Asked for with no project — the last one closed under it: the
    // welcome screen is the way in, and no form paints over it. The layering
    // reads this fact, so a form that is not there is not a modal layer.
    expect(deckPresence([], true).formOpen).toBe(false);
  });
});
