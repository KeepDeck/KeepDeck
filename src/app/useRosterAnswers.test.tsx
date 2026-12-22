// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Admission } from "../ipc/generated/roles/Admission";
import type { Judged } from "../ipc/generated/roles/Judged";
import type { OpenRole } from "../ipc/generated/roles/OpenRole";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import type { Seat } from "../ipc/generated/roles/Seat";
import type { RoleChoice } from "../presentation/roleChoiceView";

/** The role doors, as the feeds ask them: each ask held until the test
 * answers it. */
const doors = vi.hoisted(() => ({ open: vi.fn(), carry: vi.fn(), boardRunners: vi.fn() }));
vi.mock("../ipc/roles", () => ({ rosterDoors: doors }));
/** The catalog the page holds. */
const page = vi.hoisted(() => ({ catalog: null as RoleCatalog | null }));
vi.mock("./useRoleCatalog", () => ({ useRoleCatalog: () => page.catalog }));

import { shipped } from "../ipc/generated/roles/catalogExamples";
import { useBoardRunner, useCarried, useRoleChoice, type CarryAsk } from "./useRosterAnswers";

const named = (fingerprint: string): RoleCatalog => ({ ...shipped, fingerprint });

/** An answer held back until the test gives it. */
function pending<T>() {
  let give!: (judged: Judged<T>) => void;
  const promise = new Promise<Judged<T>>((resolve) => {
    give = resolve;
  });
  return { promise, give };
}

const LED: OpenRole[] = [{ role: "impl", address: "impl-2" }];

const seat = (address: string): Seat => ({ address, roleId: null });
const seats = (...addresses: string[]): Seat[] => addresses.map(seat);

describe("the feeds of the role catalog's answers about a team", () => {
  let root: Root;
  let choice: RoleChoice | null = null;
  let carried: ReadonlyMap<string, Admission> = new Map();

  function Choice({ held }: { held: readonly Seat[] }) {
    choice = useRoleChoice(held);
    return null;
  }
  function Carried({ asks }: { asks: ReadonlyMap<string, CarryAsk> }) {
    carried = useCarried(asks);
    return null;
  }
  const offered = () => choice?.optionsFor("x").map((option) => option.value);

  beforeEach(() => {
    document.body.innerHTML = "<div id='host'></div>";
    const host = document.getElementById("host");
    if (!host) throw new Error("no host");
    root = createRoot(host);
    doors.open.mockReset();
    doors.carry.mockReset();
    page.catalog = named("c-1");
  });
  afterEach(() => act(() => root.unmount()));

  it("asks no door for a team with nobody on it: the snapshot says what one takes", () => {
    act(() => root.render(createElement(Choice, { held: [] })));
    expect(offered()).toEqual(["lead", "peer"]);
    expect(doors.open).not.toHaveBeenCalled();
  });

  it("says it is reading until the catalog answers, asks once, and then offers what it answered", async () => {
    const answer = pending<OpenRole[]>();
    doors.open.mockReturnValue(answer.promise);
    act(() => root.render(createElement(Choice, { held: seats("lead", "impl-1") })));
    expect(choice?.unpickedHint).toBe("Reading which roles this team takes…");
    expect(offered()).toEqual([]);
    act(() => root.render(createElement(Choice, { held: seats("lead", "impl-1") })));
    expect(doors.open).toHaveBeenCalledTimes(1);
    expect(doors.open).toHaveBeenLastCalledWith(seats("lead", "impl-1"));
    await act(async () => answer.give({ catalog: "c-1", verdict: LED }));
    expect(offered()).toEqual(["impl"]);
    expect(choice?.addressFor("impl")).toBe("impl-2");
  });

  it("holds back an answer reached against another catalog than the page holds, and shows it once the page holds that one", async () => {
    const newer = pending<OpenRole[]>();
    doors.open.mockReturnValueOnce(newer.promise);
    act(() => root.render(createElement(Choice, { held: seats("lead") })));
    await act(async () => newer.give({ catalog: "c-2", verdict: LED }));
    expect(offered()).toEqual([]);
    // The page is told the catalog the answer named: asked again, and the
    // answer it already has is shown meanwhile.
    doors.open.mockReturnValueOnce(new Promise(() => {}));
    page.catalog = named("c-2");
    act(() => root.render(createElement(Choice, { held: seats("lead") })));
    expect(offered()).toEqual(["impl"]);
  });

  it("asks again when the team's seats change, and shows no answer of the old ones for the new", async () => {
    const first = pending<OpenRole[]>();
    doors.open.mockReturnValueOnce(first.promise);
    act(() => root.render(createElement(Choice, { held: seats("lead") })));
    await act(async () => first.give({ catalog: "c-1", verdict: LED }));
    doors.open.mockReturnValueOnce(new Promise(() => {}));
    act(() => root.render(createElement(Choice, { held: seats("lead", "impl-2") })));
    expect(doors.open).toHaveBeenLastCalledWith(seats("lead", "impl-2"));
    expect(offered()).toEqual([]);
  });

  it("says who runs a team's board, the first of them, once the catalog answers — and nobody when it names none", async () => {
    let runner: Seat | null | undefined;
    function Runner({ held }: { held: readonly Seat[] }) {
      runner = useBoardRunner(held);
      return null;
    }
    const some = pending<Seat[]>();
    doors.boardRunners.mockReturnValueOnce(some.promise).mockResolvedValueOnce({ catalog: "c-1", verdict: [] });
    act(() => root.render(createElement(Runner, { held: seats("peer-1", "peer-2") })));
    expect(runner).toBeUndefined();
    await act(async () => some.give({ catalog: "c-1", verdict: seats("peer-1", "peer-2") }));
    expect(runner).toEqual(seat("peer-1"));
    await act(async () => root.render(createElement(Runner, { held: seats("impl-1") })));
    expect(runner).toBeNull();
  });

  it("gives each carry the catalog's answer by its key, and none under another catalog", async () => {
    const mine = pending<Admission>();
    const other = pending<Admission>();
    doors.carry.mockReturnValueOnce(mine.promise).mockReturnValueOnce(other.promise);
    const asks = new Map<string, CarryAsk>([
      ["pane-1", { held: seats("lead"), seat: seat("lead") }],
      ["pane-2", { held: [], seat: seat("impl-1") }],
    ]);
    act(() => root.render(createElement(Carried, { asks })));
    expect(carried.size).toBe(0);
    expect(doors.carry).toHaveBeenCalledWith(seats("lead"), seat("lead"));
    await act(async () => {
      mine.give({ catalog: "c-1", verdict: { kind: "admitted", seat: seat("lead") } });
      other.give({ catalog: "c-9", verdict: { kind: "admitted", seat: seat("impl-1") } });
    });
    expect([...carried.keys()]).toEqual(["pane-1"]);
    expect(carried.get("pane-1")).toEqual({ kind: "admitted", seat: seat("lead") });
  });
});
