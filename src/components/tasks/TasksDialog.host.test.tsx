// @vitest-environment happy-dom
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { act, createElement, useEffect, useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { installResizeObserver, pinListViewport } from "@keepdeck/ui-kit/virtualGeometry.test-support";
import { present } from "@keepdeck/plugin-api/testing";
import type { ApplicationUi } from "../../app/applicationController";
import type { ArtifactMetaRow } from "../../app/artifacts/registryRead";
import { useBoardFolds } from "../../app/tasks/useBoardFolds";
import { useRecentTasks } from "../../app/tasks/useRecentTasks";
import { useDeck } from "../../app/useDeck";
import type { WriteSource } from "../../domain/lifecycle";
import type { Notification } from "../../domain/notifications";
import type { Asker } from "../../ipc/generated/shell/Asker";
import type { Op } from "../../ipc/generated/tasks/Op";
import { focusAfter, type TaskFocus } from "../../presentation/tasks";
import { startDeck, type Deck } from "../../testing/host/deck";
import { useHost } from "../../testing/host/host";
import { renderInPage } from "../../testing/host/page";

/**
 * The Tasks dialog over the boards' machines themselves, on the host: the
 * cases whose board no published example holds — work parked, blocked or
 * cancelled, a task someone holds, a long list moved by hand. The board is
 * made through `tasks_intent` as the person makes it; what the dialog shows
 * of it, and what a drag asks, the machine answers.
 */
describe("the Tasks dialog, on the host", () => {
  const host = useHost();
  let deck: Deck | null = null;
  let unmount: (() => void) | null = null;
  const restores: (() => void)[] = [];

  afterEach(() => {
    unmount?.();
    unmount = null;
    deck?.dispose();
    deck = null;
    for (const restore of restores.splice(0)) restore();
  });

  const rowTitles = () => Array.from(document.querySelectorAll(".tasks__list .tasks__row-title")).map((t) => t.textContent);
  const rowOpen = (title: string) =>
    present(Array.from(document.querySelectorAll<HTMLButtonElement>(".tasks__row .tasks__row-open")).find((c) => c.querySelector(".tasks__row-title")?.textContent === title), `row "${title}"`);
  const headings = () => Array.from(document.querySelectorAll<HTMLElement>(".tasks__list-item .tasks__group"));
  const groupHeading = (label: string) => present(headings().find((h) => h.querySelector(".tasks__group-label")?.textContent === label), `group "${label}"`);
  /** A group's count, or nothing while the group is not drawn. */
  const countOf = (label: string) =>
    headings().find((h) => h.querySelector(".tasks__group-label")?.textContent === label)?.querySelector(".tasks__group-count")?.textContent;
  const pointerAt = (type: string, target: EventTarget, x: number, y: number) =>
    target.dispatchEvent(new MouseEvent(type, { bubbles: true, clientX: x, clientY: y, button: 0 }));
  const flush = () => act(async () => {});
  /** Waits until `ok` holds of what the dialog shows. What the boards
   * publish meanwhile re-renders it inside the wait, as an act. */
  const shownOnce = (label: string, ok: () => boolean) => act(() => host().until(label, ok));

  /** Waits until `ok` holds of what the dialog shows of a door's answer: a
   * state set on it is drawn as an act ends, so each look is an act's own. */
  const answered = (label: string, ok: () => boolean) =>
    host().until(label, async () => {
      await flush();
      return ok();
    });

  /** A deck with the lead's team up and the boards on; `ask` asks the board
   * as the person does. */
  async function board() {
    const d = (deck = await startDeck(host()));
    const { ws, paneId } = await d.agentUp();
    const teamId = present(d.pane(paneId).team, "the lead's team").teamId;
    await d.tasksOn();
    const { tasksIntent } = await import("../../ipc/tasks");
    const person: WriteSource = { workspace: ws.id };
    const user: Asker = { kind: "user" };
    const ask = async (op: Op) => {
      const asked = await tasksIntent(person, user, ["lead"], op);
      if (asked.kind !== "applied") throw new Error(`not applied: ${JSON.stringify(asked)}`);
      const made = asked.tasks[0]?.task;
      if (!made) throw new Error("the board named no task");
      return made;
    };
    let uids = 0;
    const make = (title: string, extra: Partial<Extract<Op, { kind: "create" }>["task"]> = {}) =>
      ask({ kind: "create", task: { teamId, title, ...extra }, uid: `uid-host-${++uids}` });
    /** Asks the board as the team's lead does, from its pane. */
    const leadAsks = async (op: Op) => {
      const seat = present(d.pane(paneId).team, "the lead's team");
      const asked = await tasksIntent({ workspace: ws.id, team: teamId, pane: paneId }, { kind: "agent", seat: { address: seat.role, roleId: seat.roleId }, teamId }, [seat.role], op);
      if (asked.kind !== "applied") throw new Error(`not applied: ${JSON.stringify(asked)}`);
    };
    return { d, wsId: ws.id, make, ask, leadAsks };
  }

  /** The deck's own words wait until a new terminal's program reads, and a
   * person's do not: waits until the first of them, the line that says mail
   * is waiting, is through. */
  const deckTypes = (d: Deck, paneId: string) => host().until("the terminal takes what the deck types", () => d.output(paneId).includes("mail.inbox tool"));

  /** The session index as it stands, no scan of it due; a transcript is its
   * first words. */
  const sessionIndex = { revision: 1, ensureFresh: () => {}, transcript: async () => ({ entries: [{ role: "user" as const, text: "What was asked first" }] }) };

  /** The page as the app's controller reaches it: Tasks alone may come up,
   * and `openTasks` hears what it is asked to show. */
  const uiOver = (openTasks: ApplicationUi["openTasks"]): ApplicationUi => {
    const nothing = () => {};
    return {
      agents: () => [],
      requestCloseAgent: nothing,
      requestDisbandTeam: nothing,
      openSettings: () => false,
      openUsage: () => false,
      tasksOffered: () => true,
      canOpenDialog: () => false,
      canOpenTasks: () => true,
      openTasks,
      setCreating: nothing,
      pushAlert: nothing,
    };
  };

  /** The dialog in the deck's page, over the boards the runtime holds, with
   * the task `taskId` open. */
  async function dialogOver(d: Deck, wsId: string, artifacts: readonly ArtifactMetaRow[] = [], taskId: string | null = null) {
    installResizeObserver();
    restores.push(pinListViewport("tasks__list", 600, 900, 34), pinListViewport("tasks__detail-body", 4000, 440, 40));
    const { TasksDialog } = await import("./TasksDialog");
    const workspace = present(d.runtime.deckStore.getSnapshot().workspaces.find((one) => one.id === wsId), "the workspace");
    unmount = await renderInPage(d, function Dialog() {
      // As the modal router keeps it: a new one each time a task is asked for.
      const [focus, setFocus] = useState<TaskFocus | null>(taskId === null ? null : { workspaceId: wsId, taskId });
      const [closed, setClosed] = useState(false);
      // Its folds are the deck's, as the app hands them.
      const inDeck = useDeck(d.runtime.deckStore);
      const boardFolds = useBoardFolds(inDeck, wsId);
      const recentTasks = useRecentTasks(inDeck, wsId);
      // The doors outside the dialog reach it as they do in the app.
      useEffect(
        () =>
          d.runtime.application.bindUi(
            uiOver((focus) => {
              if (focus) setFocus(focus);
              return true;
            }),
          ),
        [],
      );
      if (closed) return null;
      return createElement(TasksDialog, {
        tasks: d.runtime.tasks,
        workspace,
        stageTeam: null,
        target: null,
        focus,
        onFocus: (ws: string, id: string | null) => setFocus((now) => focusAfter(now, ws, id)),
        onClose: () => {},
        backTo: null,
        onBack: () => {},
        panes: {
          goTo: (ws: string, paneId: string) => {
            setClosed(true);
            d.runtime.application.showPane(ws, paneId);
          },
          typeInto: d.runtime.application.typeInto,
        },
        artifactReads: { list: async () => artifacts, versions: async () => [] },
        onOpenUrl: () => {},
        boardFolds,
        recentTasks,
        sessions: { records: inDeck.journal.records[wsId] ?? [], index: sessionIndex },
        agents: [],
      });
    });
  }

  it("stands every group: the parked and the closed work open folded, a count with no rows, and a fold opens them", async () => {
    const { d, wsId, make, ask } = await board();
    await make("Ready to go");
    await make("Parked for later", { status: "backlog" });
    const stuck = await make("Stuck on review");
    await ask({ kind: "change", id: stuck.id, changes: [{ kind: "status", to: "blocked" }] });
    const dropped = await make("Dropped");
    await ask({ kind: "change", id: dropped.id, changes: [{ kind: "status", to: "cancelled" }] });
    await dialogOver(d, wsId);
    await shownOnce("the board shown", () => rowTitles().length > 0);
    expect(headings().map((h) => h.textContent)).toEqual(["Blocked1", "Backlog1", "To do1", "In progress0", "Review0", "Done0", "Cancelled1"]);
    expect(rowTitles()).toEqual(["Stuck on review", "Ready to go"]);
    act(() => groupHeading("Cancelled").click());
    await flush();
    expect(rowTitles()).toEqual(["Stuck on review", "Ready to go", "Dropped"]);
    // The fold is the team's, in the workspace's view: what deck.json keeps.
    expect(Object.values(d.runtime.deckStore.getSnapshot().viewByWs[wsId]?.foldedGroups ?? {})).toEqual([["backlog", "done"]]);
  });

  it("folds and opens a group of the list of all teams, kept in the deck beside each team's own", async () => {
    const { d, wsId, make } = await board();
    await make("Ready to go");
    const web = await d.teamUp("web", { kind: "root" });
    await make("Parked on the site", { teamId: web, status: "backlog" });
    restores.push(pinListViewport("palette__list", 400, 640, 34));
    await dialogOver(d, wsId);
    await shownOnce("the board shown", () => rowTitles().length > 0);
    act(() => present(document.querySelector<HTMLElement>(".tasks__head-lead .dropdown__button"), "the team's field").click());
    await flush();
    act(() => present(document.querySelector<HTMLElement>(".palette__item"), "the choice's first row").click());
    await flush();
    expect(rowTitles()).toEqual(["Ready to go"]);
    act(() => groupHeading("Backlog").click());
    await flush();
    expect(rowTitles()).toEqual(["Parked on the site", "Ready to go"]);
    act(() => groupHeading("To do").click());
    await flush();
    expect(rowTitles()).toEqual(["Parked on the site"]);
    expect(d.runtime.deckStore.getSnapshot().viewByWs[wsId]?.foldedGroups).toEqual({ all: ["todo", "done", "cancelled"] });
  });

  it("a drag survives its row scrolling out of the window: the ghost stays, and the drop lands where it was let go", async () => {
    const { d, wsId, make } = await board();
    for (let i = 0; i < 60; i += 1) await make(`Task ${i}`);
    await dialogOver(d, wsId);
    await shownOnce("the long list shown", () => countOf("To do") === "60");
    act(() => void pointerAt("pointerdown", rowOpen("Task 0"), 10, 10));
    await flush();
    act(() => void pointerAt("pointermove", window, 40, 40));
    await flush();
    // Scroll the list far down: the row being dragged leaves the window.
    const list = present(document.querySelector<HTMLElement>(".tasks__list"), "the list");
    act(() => {
      list.scrollTop = 60 * 34;
      list.dispatchEvent(new Event("scroll"));
    });
    await flush();
    // The list's rows only — the ghost is a row too.
    expect(rowTitles().length).toBeGreaterThan(0);
    expect(rowTitles()).not.toContain("Task 0");
    expect(document.querySelector(".tasks__ghost .tasks__row-title")?.textContent).toBe("Task 0");
    act(() => void pointerAt("pointerover", groupHeading("Done"), 40, 300));
    act(() => void pointerAt("pointerup", groupHeading("Done"), 40, 300));
    await shownOnce("the dropped task done", () => countOf("Done") === "1");
    // Back at the top, To do counts one fewer, and Done, unfolded, holds the
    // task that was let go.
    act(() => {
      list.scrollTop = 0;
      list.dispatchEvent(new Event("scroll"));
    });
    await flush();
    expect(countOf("To do")).toBe("59");
    act(() => groupHeading("To do").click());
    await flush();
    act(() => groupHeading("Done").click());
    await flush();
    expect(rowTitles()).toEqual(["Task 0"]);
  });

  it("a row dragged onto a folded group lands there: the ghost is the row, and no group's fold moves", async () => {
    const { d, wsId, make } = await board();
    await make("Draft the skill", { assignee: "lead" });
    await make("Pooled work");
    await dialogOver(d, wsId);
    await shownOnce("the board shown", () => rowTitles().length === 2);
    act(() => void pointerAt("pointerdown", rowOpen("Draft the skill"), 10, 10));
    await flush();
    act(() => void pointerAt("pointermove", window, 40, 40));
    await flush();
    // The ghost is the list's own row: the same line, the same parts.
    expect(document.querySelector(".tasks__ghost .tasks__row .tasks__row-title")?.textContent).toBe("Draft the skill");
    expect(document.querySelector(".tasks__ghost .tasks__row .tasks__row-who")?.textContent).toBe("lead");
    expect(present(document.querySelector(".tasks__list .tasks__row"), "the dragged row").className).toContain("tasks__row--dragging");
    act(() => void pointerAt("pointerover", groupHeading("Done"), 40, 300));
    await flush();
    expect(groupHeading("Done").className).toContain("tasks__drop--over");
    const folds = () => headings().map((h) => [h.querySelector(".tasks__group-label")?.textContent, h.getAttribute("aria-expanded")]);
    const before = folds();
    // Done is folded — its heading still takes the drop.
    act(() => void pointerAt("pointerup", groupHeading("Done"), 40, 300));
    await shownOnce("the task in Done", () => countOf("Done") === "1");
    expect(document.querySelector(".tasks__ghost")).toBeNull();
    // The group it went into stays folded — a fold is the person's own act
    // — and no other group's fold moves either: a drop writes no fold.
    expect(groupHeading("Done").getAttribute("aria-expanded")).toBe("false");
    expect(folds()).toEqual(before);
    expect(rowTitles()).toEqual(["Pooled work"]);
  });

  it("tells an open card in review of its hand-in, and of the lead's acceptance without being opened again", async () => {
    const { d, wsId, make, ask, leadAsks } = await board();
    const { id } = await make("Write the notes");
    await ask({ kind: "change", id, changes: [{ kind: "status", to: "in-progress" }] });
    // A comment of the move's own millisecond would be that move's.
    const begun = Date.now();
    await host().until("a moment after the start", () => Date.now() > begun);
    await ask({ kind: "change", id, changes: [{ kind: "comment", body: "All written." }] });
    await ask({ kind: "change", id, changes: [{ kind: "status", to: "review" }] });
    await dialogOver(d, wsId, [], id);
    const line = (place: string) => document.querySelector(`${place} .tasks__hand-in`)?.textContent ?? null;
    await answered("the hand-in said in the head", () => line(".tasks__detail-head") !== null);
    expect(line(".tasks__detail-head")).toMatch(/^Handed in by you, comment 1 · /);
    await leadAsks({ kind: "change", id, changes: [{ kind: "status", to: "done" }] });
    await shownOnce("the acceptance said", () => line(".tasks__props") !== null);
    // Its closer is named under the heading.
    expect(line(".tasks__props")).toMatch(/^by you, comment 1 · .* · accepted \d+s later$/);
    expect(line(".tasks__detail-head")).toBeNull();
  });

  it("walks back through three tasks opened from one another to the link each was left by, and forward again", async () => {
    const { d, wsId, make, ask } = await board();
    const last = await make("Write the notes");
    const middle = await make("Review the notes", { blockedBy: [last.id] });
    const first = await make("The release", { kind: "epic" });
    await ask({ kind: "change", id: middle.id, changes: [{ kind: "parent", to: first.id }] });
    await dialogOver(d, wsId, [], first.id);
    const card = () => document.querySelector(".tasks__detail")?.getAttribute("aria-label");
    const link = (id: string) => document.querySelector<HTMLElement>(`.tasks__detail-body button[data-task="${id}"]`);
    const step = (name: string) => present(document.querySelector<HTMLButtonElement>(`.tasks__trail button[aria-label^="${name} · "]`), name);
    for (const id of [middle.id, last.id]) {
      await answered(`a link to ${id}`, () => link(id) !== null);
      act(() => present(link(id), id).click());
      await answered(`${id} open`, () => card() === `Task ${id}`);
    }
    for (const [to, by] of [
      [middle.id, last.id],
      [first.id, middle.id],
    ]) {
      act(() => step(`Back to ${to}`).click());
      await answered(`${to}, on the link to ${by}`, () => card() === `Task ${to}` && link(by) !== null && document.activeElement === link(by));
    }
    act(() => step(`Forward to ${middle.id}`).click());
    await answered("the middle one again", () => card() === `Task ${middle.id}`);
    expect(step(`Forward to ${last.id}`).disabled).toBe(false);
  });

  it("lists the tasks that name the open one, the newest first, opens one at the comment that does, and comes back to its row", async () => {
    const { d, wsId, make, ask } = await board();
    const contract = await make("The contract");
    const brief = await make("Read the contract", { body: `Start from ${contract.id}.` });
    const thread = await make("Ship it");
    for (const body of ["Nothing yet.", `Waits for ${contract.id}.`]) await ask({ kind: "change", id: thread.id, changes: [{ kind: "comment", body }] });
    await make("Unrelated", { body: `See ${contract.id}0.` });
    await dialogOver(d, wsId, [], contract.id);
    const tab = () => Array.from(document.querySelectorAll<HTMLButtonElement>(".tasks__link-tab")).find((one) => one.textContent === "Mentions 2");
    await answered("the mentions counted", () => tab() !== undefined);
    act(() => present(tab(), "the mentions").click());
    await flush();
    const rows = () => Array.from(document.querySelectorAll<HTMLElement>(".tasks__link-row .tasks__link-words"));
    expect(rows().map((row) => row.textContent)).toEqual(["Ship itcomment 2", "Read the contractin the brief"]);
    const row = (id: string) => document.querySelector<HTMLElement>(`.tasks__link-row button[data-task="${id}"]`);
    act(() => present(row(thread.id), "the newest").click());
    await answered("its comment", () => Array.from(document.querySelectorAll(".tasks__comment-body")).some((one) => one.textContent === `Waits for ${contract.id}.`));
    act(() => present(document.querySelector<HTMLButtonElement>('.tasks__trail button[aria-label^="Back"]'), "Back").click());
    await answered("back on the row pressed", () => row(thread.id) !== null && document.activeElement === row(thread.id));
    expect(row(brief.id)).not.toBeNull();
  });

  it("says where an open task's wait starts, past the blocker it names, and follows it as a blocker is done", async () => {
    const { d, wsId, make, ask } = await board();
    const first = await make("Check the details");
    const contract = await make("The contract", { blockedBy: [first.id] });
    const keys = await make("The keys", { blockedBy: [contract.id] });
    await dialogOver(d, wsId, [], keys.id);
    const chain = () => document.querySelector(".tasks__link-chain")?.textContent ?? null;
    await shownOnce("where the wait starts", () => chain() !== null);
    expect(chain()).toBe(`The chain starts with${first.id} · Check the details`);
    expect([...document.querySelectorAll(".tasks__link-row .tasks__row-title")].map((title) => title.textContent)).toEqual(["The contract"]);
    await ask({ kind: "change", id: first.id, changes: [{ kind: "status", to: "done" }] });
    await answered("the wait starting at the blocker itself", () => chain() === null);
    act(() => present(document.querySelector<HTMLButtonElement>(".tasks__link-row .ui-remove"), "the blocker's ×").click());
    await answered("nothing holding it", () => document.querySelector(".tasks__links-line")?.textContent?.includes("Can start now") ?? false);
  });

  it("links the open task from its one +: makes a subtask and a blocker of what is typed, says what would close a loop, and puts it under a parent and out", async () => {
    const { d, wsId, make } = await board();
    const shop = await make("Move the shop");
    const waits = await make("Announce it", { blockedBy: [shop.id] });
    const year = await make("The year");
    restores.push(pinListViewport("palette__list", 400, 640, 34));
    await dialogOver(d, wsId, [], shop.id);
    await answered("its card", () => document.querySelector(".tasks__links-line") !== null);
    const { heldBoard, taskByKey } = await import("../../presentation/tasks/boardView");
    const facts = () => {
      const held = heldBoard(d.runtime.tasks.feed.view(wsId));
      return held && taskByKey(held, shop.id)?.facts;
    };
    const button = (name: string) => present(Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((one) => one.textContent === name || one.getAttribute("aria-label") === name), `button "${name}"`);
    const field = () => present(document.querySelector<HTMLInputElement>(".palette__field"), "the window's field");
    const type = (text: string) =>
      act(() => {
        present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "the value's descriptor").set, "the value's setter").call(field(), text);
        field().dispatchEvent(new Event("input", { bubbles: true }));
      });
    const row = (name: string) => Array.from(document.querySelectorAll<HTMLButtonElement>(".palette__item")).find((one) => one.querySelector(".palette__name")?.firstChild?.textContent === name);
    /** A task made of `title` by Enter, once the board offers nothing else. */
    const makes = async (title: string) => {
      type(title);
      await answered(`"${title}" to be made`, () => row(`Create “${title}”`)?.getAttribute("aria-selected") === "true");
      act(() => void field().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
      await answered(`"${title}" in its list, marked`, () => document.querySelector(".tasks__link-row--fresh .tasks__row-title")?.textContent === title);
      expect(field().value).toBe("");
    };

    act(() => button("Add a link").click());
    // Until the board has answered, Enter makes nothing.
    await answered("the subtasks offered", () => row("The year") !== undefined);
    await makes("Draft it");
    act(() => button("Blocker").click());
    type("announce");
    await answered("why it cannot hold the shop", () => row("Announce it")?.textContent?.includes("Their links would go in a circle") ?? false);
    await makes("Sign it");
    expect(facts()?.openBlockers).toHaveLength(1);
    expect(facts()?.unblocks).toEqual([waits.id]);

    type("");
    act(() => button("Parent").click());
    await answered("the parents offered", () => row("The year") !== undefined);
    // Under its own subtask it cannot go.
    type("draft");
    await answered("why it cannot go under its subtask", () => row("Draft it")?.getAttribute("aria-disabled") === "true");
    type("");
    await flush();
    act(() => present(row("The year"), "the parent").click());
    await answered("it under the year", () => facts()?.epic === year.id && (document.querySelector(".tasks__path")?.textContent?.includes(year.id) ?? false));
    act(() => button("Add a link").click());
    act(() => button("Parent").click());
    await answered("the way out", () => row("No parent") !== undefined);
    act(() => present(row("No parent"), "no parent").click());
    await answered("it under none", () => facts()?.epic === null);
  });

  it("finds a task of another team by ⌘K, opens it on its board, and keeps it as opened last", async () => {
    const { d, wsId, make } = await board();
    await make("Read the limits");
    const web = await d.teamUp("web", { kind: "root" });
    const theirs = await make("Limits of the site", { teamId: web });
    restores.push(pinListViewport("palette__list", 400, 640, 34));
    await dialogOver(d, wsId);
    await shownOnce("the board shown", () => rowTitles().length === 1);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: true, bubbles: true, cancelable: true })));
    const field = present(document.querySelector<HTMLInputElement>(".palette__field"), "the spotlight's field");
    act(() => {
      present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "the value's descriptor").set, "the value's setter").call(field, "limits");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const row = () => Array.from(document.querySelectorAll<HTMLButtonElement>(".palette__item")).find((one) => one.querySelector(".palette__key")?.textContent === theirs.id);
    await answered("the other team's found", () => row() !== undefined);
    expect([...document.querySelectorAll(".palette__section")].map((one) => one.textContent)).toContain("Tasks of other teams");
    act(() => present(row(), "the other team's row").click());
    await shownOnce("it open on its board", () => rowTitles().join() === "Limits of the site" && document.querySelector(".tasks__detail") !== null);
    await answered("it kept as opened last", () => d.runtime.deckStore.getSnapshot().viewByWs[wsId]?.recentTasks?.join() === theirs.uid);
  });

  it("gives a found task of another team to an agent of that team by ⌘K and Tab, the open card staying", async () => {
    const { d, wsId, make } = await board();
    const mine = await make("Read the limits");
    const web = await d.teamUp("web", { kind: "root" });
    await d.memberUp(web, "peer-1");
    const theirs = await make("Limits of the site", { teamId: web });
    restores.push(pinListViewport("palette__list", 400, 640, 34));
    await dialogOver(d, wsId, [], mine.id);
    await answered("its card", () => document.querySelector(".tasks__detail") !== null);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: true, bubbles: true, cancelable: true })));
    const field = present(document.querySelector<HTMLInputElement>(".palette__field"), "the spotlight's field");
    act(() => {
      present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "the value's descriptor").set, "the value's setter").call(field, theirs.id);
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true })));
    const row = (name: string) => Array.from(document.querySelectorAll<HTMLButtonElement>(".palette__item")).find((one) => one.querySelector(".palette__name")?.textContent === name);
    await answered("what may be done with it", () => row("Assignee…") !== undefined);
    act(() => present(row("Assignee…"), "its assignee").click());
    await answered("its team's roles", () => row("peer-1") !== undefined);
    act(() => present(row("peer-1"), "peer-1").click());
    // The team on screen has a lead alone: by its roster the board refuses.
    const { heldBoard, taskByKey } = await import("../../presentation/tasks/boardView");
    const holder = () => {
      const held = heldBoard(d.runtime.tasks.feed.view(wsId));
      return held && taskByKey(held, theirs.id)?.head.assignee;
    };
    await answered("it theirs", () => holder() === "peer-1");
    expect(document.querySelector(".tasks__detail")?.getAttribute("aria-label")).toBe(`Task ${mine.id}`);
    expect(document.querySelector(".palette__field")).toBeNull();
  });

  it("moves the open task by ⌘K, its new status typed and Enter", async () => {
    const { d, wsId, make } = await board();
    const task = await make("Read the limits");
    restores.push(pinListViewport("palette__list", 400, 640, 34));
    await dialogOver(d, wsId, [], task.id);
    await answered("its card", () => document.querySelector(".tasks__detail") !== null);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: true, bubbles: true, cancelable: true })));
    const field = present(document.querySelector<HTMLInputElement>(".palette__field"), "the spotlight's field");
    act(() => {
      present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "the value's descriptor").set, "the value's setter").call(field, "done");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
    const status = () => document.querySelector('.tasks__detail .tasks__keys .dropdown__label')?.textContent;
    await answered("it done, its card still open", () => countOf("Done") === "1" && status() === "Done");
    expect(document.querySelector(".palette__field")).toBeNull();
  });

  it("narrows by ⌘F to what the board finds in a title, a brief and a comment, folded groups too, and again as the board changes", async () => {
    const { d, wsId, make, ask } = await board();
    await make("Read the limits");
    await make("Parked", { status: "backlog", body: "It waits for the limits of the plan" });
    const said = await make("Write the notes");
    await ask({ kind: "change", id: said.id, changes: [{ kind: "comment", body: "The limits first" }] });
    await make("Something else");
    await dialogOver(d, wsId);
    await shownOnce("the board shown", () => rowTitles().length === 3);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "f", code: "KeyF", metaKey: true, bubbles: true, cancelable: true })));
    const field = document.activeElement;
    if (!(field instanceof HTMLInputElement) || field.type !== "search") throw new Error("the search field has the keyboard");
    act(() => {
      present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "the value's descriptor").set, "the value's setter").call(field, "limits");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    // Backlog is folded unnarrowed; found, it stands open.
    await answered("the three found", () => ["Parked", "Read the limits", "Write the notes"].every((title) => rowTitles().includes(title)) && !rowTitles().includes("Something else"));
    expect([...document.querySelectorAll(".tasks__row-place")].map((place) => place.textContent)).toEqual(["in the brief", "in comment 1"]);
    await make("Limits of the week");
    await answered("the new one found", () => rowTitles().includes("Limits of the week"));
  });

  it("makes a task with its labels, blockers and artifacts in one act, and keeps the form whole when an epic picked after a blocker clashes with it", async () => {
    const { d, wsId, make } = await board();
    d.updateSettings({ artifacts: true });
    const epic = await make("The release", { kind: "epic" });
    const after = await make("Announce it", { blockedBy: [epic.id] });
    await make("Write the notes");
    restores.push(pinListViewport("palette__list", 400, 640, 34));
    await dialogOver(d, wsId, [{ id: "kd-plan", title: "The plan", versionCount: 1, updatedAt: 0, generation: "g" }]);
    await shownOnce("the board shown", () => rowTitles().length === 3);

    const button = (text: string) => present(Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((one) => one.textContent === text), `button "${text}"`);
    const form = () => document.querySelector('aside[aria-label="New task"]');
    const fields = () => Array.from(present(form(), "the form").querySelectorAll<HTMLButtonElement>(".dropdown__button"));
    const nameOf = (one: HTMLButtonElement) => present(one.previousElementSibling, "the field's name").textContent;
    const field = (name: string) => present(fields().find((one) => nameOf(one) === `${name}:`), `the ${name} field`);
    const said = () => fields().map((one) => one.querySelector(".dropdown__label")?.textContent);
    const type = (into: HTMLInputElement | HTMLTextAreaElement, text: string) =>
      act(() => {
        const { set } = present(Object.getOwnPropertyDescriptor(into instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype, "value"), "the value's descriptor");
        present(set, "the value's setter").call(into, text);
        into.dispatchEvent(new Event("input", { bubbles: true }));
      });
    const row = (name: string) => Array.from(document.querySelectorAll<HTMLButtonElement>(".palette__item")).find((one) => one.querySelector(".palette__name")?.textContent === name);
    const search = () => present(document.querySelector<HTMLInputElement>(".palette__field"), "the window's field");
    /** The window of `name` opened, `row` pressed once it is there. */
    const pick = async (name: string, what: string, text = "") => {
      act(() => field(name).click());
      await flush();
      if (text !== "") type(search(), text);
      await answered(`"${what}" offered`, () => row(what) !== undefined);
      act(() => present(row(what), what).click());
      await flush();
      if (document.querySelector(".palette")) act(() => void search().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
      await flush();
    };

    act(() => button("+ Task").click());
    await flush();
    type(present(document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the title field"), "Ship it");
    await pick("Labels", "Create label “copy-edit”", "Copy Edit");
    await pick("Blocked by", "Announce it");
    await pick("Artifacts", "The plan");
    // What waits on the epic cannot hold a task of the epic.
    await pick("Parent", "The release");
    const whole = ["unassigned", `${epic.id} · The release`, "copy-edit", `${after.id} · Announce it`, "The plan"];
    expect(said()).toEqual(whole);
    act(() => button("Create task").click());
    await answered("the refusal said", () => document.querySelector('[role="alert"]')?.textContent?.includes(after.id) ?? false);
    expect(said()).toEqual(whole);
    // Offered for that epic, it is not there any more: only what is chosen.
    act(() => field("Blocked by").click());
    await answered("the board's offer under the epic", () => row("Write the notes") !== undefined);
    expect(row("The release")).toBeUndefined();
    act(() => void search().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await flush();

    await pick("Parent", "No parent");
    act(() => button("Create task").click());
    await answered("the task made, the form put away", () => form() === null && rowTitles().includes("Ship it"));
    const { heldBoard } = await import("../../presentation/tasks/boardView");
    const made = Object.values(heldBoard(d.runtime.tasks.feed.view(wsId))?.tasks ?? {}).find((task) => task.head.title === "Ship it");
    expect(made).toMatchObject({ head: { labels: ["copy-edit"], artifacts: ["kd-plan"] }, facts: { blockedBy: [after.id], epic: null } });
  });

  it("keeps a transfer's confirm to what the board would do now, lists the links in its way, and drops these with the move", async () => {
    const { d, wsId, make, ask, leadAsks } = await board();
    const cwd = join(host().work, "limits");
    mkdirSync(cwd);
    const limits = await d.teamUp("limits", { kind: "existing", cwd });
    const epic = await make("The release", { kind: "epic" });
    const notes = await make("Write the notes", { parent: epic.id });
    const outside = await make("Announce it");
    const after = await make("Look back on it");
    restores.push(pinListViewport("palette__list", 400, 640, 34));
    await dialogOver(d, wsId, [], epic.id);
    await answered("the card shown", () => document.querySelector(".tasks__detail-menu button") !== null);
    const press = async (label: string, find: () => HTMLElement | null | undefined) => {
      await answered(label, () => Boolean(find()));
      act(() => present(find(), label).click());
      await flush();
    };
    const among = (selector: string, text: string) => () => Array.from(document.querySelectorAll<HTMLElement>(selector)).find((one) => one.textContent?.includes(text));
    const confirm = () => document.querySelector<HTMLElement>('.confirm[role="dialog"]');
    const says = (text: string) => confirm()?.textContent?.includes(text) ?? false;
    await press("the task's menu", () => document.querySelector<HTMLElement>(".tasks__detail-menu button"));
    await press("Transfer", among('[role="menuitem"]', "Transfer"));
    await press("the other team", among(".palette__item", "limits"));
    await answered("the plan said", () => says("under it to"));
    expect(says("Work under way stops")).toBe(false);
    // An agent starts one of its tasks while the person reads.
    await leadAsks({ kind: "change", id: notes.id, changes: [{ kind: "assign", assignee: "lead" }, { kind: "status", to: "in-progress" }] });
    await answered("the work that stops named", () => says(`lead — ${notes.id}`));
    // Links out of the epic, both ways: the confirm lists them as they come.
    const { heldBoard } = await import("../../presentation/tasks/boardView");
    const shownNow = (id: string) => Object.values(heldBoard(d.runtime.tasks.feed.view(wsId))?.tasks ?? {}).find((task) => task.head.id === id);
    const teams = () => [epic, notes, outside, after].map(({ id }) => shownNow(id)?.head.teamId);
    await ask({ kind: "change", id: notes.id, changes: [{ kind: "blockedBy", to: [outside.id] }] });
    await ask({ kind: "change", id: after.id, changes: [{ kind: "blockedBy", to: [epic.id] }] });
    await answered("both links listed", () => document.querySelectorAll(".tasks__dropped-row").length === 2);
    expect(says(`through its subtask ${notes.id}`)).toBe(true);
    // One of them alone agreed to: the board refuses it whole.
    const half = { blockers: [{ member: notes.id, other: outside.id }], dependants: [] };
    await expect(ask({ kind: "transfer", id: epic.id, teams: { from: { id: epic.teamId, name: "x" }, to: { id: limits, name: "limits" } }, agreed: half })).rejects.toThrow("transfer-linked");
    expect(teams()).toEqual([epic.teamId, epic.teamId, epic.teamId, epic.teamId]);
    await press("Remove links and transfer", among(".confirm button", "Remove links and transfer"));
    await answered("the epic gone to the other team", () => teams()[0] === limits);
    expect(teams()).toEqual([limits, limits, epic.teamId, epic.teamId]);
    expect([notes, after].map(({ id }) => shownNow(id)?.facts.blockedBy)).toEqual([[], []]);
  });

  it("tells the lead: the task's number in their input line and not sent, Tasks closed, the keyboard in their pane", async () => {
    const { d, wsId, make } = await board();
    const task = await make("Settle the format");
    const lead = present(d.workspace().panes.find((pane) => pane.team.role === "lead"), "the lead").id;
    await deckTypes(d, lead);
    await dialogOver(d, wsId, [], task.id);
    const tell = () => present(Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((one) => one.textContent === "Tell lead"), "the button");
    await answered("the lead can be told", () => Array.from(document.querySelectorAll("button")).some((one) => one.textContent === "Tell lead" && !one.disabled));
    act(() => tell().click());
    await answered("Tasks closed", () => document.querySelector(".tasks__detail") === null);
    await host().until("the keyboard is in the lead's pane", () => d.runtime.paneInputFocus.getSnapshot().paneId === lead);
    // Written on from where it stands: one line only while no Enter went.
    await d.type(lead, "is this still wanted");
    await host().until("the line is the number and what was written after it", () => d.output(lead).includes(`${task.id} is this still wanted`));
  });

  it("makes a task and tells the lead of it: the new card says the board tells no one, over the list it is seen in", async () => {
    const { d, wsId, make } = await board();
    await make("Settle the format");
    const lead = present(d.workspace().panes.find((pane) => pane.team.role === "lead"), "the lead").id;
    await deckTypes(d, lead);
    await dialogOver(d, wsId);
    await shownOnce("the board shown", () => rowTitles().length === 1);
    const button = (text: string) => present(Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((one) => one.textContent === text), `button "${text}"`);
    const type = (selector: string, text: string) =>
      act(() => {
        const into = present(document.querySelector<HTMLInputElement | HTMLTextAreaElement>(selector), selector);
        const { set } = present(Object.getOwnPropertyDescriptor(into instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype, "value"), "the value's descriptor");
        present(set, "the value's setter").call(into, text);
        into.dispatchEvent(new Event("input", { bubbles: true }));
      });
    // A search the new task is not found by.
    type(".tasks__search", "format");
    act(() => button("+ Task").click());
    await flush();
    type('textarea[aria-label="Title"]', "Ship it");
    // Off until the title is measured.
    await answered("the form can be sent", () => !button("Create task").disabled);
    act(() => button("Create task").click());
    const line = () => document.querySelector(".tasks__hand-over");
    await answered("what to do next said", () => line() !== null);
    const id = present(/task-\d+/.exec(line()?.textContent ?? ""), "the new task's number")[0];
    expect(line()?.querySelector("p")?.textContent).toBe(`The board tells no one: ask the lead to hand ${id} over`);
    await answered("it is seen in the list", () => rowTitles().includes("Ship it"));
    await answered("the lead can be told", () => !button("Tell lead").disabled);
    act(() => button("Tell lead").click());
    await answered("Tasks closed", () => document.querySelector(".tasks__detail") === null);
    await d.type(lead, "please");
    await host().until("the new number is in the lead's line", () => d.output(lead).includes(`${id} please`));
  });

  it("shows the sessions a task is named in, opens one's transcript, and Escape leaves the card with the keyboard", async () => {
    const { d, wsId, make } = await board();
    const task = await make("Settle the format");
    const { indexUpsert } = await import("../../ipc/history");
    const ran = present(d.runtime.deckStore.getSnapshot().journal.records[wsId]?.[0], "the lead's recorded session");
    const row = { reference: "/store/ran", cwd: ran.cwd, title: "The format", transcriptPath: null, mtime: 1_000, size: 1 };
    await indexUpsert(ran.agent, [
      { ...row, sessionId: ran.sessionId, content: `Take ${task.id}, then say so.` },
      // Not one of this workspace's.
      { ...row, sessionId: "elsewhere", reference: "/store/elsewhere", content: `Take ${task.id} too.` },
    ]);
    await dialogOver(d, wsId, [], task.id);
    const lines = () => Array.from(document.querySelectorAll<HTMLButtonElement>(".tasks__session"));
    await answered("the session on the card", () => lines().length > 0);
    expect(lines()).toHaveLength(1);
    expect(lines()[0]?.querySelector(".tasks__session-piece")?.textContent).toBe(`Take ${task.id}, then say so.`);
    expect(lines()[0]?.querySelector("mark")?.textContent).toBe(task.id);

    lines()[0]?.focus();
    act(() => present(lines()[0], "the session").click());
    await answered("its transcript", () => document.querySelector(".tasks__transcript")?.textContent?.includes("What was asked first") === true);
    act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })));
    await flush();
    expect(document.querySelector(".tasks__transcript")).toBeNull();
    expect(document.querySelector(".tasks__detail")?.getAttribute("aria-label")).toBe(`Task ${task.id}`);
    expect(document.activeElement).toBe(lines()[0]);
  });

  it("shows the task of a system banner clicked while a new task is being written, and keeps what was typed", async () => {
    const { d, wsId, make } = await board();
    const task = await make("Settle the format");
    await dialogOver(d, wsId);
    await shownOnce("the board shown", () => rowTitles().length > 0);
    const { instance } = present(d.runtime.deckStore.getSnapshot().workspaces.find((one) => one.id === wsId), "the workspace");
    const told: Notification = { id: "ntf-1", title: "Moved", severity: "info", at: 0, source: { type: "tasks", workspace: { id: wsId, instance }, taskId: task.id } };

    const form = () => document.querySelector('aside[aria-label="New task"]');
    const title = () => present(form()?.querySelector<HTMLTextAreaElement>('textarea[aria-label="Title"]'), "the form's title");
    const newTask = () => act(() => present(Array.from(document.querySelectorAll<HTMLButtonElement>("button")).find((one) => one.textContent === "+ Task"), "+ Task").click());
    newTask();
    await flush();
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(title(), "Half a thought");
      title().dispatchEvent(new Event("input", { bubbles: true }));
    });
    // What the click on a banner asks, and its line in the bell. Yes: it is read.
    let went = false;
    act(() => {
      went = d.runtime.application.openNotification(told);
    });
    await flush();
    expect(went).toBe(true);
    expect(form()).toBeNull();
    // That task alone, as Expand shows it.
    expect(document.querySelector(".tasks__detail--wide")?.getAttribute("aria-label")).toBe(`Task ${task.id}`);
    newTask();
    await flush();
    expect(title().value).toBe("Half a thought");
  });

  it("opens a task by its number pressed in a terminal, says when this board has none, and when Tasks is off", async () => {
    const { d, wsId, make } = await board();
    const task = await make("Settle the format");
    const opened: unknown[] = [];
    d.runtime.application.bindUi(uiOver((focus) => opened.push(focus) > 0));
    // The board as a surface that shows it holds it.
    restores.push(d.runtime.tasks.feed.watch(wsId));
    await host().until("the board held", () => d.runtime.tasks.feed.view(wsId)?.stage.kind === "ready");
    expect(d.runtime.openReference("task-99")).toBe("task-99 is not on this workspace's board");
    expect(opened).toEqual([]);
    expect(d.runtime.openReference(task.id)).toBeNull();
    expect(opened).toEqual([{ workspaceId: wsId, taskId: task.id }]);
    d.updateSettings({ tasks: false });
    expect(d.runtime.openReference(task.id)).toBe("Tasks is off");
    expect(opened).toHaveLength(1);
  });
});
