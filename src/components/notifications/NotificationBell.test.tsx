// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import {
  createNotificationCenter,
  type NotificationCenter,
  type NotifyInput,
} from "../../app/testing";
import type { NeedsYouRow } from "../../presentation/needsYouView";
import { NotificationBell } from "./NotificationBell";
import { present } from "@keepdeck/plugin-api/testing";

vi.mock("../../ipc/notify", () => ({
  sendSystemNotification: vi.fn(async () => true),
  ensureNotificationPermission: vi.fn(() => Promise.resolve(true)),
}));

const paneSource = {
  type: "pane",
  workspace: { id: "ws-1", instance: createWorkspaceInstance() },
  paneId: "p-1",
} as const;

describe("NotificationBell", () => {
  let root: Root;
  let center: NotificationCenter;
  const onOpen = vi.fn(() => true);
  const onOpenRow = vi.fn();
  const notify = (input: NotifyInput) => {
    void center.notify(input);
  };
  const mount = (rows: readonly NeedsYouRow[], feedOn = true) =>
    act(() => {
      root.render(
        createElement(NotificationBell, {
          needsYou: { rows, onOpen: onOpenRow },
          notifications: feedOn ? { center, onOpen, places: { workspaces: [], onScreen: null } } : null,
        }),
      );
    });

  beforeEach(() => {
    center = createNotificationCenter();
    onOpen.mockClear();
    onOpenRow.mockClear();
    document.body.innerHTML = "<div id='host'></div>";
    root = createRoot(present(document.getElementById("host"), "the #host element"));
    mount([]);
  });

  afterEach(() => {
    act(() => root.unmount());
  });

  const bellButton = () =>
    present(document.querySelector<HTMLButtonElement>(".bell__button"), "the .bell__button element");

  it("shows no badge when everything is read, counts unread otherwise", () => {
    expect(document.querySelector(".bell__badge")).toBeNull();
    act(() => {
      notify({ title: "one", source: paneSource });
      notify({ title: "two", source: { type: "app" } });
    });
    const badge = document.querySelector(".bell__badge");
    expect(badge?.textContent).toBe("2");
    // The house corner count, in the tone of something waiting to be read.
    expect(badge?.className).toBe("kd-count-badge kd-count-badge--alert bell__badge");
  });

  it("says whether its panel is open, and names its unread count", () => {
    // A disclosure, not a menu: it reveals plain content, so it reports an
    // open state and claims no popup role. Worth holding down — the shared
    // Button used to tie `aria-expanded` to having a popup, which would have
    // dropped this silently when the bell adopted it.
    expect(bellButton().getAttribute("aria-expanded")).toBe("false");
    expect(bellButton().getAttribute("aria-haspopup")).toBeNull();
    act(() => bellButton().click());
    expect(bellButton().getAttribute("aria-expanded")).toBe("true");
    act(() => notify({ title: "one", source: paneSource }));
    expect(bellButton().getAttribute("aria-label")).toBe(
      "Notifications (1 unread)",
    );
  });

  it("opens an empty panel with the empty state", () => {
    act(() => bellButton().click());
    expect(document.querySelector(".bell__empty")?.textContent).toBe(
      "Nothing yet",
    );
  });

  it("lists notifications newest first with title, body and severity", () => {
    act(() => {
      notify({ title: "first", body: "b1", source: paneSource });
      notify({
        title: "second",
        severity: "error",
        source: { type: "app" },
      });
    });
    act(() => bellButton().click());
    const titles = [...document.querySelectorAll(".bell__item-title")].map(
      (el) => el.textContent,
    );
    expect(titles).toEqual(["second", "first"]);
    expect(document.querySelector(".bell__dot--error")).not.toBeNull();
    expect(document.querySelector(".bell__body")?.textContent).toBe("b1");
  });

  it("uses one leading slot without ornamenting routine info", () => {
    act(() => {
      notify({ title: "badge", icon: "💎", source: { type: "app" } });
      notify({ title: "plain", source: { type: "app" } });
      notify({
        title: "warning",
        severity: "warning",
        source: { type: "app" },
      });
    });
    act(() => bellButton().click());
    const items = [...document.querySelectorAll(".bell__item")];
    expect(document.querySelectorAll(".bell__leading")).toHaveLength(3);
    const badge = present(items.find((item) => item.textContent?.includes("badge")), "the matching notification item");
    expect(badge.querySelector(".bell__icon")?.textContent).toBe("💎");
    expect(badge.querySelector(".bell__dot")).toBeNull();
    const plain = present(items.find((item) => item.textContent?.includes("plain")), "the matching notification item");
    expect(plain.querySelector(".bell__icon")).toBeNull();
    expect(plain.querySelector(".bell__dot")).toBeNull();
    expect(plain.querySelector(".bell__leading")?.childElementCount).toBe(0);
    const warning = present(items.find((item) =>
      item.textContent?.includes("warning"),
    ), "the matching notification item");
    expect(warning.querySelector(".bell__dot--warning")).not.toBeNull();
  });

  it("draws a task's line part by part, and holds all of it in the app's own tip", () => {
    vi.useFakeTimers();
    try {
      act(() => {
        notify({
          title: "task-12 moved to Blocked",
          source: { type: "tasks", workspace: paneSource.workspace, taskId: "task-12" },
          task: { team: "web", who: "impl-1", what: "moved task-12 to Blocked", title: "Draft", status: "blocked" },
        });
      });
      act(() => bellButton().click());
      const item = present(document.querySelector<HTMLElement>(".bell__item"), "the task's line");
      expect(item.querySelector(".bell__first")?.textContent).toBe("web, impl-1");
      expect(item.querySelector(".bell__who")?.textContent).toBe("impl-1");
      expect(item.querySelector(".bell__body")?.textContent).toBe("moved task-12 to Blocked · Draft");
      expect(item.querySelector(".bell__leading .status-ring")).not.toBeNull();
      expect(document.querySelector(".bell__list [title]")).toBeNull();
      act(() => {
        item.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
        vi.advanceTimersByTime(1_000);
      });
      expect([...document.querySelectorAll(".kd-tip .kd-tip__line")].map((line) => line.textContent)).toEqual(["web, impl-1", "moved task-12 to Blocked", "Draft", "now"]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("stamps entries with the exact time today, the plain date when older", () => {
    vi.useFakeTimers();
    // An entry from the 15th, read from the 19th: older than today.
    vi.setSystemTime(new Date(2026, 7, 15, 12, 0));
    try {
      act(() => {
        notify({ title: "older", source: paneSource });
      });
      vi.setSystemTime(new Date(2026, 7, 19, 12, 0));
      act(() => {
        notify({ title: "today", source: paneSource });
      });
      act(() => bellButton().click());
      // Newest first: today's entry leads with its clock time.
      const ages = [
        ...document.querySelectorAll<HTMLElement>(".bell__age"),
      ].map((el) => el.textContent);
      expect(ages).toEqual(["12:00", "15.08"]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("clicking an entry marks it read, closes the panel and navigates", () => {
    act(() => {
      notify({ title: "crash", source: paneSource });
    });
    act(() => bellButton().click());
    act(() => {
      present(document.querySelector<HTMLButtonElement>(".bell__item"), "the .bell__item element").click();
    });
    expect(onOpen).toHaveBeenCalledWith(
      expect.objectContaining({ title: "crash", source: paneSource }),
    );
    expect(document.querySelector(".bell__panel")).toBeNull();
    expect(document.querySelector(".bell__badge")).toBeNull(); // read
  });

  it("an entry that could not be opened stays unread", () => {
    onOpen.mockReturnValueOnce(false);
    act(() => {
      notify({ title: "crash", source: paneSource });
    });
    act(() => bellButton().click());
    act(() => present(document.querySelector<HTMLButtonElement>(".bell__item"), "the entry").click());
    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(document.querySelector(".bell__badge")?.textContent).toBe("1");
  });

  it("mark-all-read clears the badge but keeps history clearable", () => {
    act(() => {
      notify({ title: "a", source: paneSource });
      notify({ title: "b", source: paneSource });
    });
    act(() => bellButton().click());
    act(() => {
      present(document.querySelector<HTMLButtonElement>(".bell__mark-read"), "the .bell__mark-read element").click();
    });
    expect(document.querySelector(".bell__badge")).toBeNull();
    expect(document.querySelector(".bell__mark-read")).toBeNull();
    expect(document.querySelector(".bell__clear-all")).not.toBeNull();
    // The list itself stays — history, not an inbox purge.
    expect(document.querySelectorAll(".bell__item")).toHaveLength(2);
  });

  it("clear-all empties history without closing the panel", () => {
    act(() => {
      notify({ title: "a", source: paneSource });
      notify({ title: "b", source: paneSource });
    });
    act(() => bellButton().click());
    const clearButton =
      present(document.querySelector<HTMLButtonElement>(".bell__clear-all"), "the .bell__clear-all element");
    clearButton.focus();
    expect(document.activeElement).toBe(clearButton);
    act(() => {
      clearButton.click();
    });
    expect(document.querySelector(".bell__panel")).not.toBeNull();
    const empty = document.querySelector(".bell__empty");
    expect(empty?.textContent).toBe("Nothing yet");
    expect(empty?.getAttribute("role")).toBe("status");
    expect(empty?.getAttribute("aria-live")).toBe("polite");
    expect(document.activeElement).toBe(bellButton());
    expect(document.querySelector(".bell__badge")).toBeNull();
    expect(document.querySelector(".bell__actions")).toBeNull();
    expect(onOpen).not.toHaveBeenCalled();
  });

  it("a second press on the bell button closes the panel exactly once", () => {
    act(() => bellButton().click());
    expect(document.querySelector(".bell__panel")).not.toBeNull();
    // The button lives INSIDE the light-dismiss root: its pointerdown must
    // not race the onClick toggle into a close-then-reopen.
    act(() => {
      bellButton().dispatchEvent(
        new PointerEvent("pointerdown", { bubbles: true }),
      );
      bellButton().click();
    });
    expect(document.querySelector(".bell__panel")).toBeNull();
  });

  it("Escape and an outside press both dismiss the panel", () => {
    act(() => bellButton().click());
    expect(document.querySelector(".bell__panel")).not.toBeNull();
    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    });
    expect(document.querySelector(".bell__panel")).toBeNull();

    act(() => bellButton().click());
    act(() => {
      document.body.dispatchEvent(
        new PointerEvent("pointerdown", { bubbles: true }),
      );
    });
    expect(document.querySelector(".bell__panel")).toBeNull();
  });

  describe("who needs you", () => {
    const row = (paneId: string, tone: NeedsYouRow["tone"]): NeedsYouRow => ({
      wsId: "ws-1",
      paneId,
      tone,
      title: `agent ${paneId}`,
      about: "ws-1 · team",
      tip: null,
      label: tone === "failed" ? "Rate limited" : "Needs approval",
      since: Date.now(),
    });

    it("stays a bell counting unread notifications — waiting agents are in its panel", () => {
      mount([row("p1", "waiting")], true);
      expect(bellButton().querySelector("svg")).not.toBeNull();
      expect(bellButton().querySelector(".bell__badge")).toBeNull();
      expect(bellButton().getAttribute("aria-label")).toBe("Notifications");
    });

    it("lists the blocked agents above the feed; a click brings one forward", () => {
      act(() => notify({ title: "older news", source: paneSource }));
      mount([row("p1", "failed")]);
      act(() => bellButton().click());
      const sections = [...document.querySelectorAll(".bell__section")].map((el) =>
        el.getAttribute("aria-label"),
      );
      expect(sections).toEqual(["Needs you", "Notifications"]);
      // The class that keeps this section from shrinking under a long feed
      // (notifications.css) — without it the feed's head covers these rows.
      expect(
        document.querySelector(".bell__section--needs")?.getAttribute("aria-label"),
      ).toBe("Needs you");
      const item = present(document.querySelector<HTMLButtonElement>(
        ".bell__list--needs .bell__item",
      ), "the .bell__list--needs .bell__item element");
      expect(item.textContent).toContain("agent p1");
      expect(item.textContent).toContain("Rate limited · ws-1 · team");
      act(() => item.click());
      expect(onOpenRow).toHaveBeenCalledWith(expect.objectContaining({ paneId: "p1" }));
      expect(document.querySelector(".bell__panel")).toBeNull();
    });

    it("a row on a task says its title in a tip, and one on none has no tip", () => {
      vi.useFakeTimers();
      try {
        mount([{ ...row("p1", "waiting"), about: "task-7 · ws-1", tip: ["task-7 · In progress · Fix it"] }, row("p2", "waiting")]);
        act(() => bellButton().click());
        const [on, off] = [...document.querySelectorAll(".bell__list--needs .bell__row")];
        const rest = (anchor: Element) => act(() => {
          anchor.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
          vi.advanceTimersByTime(2_000);
        });
        rest(off);
        expect(document.querySelector(".kd-tip")).toBeNull();
        rest(on);
        expect(document.querySelector(".kd-tip")?.textContent).toBe("task-7 · In progress · Fix it");
      } finally {
        vi.useRealTimers();
      }
    });

    it("ages the rows from the moment the panel opened, not on every render", () => {
      vi.useFakeTimers();
      try {
        vi.setSystemTime(new Date(2026, 7, 19, 12, 0));
        const blocked = { ...row("p1", "waiting"), since: Date.now() - 4 * 60_000 };
        mount([blocked]);
        act(() => bellButton().click());
        const age = () => document.querySelector(".bell__list--needs .bell__age")?.textContent;
        expect(age()).toBe("4m");
        // An hour later something re-renders the open panel: the ages hold.
        vi.setSystemTime(new Date(2026, 7, 19, 13, 0));
        act(() => notify({ title: "news", source: paneSource }));
        expect(age()).toBe("4m");
        // Reopened, it reads the clock again.
        act(() => bellButton().click());
        act(() => bellButton().click());
        expect(age()).toBe("1h");
      } finally {
        vi.useRealTimers();
      }
    });

    it("is not there with the notification list off, however many agents wait", () => {
      mount([row("p1", "waiting")], false);
      expect(document.querySelector(".bell")).toBeNull();
      // Turned back on after being opened, it does not come back open.
      mount([row("p1", "waiting")], true);
      act(() => bellButton().click());
      mount([row("p1", "waiting")], false);
      mount([row("p1", "waiting")], true);
      expect(document.querySelector(".bell__panel")).toBeNull();
    });
  });
});
