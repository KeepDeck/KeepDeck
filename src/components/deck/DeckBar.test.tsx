// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { UpdateAction } from "../../app/updateAction";
import { BAR_TIP_DELAY_MS } from "../../ui/TipButton";
import { DeckBar, type DeckBarProps } from "./DeckBar";
import type { BarLevel } from "../../presentation/barView";
import { present } from "@keepdeck/plugin-api/testing";

// The bar's two live children own their own data and are exercised by their
// own tests; standing them up here would drag usage stores and a notification
// centre into questions about which control calls which callback.
vi.mock("../usage/UsageChips", () => ({
  UsageChips: () => createElement("span", { "data-usage": "" }),
}));
const bellProps = vi.fn();
vi.mock("../notifications/NotificationBell", () => ({
  NotificationBell: (props: unknown) => {
    bellProps(props);
    return createElement("span", { "data-bell": "" });
  },
}));

const TEAM: Extract<BarLevel, { kind: "team" }> = {
  kind: "team",
  teamId: "team-1",
  name: "api",
  mark: null,
  branch: "kd/api",
  canAddMember: true,
  addMemberTitle: "Add a member",
  onAddMember: () => {},
  // The crumb's lines as `teamMenuView` describes them for a running team.
  menu: [
    { action: "resume", label: "Resume team", refusal: "No agent on this team is stopped.", separatorBefore: false },
    { action: "suspend", label: "Suspend team", refusal: null, separatorBefore: false },
    { action: "add-member", label: "Add member", refusal: null, separatorBefore: false },
    { action: "rename", label: "Rename", refusal: null, separatorBefore: false },
    { action: "change-directory", label: "Change working directory…", refusal: null, separatorBefore: false },
    { action: "disband", label: "Disband", refusal: null, separatorBefore: false },
    { action: "even-grid", label: "Even grid", refusal: "Already an even grid", separatorBefore: true, ask: { intent: { kind: "evenGrid" }, asker: "crumb" } },
    { action: "lead-others", label: "Focus", refusal: null, separatorBefore: false, ask: { intent: { kind: "leadOthers" }, asker: "crumb" } },
    { action: "undo", label: "Undo", refusal: "Nothing to undo", separatorBefore: false, ask: { intent: { kind: "undo" }, asker: "crumb" } },
  ],
  onRename: () => {},
  onChangeDirectory: () => {},
  onResume: () => {},
  onSuspend: () => {},
  onDisband: () => {},
  onRetry: () => {},
  onShape: () => {},
};

const PROJECT: NonNullable<DeckBarProps["project"]> = {
  view: { id: "ws-1", name: "Personal project", moveUp: null, moveDown: { after: "ws-2" } },
  onRename: () => {},
  onMove: () => {},
  onArchive: () => {},
  onSettings: () => {},
  onClose: () => {},
  onUp: () => {},
  renameAsked: false,
  onRenameAsked: () => {},
};

const BASE: DeckBarProps = {
  project: PROJECT,
  agents: [],
  usageLiveAgents: new Set(),
  updateAction: null,
  onUpdateAction: () => {},
  level: TEAM,
  goTo: null,
  dock: null,
  pluginActions: [],
  canOpenDialog: true,
  onOpenStats: () => {},
  onOpenSkills: () => {},
  onOpenMcp: () => {},
  onOpenArtifacts: null,
  onOpenTasks: () => {},
  onOpenSettings: () => {},
  needsYou: { rows: [], onOpen: () => {} },
  notifications: null,
};

describe("DeckBar", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    document.body.innerHTML = "";
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  const render = (props: Partial<DeckBarProps> = {}) =>
    act(() => root.render(createElement(DeckBar, { ...BASE, ...props })));

  const byLabel = (label: string) =>
    host.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
  const byText = (text: string) =>
    Array.from(host.querySelectorAll<HTMLButtonElement>("button")).find(
      (button) => button.textContent === text,
    );
  const pluginRow = (count: number) =>
    Array.from({ length: count }, (_, i) => ({
      pluginId: "keepdeck.demo",
      entry: { id: `p${i}`, title: `p${i}`, run: () => {} },
    }));

  it("mounts the attention control among the places, after statistics, whatever the settings", () => {
    // Who needs you is live state, not a notification preference: the
    // control decides for itself whether it has anything to say, so the bar
    // hands it the rows even with the notification list off.
    bellProps.mockClear();
    render();
    const bell = present(host.querySelector("[data-bell]"), "the [data-bell] element");
    expect(bell.closest(".bar__group")).toBe(present(byLabel("Open skills"), "the element labelled \"Open skills\"").closest(".bar__group"));
    expect(bell.previousElementSibling?.contains(byLabel("Open statistics"))).toBe(true);
    expect(bellProps).toHaveBeenLastCalledWith({
      needsYou: BASE.needsYou,
      notifications: null,
    });
  });

  it("draws nothing for a control the caller left out", () => {
    // Presence is the composition root's decision, and the bar's only say in
    // it is a null check — so a bar handed nothing optional shows exactly the
    // controls that are never optional.
    render({ level: { kind: "teams", onAddTeam: null }, project: null });
    expect(byText("+ Member")).toBeUndefined();
    expect(byText("+ Team")).toBeUndefined();
    expect(host.querySelector(".deck__project-crumb")).toBeNull();
    expect(byLabel("Toggle dock panel")).toBeNull();
    // The artifacts door is one of these: the feature is off by default,
    // and a door to a feature that is not running leads to a refusal.
    expect(byLabel("Open artifacts")).toBeNull();
    render();
    expect(byText("+ Member")).toBeDefined();
  });

  it("carries no pane count and no build number", () => {
    // Both were answered elsewhere already — the panes are on screen, and
    // the build sits at the strip's foot. They
    // were removed rather than relocated, and their absence is the point of
    // the whole rearrangement, so it is worth an assertion.
    render();
    expect(host.querySelector(".deck__status")).toBeNull();
    expect(host.textContent).not.toMatch(/pane/);
    expect(host.textContent).not.toMatch(/\d+\.\d+\.\d+/);
  });

  it("gives quota the middle zone, alone", () => {
    // Pinned left it sat above the rail's column and read as the rail's own
    // heading; pinned right it queued behind the verbs. The centre belongs to
    // nothing else, which is the whole reason it can hold this — so "alone"
    // is asserted with the one control that used to share it present.
    render({
      updateAction: {
        label: "Update available",
        title: "Version 0.22.0 is available",
        disabled: false,
        action: { kind: "openUpdatesSettings" },
      },
    });
    expect(
      host.querySelector(".deck__bar-center [data-usage]"),
    ).not.toBeNull();
    expect(host.querySelector(".deck__bar-left [data-usage]")).toBeNull();
    expect(host.querySelector(".deck__bar-right [data-usage]")).toBeNull();
    expect(
      host.querySelector(".deck__bar-center")?.childElementCount,
    ).toBe(1);
    // The project stays on the left, where "where am I" is answered.
    expect(host.querySelector(".deck__bar-left")?.textContent).toContain(
      "Personal project",
    );
  });

  it("stands the update control among the verbs, in front of Create", () => {
    // An update is something to DO, so it belongs to the right-hand run and
    // not beside a reading of the fleet. Order is the assertion: Create keeps
    // its place against the panels, and the update leads.
    render({
      updateAction: {
        label: "Update available",
        title: "Version 0.22.0 is available",
        disabled: false,
        action: { kind: "openUpdatesSettings" },
      },
    });
    const right = present(host.querySelector(".deck__bar-right"), "the .deck__bar-right element");
    const order = Array.from(right.querySelectorAll("button")).map(
      (button) => button.textContent,
    );
    // The attention control (mocked here) leads; the update comes next.
    expect(order.indexOf("Update available")).toBe(0);
    expect(order.indexOf("+ Member")).toBe(1);
    // Its own group, so Create neither gains nor loses a neighbour when the
    // update comes and goes.
    expect(present(byText("Update available"), "the element with text \"Update available\"").closest(".bar__group")).not.toBe(
      present(byText("+ Member"), "the element with text \"+ Member\"").closest(".bar__group"),
    );
  });

  it("the tasks door is its glyph alone — no count; task news is the bell's", () => {
    render({ onOpenTasks: () => {} });
    expect(byLabel("Open tasks")?.textContent ?? "").not.toMatch(/\d/);
    expect(document.querySelector(".tasks-door__count")).toBeNull();
  });

  it("routes each control to its own callback", () => {
    // The failure this exists for: nine controls rearranged in one move, and
    // a crossed pair looks perfectly fine until somebody presses it.
    const calls: string[] = [];
    render({
      project: { ...PROJECT, onUp: () => calls.push("back") },
      level: { ...TEAM, onAddMember: () => calls.push("member") } as BarLevel,
      onOpenStats: () => calls.push("stats"),
      onOpenSkills: () => calls.push("skills"),
      onOpenMcp: () => calls.push("mcp"),
      onOpenArtifacts: () => calls.push("artifacts"),
      onOpenTasks: () => calls.push("tasks"),
      onOpenSettings: () => calls.push("settings"),
      dock: { open: false, onToggle: () => calls.push("dock") },
      goTo: { enabled: true, onOpen: () => calls.push("go to") },
    });
    act(() => byLabel("Go to")?.click());
    act(() => byLabel("Back to the teams of Personal project")?.click());
    act(() => byLabel("Add a member")?.click());
    act(() => byLabel("Toggle dock panel")?.click());
    act(() => byLabel("Open statistics")?.click());
    act(() => byLabel("Open skills")?.click());
    act(() => byLabel("Open MCP servers")?.click());
    act(() => byLabel("Open artifacts")?.click());
    act(() => byLabel("Open tasks")?.click());
    act(() => byLabel("Open settings")?.click());
    expect(calls).toEqual([
      "go to",
      "back",
      "member",
      "dock",
      "stats",
      "skills",
      "mcp",
      "artifacts",
      "tasks",
      "settings",
    ]);
    // At the teams level the one door is a new team.
    render({ level: { kind: "teams", onAddTeam: () => calls.push("team") } });
    act(() => byLabel("Start a team")?.click());
    expect(calls[calls.length - 1]).toBe("team");
  });

  it("inside a team, says where you are and offers a member — one door per level", () => {
    render();
    const left = present(host.querySelector(".deck__bar-left"), "the .deck__bar-left element");
    expect(left.querySelector(".deck__project-crumb-name")?.textContent).toBe("Personal project");
    expect(left.querySelector(".deck__team-name")?.textContent).toBe("api");
    expect(left.querySelector(".deck__team-branch")?.textContent).toContain("kd/api");
    expect(byLabel("Back to the teams of Personal project")).not.toBeNull();
    // A breadcrumb: the project's name is the way back, the team follows it.
    expect(host.querySelector(".deck__crumbs .deck__crumb-sep")).not.toBeNull();
    expect(byText("+ Member")).toBeDefined();
    expect(byText("+ Team")).toBeUndefined();
    // At the teams level none of that is said, and the door is the team's;
    // the project's name is only a name (the controller hands no way up).
    render({ level: { kind: "teams", onAddTeam: () => {} }, project: { ...PROJECT, onUp: null } });
    expect(host.querySelector(".deck__team-name")).toBeNull();
    expect(byLabel("Back to the teams of Personal project")).toBeNull();
    expect(byText("+ Member")).toBeUndefined();
    expect(byText("+ Team")).toBeDefined();
    // The project is named at both levels.
    expect(host.querySelector(".deck__project-crumb-name")?.textContent).toBe("Personal project");
  });

  it("keeps the open team's name recoverable when it does not fit", () => {
    // With the team list hidden, this is the one place the deck names the
    // open team, and a role badge answers "which teammate", not "which
    // team". So an ellipsized name here must be recoverable.
    // Asserted through the app's own tip rather than a `title` attribute,
    // because a `title` is what this WebView draws nothing for: the check has
    // to be that something SHOWS, or it pins the very trap TipButton exists
    // to document.
    const name = "a team whose name is far too long for two hundred and forty pixels";
    render({ level: { ...TEAM, name } });
    vi.useFakeTimers();
    try {
      act(() => {
        present(present(host
          .querySelector(".deck__team-name"), "the .deck__team-name element")
          .closest(".kd-tip__anchor"), "the closest .kd-tip__anchor ancestor")
          .dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
      });
      act(() => void vi.advanceTimersByTime(BAR_TIP_DELAY_MS));
      expect(document.querySelector('[role="tooltip"]')?.textContent).toBe(name);
    } finally {
      vi.useRealTimers();
    }
  });

  it("marks the team's name while the person's own layout stands, the mark telling what it is — and not on the even grid", () => {
    render({ level: { ...TEAM, mark: { glyph: "◧", tip: "Custom layout" } } });
    const mark = present(host.querySelector(".deck__team-mark"), "the layout's mark");
    expect(mark.textContent).toBe("◧");
    expect(mark.getAttribute("aria-label")).toBe("Custom layout");
    // Right after the name.
    expect(present(host.querySelector(".deck__team-name"), "the team's name").closest(".kd-tip__anchor")?.nextElementSibling).toBe(
      mark.closest(".kd-tip__anchor"),
    );
    vi.useFakeTimers();
    try {
      act(() => {
        present(mark.closest(".kd-tip__anchor"), "the mark's anchor").dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
      });
      act(() => void vi.advanceTimersByTime(BAR_TIP_DELAY_MS));
      expect(document.querySelector('[role="tooltip"]')?.textContent).toBe("Custom layout");
    } finally {
      vi.useRealTimers();
    }

    render({ level: { ...TEAM, mark: null } });
    expect(host.querySelector(".deck__team-mark")).toBeNull();
  });

  it("carries the update control's own words and its own action", () => {
    // The bar decides nothing about updates — it is handed a view and hands
    // back the action by name. Which means the whole seam is: does the label
    // reach the button, and does THAT action reach the callback.
    const acted: UpdateAction[] = [];
    render({
      updateAction: {
        label: "Update ready · Restart",
        title: "Update to 0.22.0 and restart",
        disabled: false,
        action: { kind: "restart" },
      },
      onUpdateAction: (action) => acted.push(action),
    });
    const button = present(byText("Update ready · Restart"), "the element with text \"Update ready · Restart\"");
    expect(button).toBeDefined();
    act(() => button.click());
    expect(acted).toEqual([{ kind: "restart" }]);
  });

  it("does not act on an update step that is already running", () => {
    const acted: UpdateAction[] = [];
    render({
      updateAction: {
        label: "Downloading update…",
        title: "Version 0.22.0 is available",
        disabled: true,
        action: { kind: "openUpdatesSettings" },
      },
      onUpdateAction: (action) => acted.push(action),
    });
    const button = present(byText("Downloading update…"), "the element with text \"Downloading update…\"");
    expect(button.disabled).toBe(true);
    act(() => button.click());
    expect(acted).toEqual([]);
  });

  it("says why a member is refused, in the control's own tip", () => {
    // A full team disables the door; the tip has to SAY why. Asserting that
    // an anchor exists would pass with any wording at all, this refusal
    // included by an empty one.
    render({
      level: { ...TEAM, branch: null, canAddMember: false, addMemberTitle: "Max 16 agents on a team" } as BarLevel,
    });
    expect(byText("+ Member")?.disabled).toBe(true);
    vi.useFakeTimers();
    try {
      act(() => {
        present(present(byText("+ Member"), "the element with text \"+ Member\"")
          .closest(".kd-tip__anchor"), "the closest .kd-tip__anchor ancestor")
          .dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
      });
      act(() => void vi.advanceTimersByTime(BAR_TIP_DELAY_MS));
      expect(document.querySelector('[role="tooltip"]')?.textContent).toBe(
        "Max 16 agents on a team",
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps the plugin group from growing with the plugins installed", () => {
    // Three slots, and the control that opens the rest takes one of them —
    // so four contributions leave two drawn and two folded, and a hundred
    // leave the same two.
    render({ pluginActions: pluginRow(4) });
    expect(byLabel("p0")).not.toBeNull();
    expect(byLabel("p1")).not.toBeNull();
    expect(byLabel("p2")).toBeNull();
    const overflow = byLabel("More plugin actions");
    expect(overflow).not.toBeNull();
    act(() => overflow?.click());
    expect(
      Array.from(
        document.querySelectorAll<HTMLElement>('[role="menuitem"]'),
      ).map((item) => item.textContent),
    ).toEqual(["p2", "p3"]);
  });

  it("gates the dialog destinations without touching the other controls", () => {
    // `canOpenDialog` is the modal layer's answer, and it has nothing to say
    // about adding an agent — that refusal has its own reason and its own
    // tooltip.
    render({ canOpenDialog: false });
    expect(byLabel("Open statistics")?.disabled).toBe(true);
    expect(byLabel("Open skills")?.disabled).toBe(true);
    expect(byLabel("Open settings")?.disabled).toBe(true);
    expect(byText("+ Member")?.disabled).toBe(false);
    expect(byLabel("Back to the teams of Personal project")?.disabled).toBe(false);
  });

  it("names a plugin action by its title and falls back to its initial", () => {
    // `title` is the contract's accessible name, and an icon is optional —
    // a contribution without one still has to be identifiable.
    const run = vi.fn();
    render({
      pluginActions: [
        { pluginId: "keepdeck.git", entry: { id: "sync", title: "Sync", run } },
      ],
    });
    const button = byLabel("Sync");
    expect(button?.textContent).toBe("S");
    act(() => button?.click());
    expect(run).toHaveBeenCalledOnce();
  });

  it("acts on the open team from its crumb's ⋯ — the card's own lines, the crumb's order", () => {
    const calls: unknown[] = [];
    render({
      level: {
        ...TEAM,
        onAddMember: () => calls.push(["add-member"]),
        onRename: (name) => calls.push(["rename", name]),
        onResume: () => calls.push(["resume"]),
        onSuspend: () => calls.push(["suspend"]),
        onDisband: () => calls.push(["disband"]),
        onChangeDirectory: () => calls.push(["change-directory"]),
      },
    });
    const items = () => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")];
    const open = () => act(() => present(byLabel("Team api actions"), "the team crumb's menu").click());
    open();
    expect(items().map((i) => i.textContent)).toEqual([
      "Resume teamNo agent on this team is stopped.",
      "Suspend team",
      "Add member",
      "Rename",
      "Change working directory…",
      "Disband",
      "Even gridAlready an even grid",
      "Focus",
      "UndoNothing to undo",
    ]);
    // A refused line says why and does nothing — the menu stays open on it.
    act(() => items()[0].click());
    expect(calls).toEqual([]);
    expect(items()).toHaveLength(9);
    act(() => items()[1].click());
    open();
    act(() => items()[2].click());
    open();
    act(() => items()[5].click());
    open();
    act(() => items()[4].click());
    open();
    act(() => items()[3].click());
    const input = present(host.querySelector<HTMLInputElement>("input[aria-label='Rename team']"), "the team's rename field");
    expect(input.value).toBe("api");
    act(() => {
      present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "the value setter").set, "the value setter").call(input, " platform ");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    expect(calls).toEqual([["suspend"], ["add-member"], ["disband"], ["change-directory"], ["rename", "platform"]]);
  });

  it("asks the team's arrangement what a line of its crumb's ⋯ asks — a refused line, grey with why, asks nothing", () => {
    const asked: unknown[] = [];
    render({ level: { ...TEAM, onShape: (ask) => asked.push(ask) } });
    const items = () => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")];
    const open = () => act(() => present(byLabel("Team api actions"), "the team crumb's menu").click());
    // By name: the team's other acts may grow and move the shape's lines.
    const line = (label: string) => present(items().find((i) => i.textContent?.startsWith(label)), `the "${label}" line`);
    open();
    // The shape's lines stand apart from the team's acts, behind one rule.
    const separators = [...document.querySelectorAll("[role='separator']")];
    expect(separators).toHaveLength(1);
    expect(separators[0].nextElementSibling?.textContent).toBe("Even gridAlready an even grid");
    for (const label of ["Even grid", "Undo"]) {
      expect(line(label).getAttribute("aria-disabled")).toBe("true");
      act(() => line(label).click());
    }
    expect(asked).toEqual([]);
    act(() => line("Focus").click());
    expect(asked).toEqual([{ intent: { kind: "leadOthers" }, asker: "crumb" }]);
    // Each line asks its own.
    render({
      level: {
        ...TEAM,
        menu: TEAM.menu.map((item) => ({ ...item, refusal: null })),
        onShape: (ask) => asked.push(ask),
      },
    });
    open();
    act(() => line("Even grid").click());
    open();
    act(() => line("Undo").click());
    expect(asked).toEqual([
      { intent: { kind: "leadOthers" }, asker: "crumb" },
      { intent: { kind: "evenGrid" }, asker: "crumb" },
      { intent: { kind: "undo" }, asker: "crumb" },
    ]);
  });

  it("drops a team rename left open when another team comes on screen", () => {
    render();
    act(() => {
      present(host.querySelector(".deck__team-name"), "the team's name").dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    });
    expect(host.querySelector("input[aria-label='Rename team']")).not.toBeNull();
    render({ level: { ...TEAM, teamId: "team-2", name: "web" } });
    expect(host.querySelector("input[aria-label='Rename team']")).toBeNull();
    expect(host.querySelector(".deck__team-name")?.textContent).toBe("web");
  });

  it("renames, moves, archives and closes the project from its crumb's menu", () => {
    const calls: unknown[] = [];
    render({
      project: {
        ...PROJECT,
        onRename: (name) => calls.push(["rename", name]),
        onMove: (to) => calls.push(["move", to]),
        onArchive: () => calls.push(["archive"]),
        onSettings: () => calls.push(["settings"]),
        onClose: () => calls.push(["close"]),
      },
    });
    const items = () => [...document.querySelectorAll<HTMLButtonElement>("[role='menuitem']")];
    act(() => present(byLabel("Project Personal project actions"), "the element labelled \"Project Personal project actions\"").click());
    expect(items().map((i) => i.textContent)).toEqual([
      "Rename",
      "Move up",
      "Move down",
      "Project settings",
      "Archive",
      "Close project",
    ]);
    act(() => items()[2].click());
    act(() => present(byLabel("Project Personal project actions"), "the element labelled \"Project Personal project actions\"").click());
    act(() => items()[3].click());
    act(() => present(byLabel("Project Personal project actions"), "the element labelled \"Project Personal project actions\"").click());
    act(() => items()[4].click());
    act(() => present(byLabel("Project Personal project actions"), "the element labelled \"Project Personal project actions\"").click());
    act(() => items()[5].click());
    act(() => present(byLabel("Project Personal project actions"), "the element labelled \"Project Personal project actions\"").click());
    act(() => items()[0].click());
    const input = present(host.querySelector<HTMLInputElement>("input[aria-label='Project name']"), "the input[aria-label='Project name'] element");
    expect(input.value).toBe("Personal project");
    act(() => {
      present(present(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value"), "the value setter").set, "the value setter").call(input, " Work ");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    act(() => input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    expect(calls).toEqual([["move", { after: "ws-2" }], ["settings"], ["archive"], ["close"], ["rename", "Work"]]);
  });

  it("opens the rename field when a mark's menu asked for it, and takes the ask back", () => {
    const onRenameAsked = vi.fn();
    render({ project: { ...PROJECT, renameAsked: true, onRenameAsked } });
    const input = present(host.querySelector<HTMLInputElement>("input[aria-label='Project name']"), "the rename field");
    expect(input.value).toBe("Personal project");
    expect(onRenameAsked).toHaveBeenCalledOnce();
  });

  it("renames the project on a double-click at the cards, never inside a team", () => {
    // Inside a team the name is the way back, and a double-click would first
    // fire the click that leaves the team.
    const renameField = () => host.querySelector("input[aria-label='Project name']");
    const dblclick = () =>
      act(() => {
        present(host.querySelector(".deck__project-crumb-name"), "the .deck__project-crumb-name element").dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
      });
    render({ level: { kind: "teams", onAddTeam: null }, project: { ...PROJECT, onUp: null } });
    dblclick();
    expect(renameField()).not.toBeNull();
    render({ project: { ...PROJECT, view: { ...PROJECT.view, id: "ws-2" } } });
    dblclick();
    expect(renameField()).toBeNull();
  });
});
