import { describe, expect, it } from "vitest";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { FocusTarget } from "./focusTarget";
import type { TaskDetailView } from "./taskDetailView";
import { EVERY_TEAM, oneTeam, teamOnScreen } from "./teamOnScreen";
import { restoreView } from "./words";
import { NOTHING_CHOSEN } from "./linksView";
import { linkKindsOf, type LinkAs } from "./linkView";
import { INITIAL_SCREEN, filterOpen, formTeamOf, foundOn, formPickOn, initialScreen, layerOn, layerOpen, askedOf, linksOn, newTaskBegunOn, openedClosedOn, plannedAct, queryOn, restoreConfirm, listName, listStays, returnedTo, screenReducer, isStep, spotlightRow, spotlightText, teamPickOpen, toHandOver, trailWith, walksRows, wantedPicks, wideView, type CardLayer, type ScreenAction, type ScreenState } from "./screenState";
import { NO_QUERY } from "./queryView";
import type { CardPlace, ReturnPlace } from "./trail";

/** The teams of a workspace that has two. */
const TWO = ["team-1", "team-2"];

describe("screenState", () => {
  it("a restore runs only from its confirm, once, and the confirm shows only while there is one to offer", () => {
    const offer = restoreView({ kind: "damaged", backups: [] }, 0);
    const asked = screenReducer(INITIAL_SCREEN, { type: "askRestore" }, null);
    expect(restoreConfirm(asked.state, offer)).toBe(offer);
    expect(restoreConfirm(asked.state, null)).toBeNull();
    expect(restoreConfirm(INITIAL_SCREEN, offer)).toBeNull();
    expect(screenReducer(asked.state, { type: "cancelRestore" }, null)).toEqual({ state: INITIAL_SCREEN, focusOn: { at: "opener" } });
    const yes = screenReducer(asked.state, { type: "confirmRestore" }, null);
    expect(yes).toEqual({ state: INITIAL_SCREEN, restore: true, focusOn: { at: "list" } });
    // A second yes — or one with no confirm up — runs nothing.
    expect(screenReducer(yes.state, { type: "confirmRestore" }, null).restore).toBeUndefined();
  });

  const open: ScreenState = { ...INITIAL_SCREEN, composing: true, composeTeam: "team-1", wide: true, chosenTeam: oneTeam("team-1") };

  it("a card click opens it, closing the form; the open card's click puts it away and narrows", () => {
    const opened = screenReducer(open, { type: "row", id: "task-1", open: null }, null);
    expect(opened.focus).toBe("task-1");
    expect(opened.state).toMatchObject({ composing: false, wide: true });
    const closed = screenReducer(opened.state, { type: "row", id: "task-1", open: "task-1" }, null);
    expect(closed.focus).toBeNull();
    expect(closed.state.wide).toBe(false);
  });

  it("a task named in the list by a sign opens over the form, and stays when it is open already", () => {
    const opens: ScreenAction = { type: "open", task: { id: "task-1", uid: "uid-1" } };
    const opened = screenReducer({ ...open, composeOver: "task-2" }, opens, null);
    expect(opened).toMatchObject({ focus: "task-1", focusOn: { at: "card", id: "task-1" }, state: { composing: false, composeOver: null, wide: true, links: null, asked: null } });
    expect(screenReducer(opened.state, opens, null).focus).toBe("task-1");
  });

  it("a task opened by its name in the list leaves the list in place, and put away gives the keyboard back there — not one got to by its row, a link or from outside", () => {
    const byName: ScreenAction = { type: "open", task: { id: "task-1", uid: "uid-1" } };
    const { state } = screenReducer(INITIAL_SCREEN, byName, null);
    expect([listStays(state, "task-1"), listStays(state, "task-2"), listStays(state, null)]).toEqual([true, false, false]);
    for (const by of [{ type: "close", open: "task-1" }, { type: "escape", open: "task-1", layerOpen: false }] as const) {
      const closed = screenReducer(state, by, null);
      expect(closed).toMatchObject({ focus: null, focusOn: { at: "pressed" } });
      expect(listStays(closed.state, "task-1")).toBe(false);
    }
    // Put away by its row, it leaves the keyboard on the row.
    expect(screenReducer(state, { type: "row", id: "task-1", open: "task-1" }, null).focusOn).toEqual({ at: "row", key: "task-1" });

    const trail = { stops: [{ uid: "uid-2", step: false }, { uid: "uid-1", step: false }], at: 1 };
    const others: ScreenAction[] = [
      { type: "row", id: "task-2", open: "task-1" },
      { type: "row", id: "task-2", open: null, step: true },
      { type: "follow", from: "task-1", to: { id: "task-2", uid: "uid-2" } },
      { type: "walk", at: 0, to: { id: "task-2", uid: "uid-2" }, place: { card: null, list: null } },
      { type: "team", to: oneTeam("team-2") },
      { type: "shown", task: { id: "task-2", uid: "uid-2" }, teams: TWO },
    ];
    for (const by of others) {
      const left = screenReducer({ ...state, trail }, by, null).state;
      // Come back to later, by whatever way: its row is shown.
      expect(listStays(left, "task-1"), by.type).toBe(false);
    }
    // The form over it gives it back as it was.
    const composing = screenReducer(state, { type: "compose", open: "task-1", team: "team-1" }, null).state;
    const back = screenReducer(composing, { type: "leaveCompose" }, null);
    expect([back.focus, listStays(back.state, "task-1")]).toEqual(["task-1", true]);
    // The board read again says nothing of it.
    expect(screenReducer(state, { type: "shown", task: null, teams: TWO }, null).state.named).toBe("task-1");
  });

  it("a sign's press shows what its task waits on, what else was unfolded there staying so, and asks for it again at each press", () => {
    const unfolded = { tab: "none" as const, whole: new Set(["waits" as const]), closed: new Set(["subtasks" as const]), fresh: null };
    const state: ScreenState = { ...INITIAL_SCREEN, links: { task: "uid-1", choice: unfolded } };
    const press = (from: ScreenState, uid: string) => screenReducer(from, { type: "open", task: { id: "task-1", uid }, show: { kind: "links", of: "waits" } }, null).state;
    const open = press(state, "uid-1");
    expect([linksOn(open, "uid-1"), askedOf(open, "uid-1")]).toEqual([{ ...unfolded, tab: "waits" }, { kind: "links", of: "waits" }]);
    // Shown, it is asked no more, until the next press.
    const seen = screenReducer(open, { type: "cardShows" }, null).state;
    expect([askedOf(seen, "uid-1"), askedOf(press(seen, "uid-1"), "uid-1")]).toEqual([null, { kind: "links", of: "waits" }]);
    // Another task's card: nothing of this one's choice is taken along.
    expect(linksOn(press(state, "uid-2"), "uid-2")).toEqual({ ...NOTHING_CHOSEN, tab: "waits" });
  });

  it("a task linked is shown in its list, unfolded whole, on the card it was linked on, the window over it staying; late, on no other", () => {
    const chosen = { ...NOTHING_CHOSEN, tab: "mentions" as const, closed: new Set(["waits" as const]) };
    const state: ScreenState = { ...INITIAL_SCREEN, links: { task: "uid-1", choice: chosen }, layer: { task: "task-1", layer: { kind: "link", as: "blocker" } } };
    const linked = (open: string | null) => screenReducer(state, { type: "linked", task: { id: "task-1", uid: "uid-1" }, open, of: "waits", id: "task-9" }, null);
    const { state: shown, ...rest } = linked("task-1");
    expect([linksOn(shown, "uid-1"), askedOf(shown, "uid-1")]).toEqual([{ ...chosen, tab: "waits", whole: new Set(["waits"]), fresh: "task-9" }, { kind: "links", of: "waits", id: "task-9" }]);
    expect([shown.layer, rest]).toEqual([state.layer, {}]);
    expect([linked("task-2").state, linked(null).state]).toEqual([state, state]);
  });

  it("what a link opens a card to show is that card's alone, and is asked until it is shown, or the card is left", () => {
    const show = { kind: "comment" as const, n: 4 };
    const { state } = screenReducer(INITIAL_SCREEN, { type: "follow", from: "task-2", to: { id: "task-1", uid: "uid-1" }, show }, null);
    const there = screenReducer(state, { type: "shown", task: { id: "task-1", uid: "uid-1" }, teams: TWO }, null).state;
    expect([askedOf(there, "uid-1"), askedOf(there, "uid-2"), linksOn(there, "uid-1")]).toEqual([show, null, NOTHING_CHOSEN]);
    const leaves: ScreenAction[] = [
      { type: "cardShows" },
      { type: "close", open: "task-1" },
      { type: "walk", at: 0, to: { id: "task-1", uid: "uid-1" }, place: { card: null, list: null } },
      { type: "team", to: oneTeam("team-2") },
      { type: "shown", task: { id: "task-2", uid: "uid-2" }, teams: TWO },
      { type: "follow", from: "task-1", to: { id: "task-1b", uid: "uid-1" } },
      { type: "open", task: { id: "task-1", uid: "uid-1" } },
    ];
    for (const leave of leaves) expect(askedOf(screenReducer(there, leave, null).state, "uid-1"), leave.type).toBeNull();
    // The board read again says nothing of it.
    expect(askedOf(screenReducer(there, { type: "shown", task: null, teams: TWO }, null).state, "uid-1")).toEqual(show);
    // It is no act of the person's: whose tasks are shown stays unsaid.
    expect(screenReducer(there, { type: "cardShows" }, oneTeam("team-2")).state.chosenTeam).toBeNull();
  });

  it("composing puts the open task away, and gives it back when the form is left", () => {
    const composing = screenReducer({ ...open, composing: false }, { type: "compose", open: "task-1", team: "team-1" }, null);
    expect(composing).toEqual({ state: { ...open, composing: true, composeOver: "task-1", wide: false }, focus: null, focusOn: { at: "form" } });
    const back = { state: { ...open, composing: false, wide: false }, focus: "task-1", focusOn: { at: "card", id: "task-1" } };
    expect(screenReducer(composing.state, { type: "leaveCompose" }, null)).toEqual(back);
    expect(screenReducer(composing.state, { type: "escape", open: null, layerOpen: false }, null)).toEqual(back);
    // Another opened by itself, or picked: the first is not put in its place.
    const other = { type: "shown", task: { id: "task-2", uid: "uid-2" }, teams: TWO } as const;
    expect(screenReducer(composing.state, other, null).state.composeOver).toBeNull();
    expect(screenReducer(composing.state, { type: "row", id: "task-2", open: null }, null).state.composeOver).toBeNull();
    expect(screenReducer(composing.state, { type: "team", to: oneTeam("team-2") }, null).state.composeOver).toBeNull();
    // Its own card going away as the form comes up is no news.
    expect(screenReducer(composing.state, { type: "shown", task: null, teams: TWO }, null).state.composeOver).toBe("task-1");
  });

  it("the form gives way to a task named from outside, which is not put back over what the form was opened on", () => {
    const form: ScreenState = { ...open, wide: false, composeOver: "task-1", layer: { task: null, layer: { kind: "form-pick", pick: "parent" } } };
    // On screen is the named task's team: no act of theirs chose it.
    expect(screenReducer(form, { type: "named", id: "task-2" }, oneTeam("team-2"))).toEqual({
      state: { ...form, composing: false, composeOver: null, layer: null },
      focusOn: { at: "card", id: "task-2" },
    });
    // So does a window of the board: the spotlight, a filter's, a team's.
    const layers: ScreenState["layer"][] = [
      { task: null, layer: { kind: "spotlight", text: "plan" } },
      { task: null, layer: { kind: "filter" } },
      { task: null, layer: { kind: "team" } },
    ];
    for (const layer of layers) {
      const over: ScreenState = { ...open, composing: false, layer };
      expect(screenReducer(over, { type: "named", id: "task-2" }, null)).toEqual({ state: { ...over, layer: null }, focusOn: { at: "card", id: "task-2" } });
    }
    // With neither up it changes nothing: a window of its own card stays.
    const card: ScreenState = { ...open, composing: false, layer: { task: "task-2", layer: { kind: "duplicate" } } };
    expect(screenReducer(card, { type: "named", id: "task-2" }, null)).toEqual({ state: card });
  });

  it("a created task opens, but for one made under the task the form was opened over: that one is back", () => {
    const form = { ...open, composing: true, composeOver: "task-6" };
    const opens = (parent: string | null, over: string | null = "task-6") =>
      screenReducer({ ...form, composeOver: over }, { type: "created", id: "task-4", assignee: null, parent, typedOn: false }, null);
    expect(opens(null)).toEqual({ state: { ...open, composing: false, wide: false, made: { id: "task-4", assignee: null } }, focus: "task-4", focusOn: { at: "card", id: "task-4" } });
    expect(opens("task-6").focus).toBe("task-6");
    expect(opens("task-6").state.made).toBeNull();
    // Under another task than the card's, or opened over none.
    expect(opens("task-7").focus).toBe("task-4");
    expect(opens("task-6", null).focus).toBe("task-4");
  });

  it("the card of a task just made says so until another opens: put away and opened again it still does", () => {
    const made = { ...open, made: { id: "task-4", assignee: null } };
    const shown = (task: { id: string; uid: string } | null) => screenReducer(made, { type: "shown", task, teams: TWO }, null).state;
    const facts = { createStatuses: ["todo", "backlog"] satisfies TaskStatus[] };
    const task = { id: "task-4", assignee: null, status: "backlog" } as const;
    expect(toHandOver(shown({ id: "task-4", uid: "uid-4" }), task, facts)).toBe(true);
    expect(toHandOver(shown(null), task, facts)).toBe(true);
    expect(toHandOver(shown(null), null, facts)).toBe(false);
    // Made for somebody, who was not told either.
    const forImpl = { ...open, made: { id: "task-4", assignee: "impl-1" } };
    expect(toHandOver(forImpl, { ...task, assignee: "impl-1" }, facts)).toBe(true);
    expect(toHandOver(forImpl, { ...task, assignee: "impl-1", status: "in-progress" }, facts)).toBe(false);
    expect(toHandOver(forImpl, task, facts)).toBe(false);
    // Handed over, or under way.
    expect(toHandOver(made, { ...task, assignee: "impl-1" }, facts)).toBe(false);
    expect(toHandOver(made, { ...task, status: "in-progress" }, facts)).toBe(false);
    expect(shown({ id: "task-2", uid: "uid-2" }).made).toBeNull();
  });

  it("a task made takes what hides it off its own team's list, the groups open, and leaves another's as it is", () => {
    const narrowed = { ...open, query: { label: "docs", assignee: null, text: "ship" }, queryTeam: "team-1", queryFolds: new Set(["todo"]) };
    const show = (team: string, labels: string[]) =>
      screenReducer(narrowed, { type: "show", team, task: { head: { id: "task-4", assignee: null, labels } }, searched: { text: "ship", found: true } }, oneTeam("team-1")).state;
    expect(show("team-1", [])).toMatchObject({ query: { label: null, assignee: null, text: "ship" }, queryFolds: new Set() });
    expect(show("team-1", ["docs"])).toMatchObject({ query: narrowed.query, queryFolds: narrowed.queryFolds });
    expect(show("team-2", [])).toMatchObject({ query: narrowed.query });
  });

  it("a task handed over closes the card it was asked from, or the window of the one found, and nothing the person has gone on to", () => {
    const card = { type: "transferred", id: "task-4", from: "card" } as const;
    expect(screenReducer(open, { ...card, open: "task-4" }, null)).toMatchObject({ focus: null, focusOn: { at: "row", key: "task-4", staysPut: true } });
    expect(screenReducer(open, { ...card, open: "task-2" }, null)).toEqual({ state: open });
    const over = (id: string, layer: CardLayer | null): ScreenState => ({ ...open, layer: { task: null, layer: { kind: "found", id, layer }, back: { text: "ship", row: "uid-4" } } });
    const found = { type: "transferred", id: "task-4", from: "found", open: "task-4" } as const;
    const confirm = over("task-4", { kind: "transfer", team: "team-2" });
    const done = screenReducer(confirm, found, null);
    expect(done.state.layer).toBeNull();
    // The card under it was not what it was asked from.
    expect(done.focus).toBeUndefined();
    for (const state of [over("task-2", { kind: "transfer", team: "team-2" }), over("task-4", { kind: "duplicate" }), open]) {
      expect(screenReducer(state, found, null)).toEqual({ state });
    }
  });

  it("a created task moves nobody who left the form, or types on in it", () => {
    const created = { type: "created", id: "task-4", assignee: null, parent: null } as const;
    const left = { ...open, composing: false };
    expect(screenReducer(left, { ...created, typedOn: false }, null)).toEqual({ state: left });
    expect(screenReducer(open, { ...created, typedOn: true }, null)).toEqual({ state: open });
  });

  it("wide is only with a task open, and only shows with one", () => {
    expect(screenReducer(INITIAL_SCREEN, { type: "toggleWide", detailOpen: false }, null).state.wide).toBe(false);
    expect(screenReducer(INITIAL_SCREEN, { type: "toggleWide", detailOpen: true }, null).state.wide).toBe(true);
    expect(screenReducer(open, { type: "toggleWide", detailOpen: true }, null).state.wide).toBe(false);
    expect(wideView(open, false, null)).toBe(false);
    expect(wideView(open, true, null)).toBe(true);
  });

  it("a task its door asks for expanded is wide before it is taken in and after, and the door's word is dropped then", () => {
    const asked = { workspaceId: "ws-1", taskId: "task-2", expanded: true } as const;
    expect(wideView(INITIAL_SCREEN, true, asked)).toBe(true);
    // One the board does not have fills nothing.
    expect(wideView(INITIAL_SCREEN, false, asked)).toBe(false);
    expect(wideView(INITIAL_SCREEN, true, { workspaceId: "ws-1", taskId: "task-2" })).toBe(false);
    const taken = { focus: "task-2", focusOn: { at: "card", id: "task-2", staysIn: true } };
    expect(screenReducer(INITIAL_SCREEN, { type: "named", id: "task-2", expanded: true }, null)).toEqual({ state: { ...INITIAL_SCREEN, wide: true }, ...taken });
    // The form gives way to it as to any; a window of its own card stays.
    const form: ScreenState = { ...INITIAL_SCREEN, composing: true, composeOver: "task-1" };
    expect(screenReducer(form, { type: "named", id: "task-2", expanded: true }, null)).toEqual({ state: { ...INITIAL_SCREEN, wide: true }, ...taken });
    const card: ScreenState = { ...INITIAL_SCREEN, layer: { task: "task-2", layer: { kind: "duplicate" } } };
    expect(screenReducer(card, { type: "named", id: "task-2", expanded: true }, null)).toEqual({ state: { ...card, wide: true }, ...taken });
  });

  it("Escape peels one layer at a time and only the last one closes the dialog", () => {
    const form = screenReducer(open, { type: "escape", open: "task-1", layerOpen: false }, null);
    expect(form).toEqual({ state: { ...open, composing: false }, focusOn: { at: "list" } });
    const wide = screenReducer(form.state, { type: "escape", open: "task-1", layerOpen: false }, null);
    expect(wide).toEqual({ state: { ...open, composing: false, wide: false } });
    const detail = screenReducer(wide.state, { type: "escape", open: "task-1", layerOpen: false }, null);
    expect(detail).toEqual({ state: wide.state, focus: null, focusOn: { at: "row", key: "task-1", staysPut: true } });
    expect(screenReducer(detail.state, { type: "escape", open: null, layerOpen: false }, null)).toEqual({ state: detail.state, closeDialog: true });
  });

  describe("what is open over the open task", () => {
    const transfer: TaskDetailView["transfer"] = {
      options: [{ value: "team-2", label: "web" }],
      pick: { label: "", placeholder: "", empty: () => "", read: true, sections: [], several: false },
      links: { blockers: [], dependants: [] },
      confirm: () => ({ title: "", message: "", confirm: "", cancel: "", ready: true, dropped: null, agreed: null }),
    };
    const card = { id: "task-1", transfer, linkKinds: linkKindsOf(true) };
    const over = (layer: CardLayer, state = INITIAL_SCREEN) => screenReducer(state, { type: "openLayer", task: "task-1", layer }, null).state;

    it("knows whether a window stands over the dialog or the task on screen", () => {
      const isOpen = (layer: ScreenState["layer"], composing = false, id = "task-1") => layerOpen({ layer, composing }, { ...card, id }, null);
      expect(isOpen(null)).toBe(false);
      for (const layer of [{ kind: "filter" }, { kind: "team" }, { kind: "spotlight", text: "" }] as const) expect(isOpen({ task: null, layer })).toBe(true);
      // A pick of the form goes with the form, a card's with its card.
      const pick = { task: null, layer: { kind: "form-pick", pick: "parent" } } as const;
      expect([isOpen(pick), isOpen(pick, true)]).toEqual([false, true]);
      const copy = { task: "task-1", layer: { kind: "duplicate" } } as const;
      expect([isOpen(copy), isOpen(copy, false, "task-2")]).toEqual([true, false]);
    });

    it.each<{ layer: CardLayer; shown: unknown }>([
      { layer: { kind: "link", as: "blocker" }, shown: { kind: "link", as: "blocker" } },
      { layer: { kind: "palette", palette: "blocks" }, shown: { kind: "palette", palette: "blocks" } },
      { layer: { kind: "palette", palette: "artifact" }, shown: { kind: "palette", palette: "artifact" } },
      { layer: { kind: "duplicate" }, shown: { kind: "duplicate" } },
      { layer: { kind: "transfer", team: null }, shown: { kind: "transfer", team: null } },
      { layer: { kind: "transfer", team: "team-2" }, shown: { kind: "transfer", team: { value: "team-2", label: "web" } } },
    ])("opens $layer over the task, and closes it leaving the task as it was", ({ layer, shown }) => {
      const wide = { ...INITIAL_SCREEN, wide: true };
      const opened = screenReducer(wide, { type: "openLayer", task: "task-1", layer }, null);
      expect(layerOn(opened.state, card)).toEqual(shown);
      expect(opened.focus).toBeUndefined();
      expect(screenReducer(opened.state, { type: "closeLayer" }, null)).toEqual({ state: wide, focusOn: { at: "opener" } });
    });

    it("holds one at a time, and none before one is opened", () => {
      expect(layerOn(INITIAL_SCREEN, card)).toBeNull();
      expect(layerOn(over({ kind: "duplicate" }, over({ kind: "palette", palette: "artifact" })), card)).toEqual({ kind: "duplicate" });
    });

    it("asks of a transfer only while the team picked is one the task may go to, and to pick one only while there is one", () => {
      expect(layerOn(over({ kind: "transfer", team: "team-9" }), card)).toBeNull();
      expect(layerOn(over({ kind: "transfer", team: null }), { ...card, transfer: { ...transfer, options: [] } })).toBeNull();
    });

    it("has a plan read for a confirm that is up, not for the pick of a team before it", () => {
      const asked = (layer: CardLayer) => plannedAct(layerOn(over(layer), card));
      expect(asked({ kind: "duplicate" })).toBe("copy");
      expect(asked({ kind: "transfer", team: null })).toBeNull();
      expect(asked({ kind: "transfer", team: "team-2" })).toBe("transfer");
      expect(asked({ kind: "palette", palette: "blocks" })).toBeNull();
      expect(plannedAct(null)).toBeNull();
    });

    it("has the rows of a picker read while it is up, the same list for the same one, and none for another window", () => {
      const wanted = (layer: CardLayer) => wantedPicks(layerOn(over(layer), card));
      expect([wanted({ kind: "palette", palette: "blocks" }), wanted({ kind: "palette", palette: "label" }), wanted({ kind: "duplicate" }), wantedPicks(null)]).toEqual([["blocks"], [], [], []]);
      expect(wanted({ kind: "palette", palette: "blocks" })).toBe(wanted({ kind: "palette", palette: "blocks" }));
      expect(wantedPicks(null)).toBe(wanted({ kind: "duplicate" }));
    });

    it("has a link's rows read of the kind it is on, and of a closed task only what it may still go under", () => {
      const on = (as: LinkAs, isOpen: boolean) => layerOn(over({ kind: "link", as }), { ...card, linkKinds: linkKindsOf(isOpen) });
      expect((["subtask", "blocker", "parent"] as const).map((as) => wantedPicks(on(as, true)))).toEqual([["subtask"], ["blocked-by"], ["parent"]]);
      expect((["subtask", "blocker", "parent"] as const).map((as) => on(as, false))).toEqual(Array(3).fill({ kind: "link", as: "parent" }));
    });

    it("takes another kind of link where its window stands, a step from the spotlight still, and no other window does", () => {
      const as = (state: ScreenState) => screenReducer(state, { type: "linkAs", as: "parent" }, null).state;
      expect(layerOn(as(over({ kind: "link", as: "subtask" })), card)).toEqual({ kind: "link", as: "parent" });
      const found = screenReducer(INITIAL_SCREEN, { type: "openLayer", task: null, layer: { kind: "found", id: "task-6", layer: { kind: "link", as: "blocker" } }, back: { text: "sta", row: "uid-6" } }, null).state;
      expect([foundOn(as(found))?.layer, isStep(as(found))]).toEqual([{ kind: "link", as: "parent" }, true]);
      const choice = screenReducer(INITIAL_SCREEN, { type: "openLayer", task: null, layer: { kind: "found", id: "task-6", layer: null } }, null).state;
      for (const other of [INITIAL_SCREEN, over({ kind: "duplicate" }), choice]) expect(as(other)).toEqual(other);
    });

    it("is open over its own task alone", () => {
      const state = over({ kind: "duplicate" });
      expect(layerOn(state, { ...card, id: "task-2" })).toBeNull();
      expect(layerOn(state, null)).toBeNull();
    });

    it.each<ScreenAction>([
      { type: "row", id: "task-2", open: "task-1" },
      { type: "row", id: "task-1", open: "task-1" },
      { type: "close", open: "task-1" },
      { type: "compose", open: null, team: "team-1" },
      { type: "leaveCompose" },
      { type: "team", to: oneTeam("team-2") },
      { type: "shown", task: { id: "task-2", uid: "uid-2" }, teams: TWO },
      { type: "shown", task: null, teams: TWO },
    ])("goes with its task: $type", (action) => {
      expect(screenReducer(over({ kind: "duplicate" }), action, oneTeam("team-1")).state.layer).toBeNull();
    });

    it.each<ScreenAction>([
      { type: "shown", task: { id: "task-1", uid: "uid-1" }, teams: TWO },
      { type: "toggleWide", detailOpen: true },
      { type: "toggleActivity" },
      { type: "label", label: "ui" },
    ])("stays while its task does: $type", (action) => {
      expect(layerOn(screenReducer(over({ kind: "duplicate" }), action, oneTeam("team-1")).state, card)).toEqual({ kind: "duplicate" });
    });

    it("is a pick of the form's while the form is up, over no task: a card draws none, and it goes with the form", () => {
      const form = { ...INITIAL_SCREEN, composing: true };
      const picking = screenReducer(form, { type: "openLayer", task: null, layer: { kind: "form-pick", pick: "parent" } }, null).state;
      expect([formPickOn(picking), layerOn(picking, card), layerOn(picking, null)]).toEqual(["parent", null, null]);
      expect(formPickOn(over({ kind: "duplicate" }, form))).toBeNull();
      // No task on screen is no news to it.
      expect(formPickOn(screenReducer(picking, { type: "shown", task: null, teams: TWO }, null).state)).toBe("parent");
      // Escape takes it first, the form with what is typed in it stays.
      expect(screenReducer(picking, { type: "escape", open: null, layerOpen: true }, null)).toEqual({ state: form, focusOn: { at: "opener" } });
      expect(screenReducer(picking, { type: "leaveCompose" }, null).state).toEqual(INITIAL_SCREEN);
    });

    it("is the pick of a filter, over no task: it is no pick of the form's, and Escape takes it before the dialog", () => {
      const open = screenReducer(INITIAL_SCREEN, { type: "openLayer", task: null, layer: { kind: "filter" } }, null).state;
      expect([filterOpen(open), formPickOn(open), layerOn(open, card), filterOpen(INITIAL_SCREEN)]).toEqual([null, null, null, undefined]);
      expect(filterOpen({ layer: { task: null, layer: { kind: "filter", only: "assignee" } } })).toBe("assignee");
      expect(formPickOn({ ...open, composing: true })).toBeNull();
      expect(screenReducer(open, { type: "escape", open: null, layerOpen: true }, null)).toEqual({ state: INITIAL_SCREEN, focusOn: { at: "opener" } });
    });

    it("is the choice of a team: gone once it is made, or once there is none to make", () => {
      const open = screenReducer({ ...INITIAL_SCREEN, chosenTeam: oneTeam("team-1") }, { type: "openLayer", task: null, layer: { kind: "team" } }, oneTeam("team-1")).state;
      expect([teamPickOpen(open), filterOpen(open)]).toEqual([true, undefined]);
      expect(teamPickOpen(screenReducer(open, { type: "team", to: oneTeam("team-2") }, oneTeam("team-1")).state)).toBe(false);
      expect(teamPickOpen(screenReducer(open, { type: "shown", task: null, teams: TWO }, oneTeam("team-1")).state)).toBe(true);
      expect(teamPickOpen(screenReducer(open, { type: "shown", task: null, teams: ["team-1"] }, oneTeam("team-1")).state)).toBe(false);
    });

    it("is Escape's first over a wide task; the task and its width wait for the next presses", () => {
      const state = over({ kind: "duplicate" }, { ...INITIAL_SCREEN, wide: true });
      expect(screenReducer(state, { type: "escape", open: "task-1", layerOpen: true }, null)).toEqual({ state: { ...INITIAL_SCREEN, wide: true }, focusOn: { at: "opener" } });
    });

    it("hears of the task on screen as a fact, not as the person's act: the board they chose stays", () => {
      const state = { ...INITIAL_SCREEN, chosenTeam: oneTeam("team-1") };
      expect(screenReducer(state, { type: "shown", task: { id: "task-3", uid: "uid-3" }, teams: TWO }, oneTeam("team-2")).state.chosenTeam).toEqual(oneTeam("team-1"));
    });
  });

  describe("the trail of the tasks opened", () => {
    const task = (n: number) => ({ id: `task-${n}`, uid: `uid-${n}` });
    const shows = (n: number | null): ScreenAction => ({ type: "shown", task: n === null ? null : task(n), teams: TWO });
    const card: CardPlace = { at: null, openLines: new Set(), wholePath: false, links: { ...NOTHING_CHOSEN, tab: "unblocks" }, pressed: null };
    const walk = (at: number, to: number, place: ReturnPlace = { card, list: null }): ScreenAction => ({ type: "walk", at, to: task(to), place });
    /** The screen after `actions`, from a wide card. */
    const after = (...actions: ScreenAction[]) => actions.reduce((state, action) => screenReducer(state, action, oneTeam("team-1")).state, { ...INITIAL_SCREEN, wide: true });
    const stopsOf = (state: ScreenState) => [state.trail?.stops.map((stop) => stop.uid), state.trail?.at];

    it("grows by whatever came on screen, known a moment before it is held, and once", () => {
      const first = after(shows(1));
      expect(stopsOf({ ...first, trail: trailWith(first, task(2)) })).toEqual([["uid-1", "uid-2"], 1]);
      const second = after(shows(1), shows(2));
      expect(stopsOf(second)).toEqual([["uid-1", "uid-2"], 1]);
      expect(screenReducer(second, shows(2), null).state).toBe(second);
    });

    it("takes a step of the walk for one until its task is on screen, and no other task for it", () => {
      const step = (n: number): ScreenAction => ({ type: "row", id: `task-${n}`, open: null, step: true });
      expect(stopsOf(after(shows(1), step(2), shows(2), step(3), shows(3)))[0]).toEqual(["uid-1", "uid-3"]);
      // A notification's task came first.
      expect(stopsOf(after(shows(1), step(2), shows(2), step(3), shows(4)))[0]).toEqual(["uid-1", "uid-2", "uid-4"]);
      expect(stopsOf(after(shows(1), step(2), shows(2), { type: "row", id: "task-3", open: null }, shows(3)))[0]).toEqual(["uid-1", "uid-2", "uid-3"]);
    });

    it("walks to a stop, the card staying wide, and gives the place it was left at until another task, or none, is on screen", () => {
      const back = after(shows(1), shows(2), walk(0, 1));
      expect([stopsOf(back), back.wide, returnedTo(back, "uid-1")?.card, returnedTo(back, "uid-2")]).toEqual([[["uid-1", "uid-2"], 0], true, card, null]);
      expect(linksOn(back, "uid-1")).toBe(card.links);
      expect(returnedTo(screenReducer(back, shows(1), null).state, "uid-1")?.card).toBe(card);
      for (const other of [3, null]) expect(returnedTo(screenReducer(back, shows(other), null).state, "uid-1")).toBeNull();
      // Left before it was told of: it opens by itself.
      expect(linksOn(after(shows(1), shows(2), walk(0, 1, { card: null, list: null })), "uid-1")).toBe(NOTHING_CHOSEN);
    });

    it("spends the list's place once the list stands there, and the card's goes on", () => {
      const list = { key: "task-1", by: 0, group: null, top: 40 };
      const back = after(shows(1), shows(2), walk(0, 1, { card, list }));
      expect(returnedTo(back, "uid-1")?.list).toBe(list);
      // Told by the page, not done by the person: no team is chosen by it.
      const stands = screenReducer({ ...back, chosenTeam: null }, { type: "listStands" }, oneTeam("team-2")).state;
      expect([returnedTo(stands, "uid-1"), stands.chosenTeam]).toEqual([{ card, list: null }, null]);
      expect(screenReducer(stands, { type: "listStands" }, null).state).toBe(stands);
    });

    it.each<ScreenAction>([
      { type: "row", id: "task-2", open: "task-2" },
      { type: "close", open: "task-2" },
      { type: "compose", open: "task-2", team: "team-1" },
      { type: "team", to: oneTeam("team-2") },
      { type: "openLayer", task: "task-2", layer: { kind: "duplicate" } },
    ])("outlives what puts the task away, or opens over it: $type", (action) => {
      expect(stopsOf(after(shows(1), shows(2), action, shows(null)))).toEqual([["uid-1", "uid-2"], 1]);
    });

    it("a card closed drops what was chosen of its links, and one under the form keeps it", () => {
      const chosen: ScreenAction = { type: "links", task: "uid-1", choice: card.links };
      const chosenAfter = (...actions: ScreenAction[]) => linksOn(after(shows(1), chosen, ...actions, shows(1)), "uid-1");
      expect(chosenAfter({ type: "close", open: "task-1" }, shows(null))).toBe(NOTHING_CHOSEN);
      expect(chosenAfter({ type: "row", id: "task-1", open: "task-1" }, shows(null))).toBe(NOTHING_CHOSEN);
      expect(chosenAfter({ type: "compose", open: "task-1", team: "team-1" }, shows(null), { type: "leaveCompose" })).toBe(card.links);
    });

    it("is not moved by the open task's own number in a text", () => {
      expect(screenReducer(INITIAL_SCREEN, { type: "follow", from: "task-1", to: { id: "task-1", uid: "uid-1" } }, null)).toEqual({ state: INITIAL_SCREEN });
    });
  });

  it("another team takes the open task with it; a group hovers only under a drag", () => {
    expect(screenReducer(open, { type: "team", to: oneTeam("team-2") }, null)).toEqual({ state: { ...open, chosenTeam: oneTeam("team-2"), composeTeam: "team-2", wide: false }, focus: null });
    expect(screenReducer(open, { type: "hover", status: "done", dragging: true }, null).state.hover).toBe("done");
    expect(screenReducer(open, { type: "hover", status: "done", dragging: false }, null).state.hover).toBeNull();
  });

  it("narrows by a label, per team: another team's board shows unnarrowed, however it came up", () => {
    const labelled = screenReducer(INITIAL_SCREEN, { type: "label", label: "ui" }, oneTeam("team-1")).state;
    expect(queryOn(labelled, "team-1")).toEqual({ label: "ui", assignee: null, text: "" });
    expect(queryOn(screenReducer(labelled, { type: "label", label: "ui" }, oneTeam("team-1")).state, "team-1").label).toBeNull();
    // A pick of another team, or a link that put its task on screen.
    expect(queryOn(screenReducer(labelled, { type: "team", to: oneTeam("team-2") }, oneTeam("team-1")).state, "team-2")).toEqual(NO_QUERY);
    expect(queryOn(labelled, "team-2")).toEqual(NO_QUERY);
    // Back on the first team, its filter is still its own.
    expect(queryOn(labelled, "team-1").label).toBe("ui");
    // A filter set on the second team starts from nothing, not the first's.
    const there = screenReducer(labelled, { type: "label", label: "api" }, oneTeam("team-2")).state;
    expect(queryOn(there, "team-2")).toEqual({ label: "api", assignee: null, text: "" });
  });

  it("rests the history compact, and its heading toggles it whole, kept from task to task", () => {
    expect(INITIAL_SCREEN.activityOpen).toBe(false);
    const open = screenReducer(INITIAL_SCREEN, { type: "toggleActivity" }, null).state;
    expect(open.activityOpen).toBe(true);
    expect(screenReducer(open, { type: "row", id: "task-2", open: "task-1" }, null).state.activityOpen).toBe(true);
    expect(screenReducer(open, { type: "toggleActivity" }, null).state.activityOpen).toBe(false);
  });

  it("walks the list with J / K, never while the form is up", () => {
    expect(walksRows({ composing: false })).toBe(true);
    expect(walksRows({ composing: true })).toBe(false);
  });

  it("the team on screen when the person acts becomes their choice — putting a task away never moves the board", () => {
    // Opened by a link on team-2's task while the choice was elsewhere:
    // every way the task goes away keeps team-2, and so does every
    // delegated step (escape → narrow / leaveCompose / close) — the pin
    // must survive the delegation.
    const linked: ScreenState = { ...INITIAL_SCREEN, chosenTeam: null };
    const wideOpen = { ...linked, wide: true };
    const composingOpen = { ...linked, composing: true };
    const ways = [
      screenReducer(linked, { type: "close", open: "task-1" }, oneTeam("team-2")),
      screenReducer(linked, { type: "row", id: "task-9", open: "task-9" }, oneTeam("team-2")),
      screenReducer(linked, { type: "compose", open: null, team: "team-1" }, oneTeam("team-2")),
      // Delegated: escape→narrow→… goes through the machine's own steps,
      // and the pin must not be lost on the way.
      screenReducer(linked, { type: "escape", open: "task-1", layerOpen: false }, oneTeam("team-2")),
      screenReducer(wideOpen, { type: "escape", open: "task-1", layerOpen: false }, oneTeam("team-2")),
      screenReducer(composingOpen, { type: "escape", open: null, layerOpen: false }, oneTeam("team-2")),
    ];
    for (const outcome of ways) expect(outcome.state.chosenTeam).toEqual(oneTeam("team-2"));
    expect(teamOnScreen(["team-1", "team-2"], ways[2].state.chosenTeam, null)).toEqual(oneTeam("team-2"));
  });

  describe("where the keyboard goes", () => {
    const to = { id: "task-2", uid: "uid-2" };

    it.each<{ what: string; action: ScreenAction; goes: FocusTarget }>([
      { what: "a row opened", action: { type: "row", id: "task-2", open: null }, goes: { at: "row", key: "task-2" } },
      { what: "the open row put away", action: { type: "row", id: "task-1", open: "task-1" }, goes: { at: "row", key: "task-1" } },
      { what: "a walk from inside the card", action: { type: "row", id: "task-2", open: null, from: "card" }, goes: { at: "card", id: "task-2" } },
      { what: "a link in the card", action: { type: "follow", from: "task-1", to: { id: "task-2", uid: "uid-2" } }, goes: { at: "card", id: "task-2" } },
      { what: "the card closed", action: { type: "close", open: "task-1" }, goes: { at: "row", key: "task-1", staysPut: true } },
      { what: "a close with no card", action: { type: "close", open: null }, goes: { at: "list" } },
      { what: "the form left", action: { type: "leaveCompose" }, goes: { at: "list" } },
      { what: "a window closed", action: { type: "closeLayer" }, goes: { at: "opener" } },
      { what: "the form asked for", action: { type: "compose", open: null, team: "team-1" }, goes: { at: "form" } },
      { what: "a filter set by its control", action: { type: "filter", by: { label: "ui" } }, goes: { at: "filter" } },
    ])("after $what", ({ action, goes }) => {
      expect(screenReducer(INITIAL_SCREEN, action, oneTeam("team-1")).focusOn).toEqual(goes);
    });

    it("after a step along the trail: the card stepped to", () => {
      const there = screenReducer(INITIAL_SCREEN, { type: "shown", task: to, teams: TWO }, null).state;
      expect(screenReducer(there, { type: "walk", at: 0, to, place: { card: null, list: null } }, null).focusOn).toEqual({ at: "card", id: "task-2" });
    });

    it.each<ScreenAction>([
      // No act of the person's: a comment being typed keeps the keyboard.
      { type: "shown", task: to, teams: TWO },
      { type: "label", label: "ui" },
      { type: "narrow" },
      { type: "openLayer", task: "task-1", layer: { kind: "duplicate" } },
    ])("stays where it is: $type", (action) => {
      expect(screenReducer(INITIAL_SCREEN, action, oneTeam("team-1")).focusOn).toBeUndefined();
    });
  });

  describe("the search of the list", () => {
    const typed = (text: string, from: ScreenState = INITIAL_SCREEN) => screenReducer(from, { type: "text", text }, oneTeam("team-1")).state;
    const escape = { type: "escape", open: null, layerOpen: false } as const;

    it("is the team's it was typed on, together with its label", () => {
      const both = screenReducer(typed("bell"), { type: "label", label: "ui" }, oneTeam("team-1")).state;
      expect(queryOn(both, "team-1")).toEqual({ label: "ui", assignee: null, text: "bell" });
      const three = screenReducer(both, { type: "filter", by: { assignee: { role: null } } }, oneTeam("team-1")).state;
      expect(queryOn(three, "team-1")).toEqual({ label: "ui", assignee: { role: null }, text: "bell" });
      expect(queryOn(screenReducer(three, { type: "filter", by: { assignee: null } }, oneTeam("team-1")).state, "team-1")).toEqual(queryOn(both, "team-1"));
      expect(queryOn(three, "team-2")).toEqual(NO_QUERY);
      // Escape takes all of it off at once.
      expect(queryOn(screenReducer(three, { type: "escape", open: null, layerOpen: false }, oneTeam("team-1")).state, "team-1")).toEqual(NO_QUERY);
      expect(queryOn(both, "team-2")).toEqual(NO_QUERY);
      expect(queryOn(typed("li", both), "team-1")).toEqual({ label: "ui", assignee: null, text: "li" });
      // On another team it starts anew.
      expect(queryOn(screenReducer(both, { type: "text", text: "x" }, oneTeam("team-2")).state, "team-2")).toEqual({ label: null, assignee: null, text: "x" });
    });

    it("goes by one Escape, label and text, after the card and before the dialog", () => {
      const both = screenReducer(typed("bell"), { type: "label", label: "ui" }, oneTeam("team-1")).state;
      expect(screenReducer(both, { ...escape, open: "task-1" }, oneTeam("team-1")).focus).toBeNull();
      const cleared = screenReducer(both, escape, oneTeam("team-1"));
      expect([queryOn(cleared.state, "team-1"), cleared.closeDialog, cleared.focusOn]).toEqual([NO_QUERY, undefined, { at: "list" }]);
      expect(screenReducer(cleared.state, escape, oneTeam("team-1")).closeDialog).toBe(true);
      // Another team's is not on screen: nothing to take away.
      expect(screenReducer(both, escape, oneTeam("team-2")).closeDialog).toBe(true);
    });

    it("keeps what is shut in it until the query changes", () => {
      const shut = screenReducer(typed("bell"), { type: "queryFold", key: "todo" }, oneTeam("team-1")).state;
      expect([...shut.queryFolds]).toEqual(["todo"]);
      expect([...screenReducer(shut, { type: "queryFold", key: "todo" }, oneTeam("team-1")).state.queryFolds]).toEqual([]);
      expect(shut.queryFoldTurns).toBe(1);
      for (const action of [{ type: "text", text: "bel" }, { type: "label", label: "ui" }, { type: "clearQuery" }] as const) {
        const next = screenReducer(shut, action, oneTeam("team-1")).state;
        // The turns count the person's folds alone: the list eases by them.
        expect([next.queryFolds.size, next.queryFoldTurns]).toEqual([0, 1]);
      }
    });

    it("⌘F narrows a wide card and asks for the field; under the form it does nothing", () => {
      const wide = screenReducer({ ...INITIAL_SCREEN, wide: true }, { type: "find" }, null);
      expect([wide.state.wide, wide.focus, wide.focusOn]).toEqual([false, undefined, { at: "search" }]);
      const form = { ...INITIAL_SCREEN, composing: true };
      expect(screenReducer(form, { type: "find" }, null)).toEqual({ state: form });
      expect(screenReducer(INITIAL_SCREEN, { type: "leaveSearch" }, null).focusOn).toEqual({ at: "list" });
    });
  });

  describe("the spotlight", () => {
    const open = { type: "openLayer", task: null, layer: { kind: "spotlight", text: "" } } as const;

    it("opens over the dialog, and over the form, which stays", () => {
      const up = screenReducer({ ...INITIAL_SCREEN, wide: true }, open, null).state;
      expect([spotlightText(up), up.wide]).toEqual(["", true]);
      expect(spotlightText(screenReducer(up, { type: "closeLayer" }, null).state)).toBeNull();
      const form = { ...INITIAL_SCREEN, composing: true, composeTeam: "team-1", composeOver: "task-6" };
      const over = screenReducer(form, open, null).state;
      expect([spotlightText(over), over.composing]).toEqual(["", true]);
      // Back in the form, it is over the card it was opened over.
      expect(screenReducer(over, { type: "compose", open: null, team: "team-1" }, null).state).toEqual(form);
    });

    it("comes back on its text and its row from a window opened there, and Escape there leaves neither", () => {
      const step = screenReducer(INITIAL_SCREEN, { type: "openLayer", task: "task-1", layer: { kind: "palette", palette: "status" }, back: { text: "sta", row: "act:status" } }, null).state;
      expect([isStep(step), spotlightText(step)]).toEqual([true, null]);
      const back = screenReducer(step, { type: "back" }, null).state;
      expect([isStep(back), spotlightText(back), spotlightRow(back)]).toEqual([false, "sta", "act:status"]);
      expect(spotlightRow(screenReducer(INITIAL_SCREEN, open, null).state)).toBeNull();
      expect(screenReducer(step, { type: "closeLayer" }, null)).toEqual({ state: INITIAL_SCREEN, focusOn: { at: "opener" } });
      // The card's own window has no way there.
      const own = screenReducer(INITIAL_SCREEN, { type: "openLayer", task: "task-1", layer: { kind: "duplicate" } }, null).state;
      expect(screenReducer(own, { type: "back" }, null)).toEqual({ state: own });
    });

    it("leads back from a found task's window to what may be done with it, and from there to its text", () => {
      const choice = { kind: "found", id: "task-6", layer: null } as const;
      const card = { linkKinds: linkKindsOf(true), transfer: { options: [], pick: { label: "", placeholder: "", empty: () => "", read: true, sections: [], several: false }, links: { blockers: [], dependants: [] }, confirm: () => ({ title: "", message: "", confirm: "", cancel: "", ready: true, dropped: null, agreed: null }) } };
      const window = screenReducer(INITIAL_SCREEN, { type: "openLayer", task: null, layer: { ...choice, layer: { kind: "palette", palette: "status" }, row: "act:status" }, back: { text: "sta", row: "uid-6" } }, null).state;
      expect([foundOn(window)?.layer, layerOpen(window, null, card)]).toEqual([{ kind: "palette", palette: "status" }, true]);
      // Handed to a team that is gone, or of a task that is, nothing stands.
      const handed = screenReducer(INITIAL_SCREEN, { type: "openLayer", task: null, layer: { ...choice, layer: { kind: "transfer", team: "team-9" } } }, null).state;
      expect([layerOpen(handed, null, card), layerOpen(window, null, null)]).toEqual([false, false]);
      const first = screenReducer(window, { type: "back" }, null).state;
      expect([foundOn(first), isStep(first)]).toEqual([{ ...choice, row: "act:status" }, true]);
      const second = screenReducer(first, { type: "back" }, null).state;
      expect([foundOn(second), spotlightText(second), spotlightRow(second)]).toEqual([null, "sta", "uid-6"]);
      // Another task on screen leaves it: it is over none.
      expect(foundOn(screenReducer(window, { type: "shown", task: { id: "task-2", uid: "uid-notes" }, teams: TWO }, null).state)).not.toBeNull();
    });

    it("sets a filter and puts the list in sight: a wide card narrows, the form goes; another team's board keeps the form", () => {
      const only = { type: "filter", by: { assignee: { role: "impl-1" } } } as const;
      const wide = screenReducer({ ...INITIAL_SCREEN, wide: true, chosenTeam: oneTeam("team-1") }, only, oneTeam("team-1"));
      expect([queryOn(wide.state, "team-1"), wide.state.wide, wide.focusOn]).toEqual([{ ...NO_QUERY, assignee: { role: "impl-1" } }, false, { at: "filter" }]);
      const form = { ...INITIAL_SCREEN, composing: true, composeOver: "task-6", chosenTeam: oneTeam("team-1") };
      expect(screenReducer(form, only, oneTeam("team-1")).state).toMatchObject({ composing: false, composeOver: null });
      expect(screenReducer(form, { type: "team", to: oneTeam("team-2") }, oneTeam("team-1")).state).toMatchObject({ composing: true, chosenTeam: oneTeam("team-2") });
    });

    it("puts its text in the list's field, in sight, beside the label", () => {
      const labelled = screenReducer({ ...INITIAL_SCREEN, wide: true }, { type: "label", label: "ui" }, oneTeam("team-1")).state;
      const shown = screenReducer(screenReducer(labelled, open, oneTeam("team-1")).state, { type: "text", text: "bell", from: "spotlight" }, oneTeam("team-1"));
      expect([queryOn(shown.state, "team-1"), shown.state.wide, spotlightText(shown.state), shown.focusOn]).toEqual([{ label: "ui", assignee: null, text: "bell" }, false, null, { at: "list" }]);
      // The form goes: the list is what was asked for.
      const form = { ...INITIAL_SCREEN, composing: true, chosenTeam: oneTeam("team-1") };
      expect(screenReducer(form, { type: "text", text: "bell", from: "spotlight" }, oneTeam("team-1")).state.composing).toBe(false);
    });
  });

  it("a dialog starts from the stage's open team", () => {
    expect(initialScreen(oneTeam("team-2"))).toEqual({ ...INITIAL_SCREEN, chosenTeam: oneTeam("team-2") });
    expect(initialScreen(null)).toEqual(INITIAL_SCREEN);
  });

  it("or from the place gone back to: wide as it was, the list narrowed as it was for that team", () => {
    const query = { ...NO_QUERY, label: "docs" };
    const place = { shown: oneTeam("team-2"), teamId: "team-2", taskId: "task-6", wide: true, query };
    expect(initialScreen(oneTeam("team-2"), place)).toEqual({ ...INITIAL_SCREEN, chosenTeam: oneTeam("team-2"), wide: true, query, queryTeam: "team-2" });
  });

  it("and the list by parent from the task it started at", () => {
    const treeTop = { list: "team-1", uid: "uid-3" };
    expect(initialScreen(oneTeam("team-1"), null, { trail: null, treeTop })).toEqual({ ...INITIAL_SCREEN, chosenTeam: oneTeam("team-1"), treeTop });
  });

  it("makes a task the top of the list on screen and gives its row the keyboard; up, that of the one left, or what stands for it", () => {
    const down = screenReducer(INITIAL_SCREEN, { type: "top", to: "uid-3", row: "task-3", hosts: [] }, oneTeam("team-1"));
    expect([down.state.treeTop, down.focusOn]).toEqual([{ list: "team-1", uid: "uid-3" }, { at: "row", key: "task-3", hosts: [] }]);
    const up = screenReducer(down.state, { type: "top", to: null, row: "task-3", hosts: ["task-2"] }, oneTeam("team-1"));
    expect([up.state.treeTop, up.focusOn]).toEqual([null, { at: "row", key: "task-3", hosts: ["task-2"] }]);
  });

  it("keeps the top while the query changes", () => {
    const top = screenReducer(INITIAL_SCREEN, { type: "top", to: "uid-3", row: "task-3", hosts: [] }, oneTeam("team-1")).state;
    const typed = screenReducer(top, { type: "text", text: "b" }, oneTeam("team-1")).state;
    expect(screenReducer(typed, { type: "clearQuery" }, oneTeam("team-1")).state.treeTop).toEqual({ list: "team-1", uid: "uid-3" });
  });

  it("opens and shuts a line of closed tasks, apart from the folds of a narrowed list", () => {
    const press = (state: ScreenState, team: string) => screenReducer(state, { type: "closedLine", key: "closed:" }, oneTeam(team)).state;
    const opened = press(INITIAL_SCREEN, "team-1");
    expect([[...openedClosedOn(opened, "team-1")], opened.queryFolds.size]).toEqual([["closed:"], 0]);
    expect(openedClosedOn(press(opened, "team-1"), "team-1").size).toBe(0);
    // Another team's list has a line of the same key, and it is still shut.
    const other = { ...opened, chosenTeam: null };
    expect([openedClosedOn(other, "team-2").size, openedClosedOn(press(other, "team-2"), "team-1").size]).toEqual([0, 1]);
  });

  it("names a list by its tasks, its view and its top, which by status there is none of", () => {
    const names = [listName("team-1", "status", null), listName("team-1", "parent", null), listName("team-1", "parent", "uid-3"), listName("team-2", "parent", null)];
    expect(new Set(names).size).toBe(4);
    expect(listName("team-1", "status", "uid-3")).toBe(names[0]);
  });

  it("an explicit pick outranks the pin, and a board with no team pins nothing", () => {
    const chosen: ScreenState = { ...INITIAL_SCREEN, chosenTeam: oneTeam("team-1") };
    expect(screenReducer(chosen, { type: "team", to: oneTeam("team-3") }, oneTeam("team-2")).state.chosenTeam).toEqual(oneTeam("team-3"));
    expect(screenReducer(chosen, { type: "close", open: "task-1" }, null).state.chosenTeam).toEqual(oneTeam("team-1"));
  });

  describe("over all teams", () => {
    const every: ScreenState = { ...INITIAL_SCREEN, chosenTeam: EVERY_TEAM };
    const TEAMS = [{ id: "team-1", name: "api" }, { id: "team-2", name: "web" }];

    it("a filter is their list's own: no team's follows to it, nor it to a team", () => {
      const all = screenReducer(every, { type: "label", label: "ui" }, EVERY_TEAM).state;
      expect(queryOn(all, "all").label).toBe("ui");
      expect(queryOn(screenReducer(all, { type: "team", to: oneTeam("team-1") }, EVERY_TEAM).state, "team-1")).toEqual(NO_QUERY);
    });

    it("a filter there lets a task made on any team be seen", () => {
      const all = screenReducer(every, { type: "label", label: "ui" }, EVERY_TEAM).state;
      const show: ScreenAction = { type: "show", team: "team-2", task: { head: { id: "task-9", assignee: null, labels: [] } }, searched: { text: "", found: null } };
      expect(screenReducer(all, show, EVERY_TEAM).state.query.label).toBeNull();
      // Not from a team's own list: nobody sees it go.
      const onWeb = screenReducer(all, { type: "team", to: oneTeam("team-2") }, EVERY_TEAM).state;
      expect(screenReducer(onWeb, show, oneTeam("team-2")).state.query.label).toBe("ui");
    });

    it("the form is for the team it was opened for, and in a team's own list for that one", () => {
      const form = screenReducer(every, { type: "compose", open: null, team: "team-2" }, EVERY_TEAM).state;
      expect(formTeamOf(form, TEAMS)).toBe(TEAMS[1]);
      expect(formTeamOf(form, TEAMS.slice(0, 1))).toBe(TEAMS[0]);
      expect(formTeamOf(INITIAL_SCREEN, TEAMS)).toBeNull();
      // Gone on to another team with it, then to all: it is that team's.
      const onApi = screenReducer(form, { type: "team", to: oneTeam("team-1") }, EVERY_TEAM).state;
      expect(formTeamOf(screenReducer(onApi, { type: "team", to: EVERY_TEAM }, oneTeam("team-1")).state, TEAMS)).toBe(TEAMS[0]);
    });

    it("the form goes with its team, and stays while another goes", () => {
      const form = screenReducer(every, { type: "compose", open: "task-1", team: "team-2" }, EVERY_TEAM).state;
      const left = (teams: string[]) => screenReducer(form, { type: "shown", task: null, teams }, EVERY_TEAM).state.composing;
      expect([left(["team-1", "team-3"]), left(["team-1"]), left(["team-2", "team-3"]), left(["team-2"])]).toEqual([false, false, true, true]);
    });

    it("the choice of the new task's team holds what it was begun as, until there is none to make", () => {
      const begun = { parent: null, title: "Bells" };
      const open = screenReducer(every, { type: "openLayer", task: null, layer: { kind: "new-task-team", begun } }, EVERY_TEAM).state;
      expect([newTaskBegunOn(open), layerOpen(open, null, null)]).toEqual([begun, true]);
      expect(newTaskBegunOn(screenReducer(open, { type: "shown", task: null, teams: TWO }, EVERY_TEAM).state)).toBe(begun);
      expect(newTaskBegunOn(screenReducer(open, { type: "shown", task: null, teams: ["team-1"] }, EVERY_TEAM).state)).toBeNull();
    });
  });
});
