// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { UsageRepairFeed, UsageRepairSnapshot } from "../../app/usageRepairFeed";
import { REPAIR } from "../../presentation/stats/repairView";
import { repairRow, repairsOf } from "../../presentation/stats/repairView.testSupport";
import { RepairPanel } from "./RepairPanel";

const { session, model, quarter, tokens } = repairRow();
const OTHER = { agent: "claude", id: "other" };

describe("the screen of what was counted twice", () => {
  let root: Root;
  let host: HTMLElement;
  const decided = () => Promise.resolve();
  const feed = {
    apply: vi.fn<UsageRepairFeed["apply"]>(decided),
    keep: vi.fn<UsageRepairFeed["keep"]>(decided),
    undo: vi.fn<UsageRepairFeed["undo"]>(decided),
    forget: vi.fn<UsageRepairFeed["forget"]>(),
  };
  const onClose = vi.fn();

  beforeEach(() => {
    vi.clearAllMocks();
    document.body.innerHTML = "<div id='host'></div>";
    host = present(document.getElementById("host"), "the host");
    root = createRoot(host);
  });
  afterEach(() => act(() => root.unmount()));

  const show = (over: Partial<UsageRepairSnapshot>) =>
    act(() =>
      root.render(
        <RepairPanel
          snapshot={{ repairs: repairsOf({ offered: [repairRow(), repairRow({ session: OTHER })] }), busy: false, last: null, copy: null, ...over }}
          feed={feed}
          backups={false}
          onClose={onClose}
        />,
      ),
    );
  const button = (label: string) => present([...host.querySelectorAll("button")].find(({ textContent }) => textContent === label), `the button ${label}`);
  const click = (element: HTMLElement) => act(() => element.click());
  const ticks = () => [...host.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];

  it("hands over the lines with a tick, to be taken out or kept", () => {
    show({});
    expect(ticks().map(({ checked }) => checked)).toEqual([true, true]);
    click(present(ticks()[1], "the second tick"));
    click(button(REPAIR.apply));
    expect(feed.apply).toHaveBeenCalledWith([{ kind: "offered", session, model, quarter, tokens }]);
    click(button(REPAIR.keep));
    expect(feed.keep).toHaveBeenCalledWith([{ session, model, quarter, tokens }]);
    click(present(ticks()[0], "the first tick"));
    expect([button(REPAIR.apply).disabled, button(REPAIR.keep).disabled]).toEqual([true, true]);
  });

  it("decides nothing when it is closed", () => {
    show({});
    click(button(REPAIR.close));
    expect(onClose).toHaveBeenCalledOnce();
    for (const decision of [feed.apply, feed.keep, feed.undo]) expect(decision).not.toHaveBeenCalled();
  });

  it("takes no second decision while one is carried out", () => {
    show({ busy: true });
    expect([button(REPAIR.apply), button(REPAIR.keep), ...ticks()].every(({ disabled }) => disabled)).toBe(true);
    expect(button(REPAIR.close).disabled).toBe(false);
  });

  it("puts back what was taken out, and takes out what was kept", () => {
    const decided = [
      { id: 2, decision: "applied" as const, row: repairRow() },
      { id: 1, decision: "kept" as const, row: repairRow() },
    ];
    show({ repairs: repairsOf({ decided }) });
    click(button(REPAIR.undo));
    expect(feed.undo).toHaveBeenCalledWith([2]);
    click(button(REPAIR.applyLater));
    expect(feed.apply).toHaveBeenCalledWith([{ kind: "decided", id: 1 }]);
  });

  it("says what became of a decision until it is left", () => {
    show({ last: { did: "keep", outcome: { kind: "decided", done: [1], notDone: [], copy: null } } });
    expect(host.querySelector('[role="status"]')?.textContent).toBe("1 entry kept as it was.");
    expect(feed.forget).not.toHaveBeenCalled();
    act(() => root.render(null));
    expect(feed.forget).toHaveBeenCalledOnce();
  });
});
