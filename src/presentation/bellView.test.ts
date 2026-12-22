import { describe, expect, it } from "vitest";
import type { Notification, TaskLine } from "../domain/notifications";
import { createWorkspaceInstance } from "../domain/workspaceInstance";
import { bellRow, type BellPlaces } from "./bellView";

const here = { id: "ws-1", instance: createWorkspaceInstance(), name: "KeepDeck" };
const site = { id: "ws-2", instance: createWorkspaceInstance(), name: "Site" };
const places: BellPlaces = { workspaces: [here, site], onScreen: "ws-1" };
const NOW = Date.UTC(2026, 11, 22, 12, 0);
const LINE: TaskLine = { team: "web", who: "impl-1", what: "moved task-12 to Blocked", title: "Draft", status: "blocked" };

const said = (over: Partial<Notification>): Notification => ({ id: "ntf-1", title: "Title", severity: "info", source: { type: "app" }, at: NOW - 5 * 60_000, ...over });
const ofTask = (task: Partial<TaskLine> = {}, over: Partial<Notification> = {}, workspace = here) =>
  said({ severity: "warning", source: { type: "tasks", workspace: { id: workspace.id, instance: workspace.instance }, taskId: "task-12" }, task: { ...LINE, ...task }, ...over });

describe("a line of the bell", () => {
  it("about a task says its team and who, then what and the title, with the status it came to", () => {
    const row = bellRow(ofTask(), places, NOW);
    expect(row.first).toEqual({ text: "web, ", who: "impl-1" });
    expect(row.second).toEqual({ what: "moved task-12 to Blocked", text: " · Draft" });
    expect(row.sign).toMatchObject({ kind: "ring", ring: { barred: true, decorative: true } });
    // The tip has all of it whole, and the workspace always.
    expect(row.tip).toEqual(["KeepDeck · web, impl-1", "moved task-12 to Blocked", "Draft", "5m ago"]);
  });

  it("names the workspace only when it is not the one on screen, and not one that is gone", () => {
    expect(bellRow(ofTask({}, {}, site), places, NOW).first).toEqual({ text: "Site · web, ", who: "impl-1" });
    // The same id, another lifetime.
    const gone = bellRow(ofTask({}, {}, { ...site, instance: createWorkspaceInstance() }), places, NOW);
    expect(gone.first.text).toBe("web, ");
    expect(gone.tip[0]).toBe("web, impl-1");
  });

  it("of a change withdrawn has a dot: there is no status to show — and with no team begins with who", () => {
    const row = bellRow(ofTask({ team: null, who: "you", status: null }), places, NOW);
    expect(row.sign).toEqual({ kind: "dot", tone: "warning" });
    expect(row.first).toEqual({ text: "", who: "you" });
  });

  it("about anything else is its title and body, after its emoji or a dot for what is not routine", () => {
    const badge = bellRow(said({ icon: "💎", severity: "warning", body: "Ten days in a row" }), places, NOW);
    expect(badge.sign).toEqual({ kind: "icon", icon: "💎" });
    expect(badge.first).toEqual({ text: "Title", who: null });
    expect(badge.second).toEqual({ what: null, text: "Ten days in a row" });
    expect(badge.tip).toEqual(["Title", "Ten days in a row", "5m ago"]);
    expect(bellRow(said({ severity: "error" }), places, NOW).sign).toEqual({ kind: "dot", tone: "error" });
    const plain = bellRow(said({ readAt: NOW }), places, NOW);
    expect([plain.sign, plain.second, plain.unread]).toEqual([null, null, false]);
    expect(plain.tip).toEqual(["Title", "5m ago"]);
  });
});
