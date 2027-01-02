// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createProjectInstance } from "../../domain/projectInstance";
import type { NotificationProject } from "../../domain/notifications";
import { createNotificationCenter, type NotificationCenter } from "../notificationCenter";
import { setWindowFocusForTest } from "../windowFocus";
import { useBoardSeen } from "./useBoardSeen";

const project1: NotificationProject = { id: "ws-1", instance: createProjectInstance() };
const project2: NotificationProject = { id: "ws-2", instance: createProjectInstance() };

let host: HTMLDivElement;
let root: Root;
let center: NotificationCenter;

beforeEach(() => {
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  center = createNotificationCenter();
  setWindowFocusForTest(true);
});
afterEach(() => {
  act(() => root.unmount());
  setWindowFocusForTest(true);
});

const taskEvent = (project: NotificationProject, taskId: string) =>
  center.notify({ title: `${taskId} moved`, source: { type: "tasks", project, taskId }, tag: `tasks:${project.id}:${taskId}` });

function Probe({ shown }: { shown: NotificationProject | null }) {
  useBoardSeen(shown, center.markNotificationsReadWhere);
  return null;
}
const show = (shown: NotificationProject | null) => act(() => root.render(createElement(Probe, { shown })));
const unread = () => center.getNotifications().filter((n) => n.readAt === undefined).map((n) => n.title);

describe("useBoardSeen", () => {
  it("boards coming on screen read their project's task notifications — and only those", () => {
    taskEvent(project1, "task-1");
    taskEvent(project2, "task-2");
    center.notify({ title: "pane", source: { type: "pane", project: project1, paneId: "pane-1" } });
    show(null);
    expect(unread()).toEqual(["pane", "task-2 moved", "task-1 moved"]);
    show(project1);
    expect(unread()).toEqual(["pane", "task-2 moved"]);
  });

  it("another project's boards taking their place read that project's too", () => {
    taskEvent(project1, "task-1");
    taskEvent(project2, "task-2");
    show(project1);
    show(project2);
    expect(unread()).toEqual([]);
  });

  it("moves that landed while the person was away go read when they come back to the board still up", () => {
    show(project1);
    act(() => setWindowFocusForTest(false));
    taskEvent(project1, "task-1");
    // Away: the board is up but nobody is looking — it stays news.
    expect(unread()).toEqual(["task-1 moved"]);
    act(() => setWindowFocusForTest(true));
    expect(unread()).toEqual([]);
  });

  it("an unfocused window shows the person nothing, even with the board up", () => {
    setWindowFocusForTest(false);
    taskEvent(project1, "task-1");
    show(project1);
    expect(unread()).toEqual(["task-1 moved"]);
  });

  it("a board re-made under the same id is another lifetime: its old entries are not this one's", () => {
    const stale = { id: "ws-1", instance: createProjectInstance() };
    taskEvent(stale, "task-1");
    show(project1);
    expect(unread()).toEqual(["task-1 moved"]);
  });
});
