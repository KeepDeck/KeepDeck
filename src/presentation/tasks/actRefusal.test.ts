import { describe, expect, it } from "vitest";
import { LINKS_ROW_KEY, refusalRowKey } from "./cardRows";
import type { Notice } from "../../ipc/generated/tasks/Notice";
import { refusalAfter, refusalView, saysTransferRefused, withdrawnRefusal, type ActRefusal, type HeldRefusal, type OpenCard, type OpenPanel, type Place, type RefusalEvent } from "./actRefusal";

const ON_TASK: Place = { task: "task-1", team: "team-1", composing: false };
const WHY = { kind: "refused", refusal: { kind: "self-blocker" } } as const;
const WORDS = "A task cannot block itself";
const onTask = (over: Partial<ActRefusal> = {}): ActRefusal => ({ act: "task", taskId: "task-1", field: "blocked-by", why: WHY, ...over });

describe("a refusal the dialog holds", () => {
  const held: HeldRefusal = { place: ON_TASK, refusal: onTask() };

  it.each<[string, RefusalEvent, ActRefusal | null]>([
    ["stands while the person stays", { type: "at", place: { ...ON_TASK } }, onTask()],
    ["goes with another task", { type: "at", place: { ...ON_TASK, task: "task-2" } }, null],
    ["goes with the card put away", { type: "at", place: { ...ON_TASK, task: null } }, null],
    ["goes with another team", { type: "at", place: { ...ON_TASK, team: "team-2" } }, null],
    ["goes with the form opened", { type: "at", place: { ...ON_TASK, composing: true } }, null],
    ["goes with its ×", { type: "dismissed" }, null],
    ["goes with an act done", { type: "done" }, null],
    ["gives way to the next", { type: "refused", refusal: onTask({ field: "title" }) }, onTask({ field: "title" })],
  ])("%s", (_name, event, left) => {
    expect(refusalAfter(held, event).refusal).toEqual(left);
  });

  it("that comes after the person moved on stands where they are, until they move again", () => {
    const moved = refusalAfter({ place: ON_TASK, refusal: null }, { type: "at", place: { ...ON_TASK, task: "task-2" } });
    const late = refusalAfter(moved, { type: "refused", refusal: onTask() });
    expect(refusalAfter(late, { type: "at", place: { ...ON_TASK, task: "task-2" } }).refusal).toEqual(onTask());
    expect(refusalAfter(late, { type: "at", place: ON_TASK }).refusal).toBeNull();
  });
});

describe("a change withdrawn", () => {
  const notice = (over: Partial<Notice>): Notice => ({ id: 1, rev: 2, tasks: ["task-1"], by: { kind: "person" }, asked: { kind: "move", to: "done" }, refusal: { kind: "self-blocker" }, ...over });

  it("is said as a refusal when it was the person's own, the last of several, at the status of a move", () => {
    const byAgent = notice({ id: 3, tasks: ["task-9"], by: { kind: "role", address: "impl-1" } });
    expect(withdrawnRefusal([notice({ tasks: ["task-8"] }), notice({ id: 2 }), byAgent])).toEqual({
      act: "task",
      taskId: "task-1",
      field: "status",
      why: { kind: "withdrawn", asked: { kind: "move", to: "done" }, refusal: { kind: "self-blocker" } },
    });
    expect(withdrawnRefusal([byAgent])).toBeNull();
    // A task that never was is told by its number, not in the form.
    expect(withdrawnRefusal([notice({ asked: { kind: "create" } })])).toMatchObject({ act: "task", taskId: "task-1", field: null });
  });
});

describe("where a refusal is said", () => {
  const card = (over: Partial<OpenCard> = {}): OpenPanel => ({
    kind: "card",
    card: { id: "task-1", ...over },
    transferConfirm: false,
  });

  it("is the field the person touched, on its task's card", () => {
    expect(refusalView(onTask(), card())).toEqual({ at: "field", field: "blocked-by", words: WORDS });
    // The change is made on the other task: the field touched is this card's.
    expect(refusalView(onTask({ field: "blocks" }), card())).toEqual({ at: "field", field: "blocks", words: WORDS });
    // A transfer's, in its confirm while that is up; without it, on the card.
    const transfer = onTask({ field: "transfer" });
    const open = card();
    expect(refusalView(transfer, open?.kind === "card" ? { ...open, transferConfirm: true } : open)).toEqual({ at: "field", field: "transfer", words: WORDS });
    expect(refusalView(transfer, open)?.at).toBe("card");
  });

  it("is the card's own line for an act of no field, and its links for one of its parent", () => {
    expect(refusalView(onTask({ field: null }), card())).toEqual({ at: "card", words: WORDS });
    expect(refusalView(onTask({ field: "parent" }), card())).toEqual({ at: "field", field: "parent", words: WORDS });
    expect(refusalRowKey("parent", false)).toBe(LINKS_ROW_KEY);
  });

  it("is said of a label and an artifact in the row they stand in: the brief's on a narrow card, the status's on a roomy one", () => {
    for (const field of ["label", "artifact"] as const) expect([false, true].map((roomy) => refusalRowKey(field, roomy))).toEqual(["story", "keys"]);
  });

  it("is said by the task's id once its card is not the one open: first in the panel over the head, or in the head", () => {
    const words = `task-1: ${WORDS}`;
    expect(refusalView(onTask(), card({ id: "task-2" }))).toEqual({ at: "panel", words });
    expect(refusalView(onTask(), { kind: "form" })).toEqual({ at: "panel", words });
    expect(refusalView(onTask(), null)).toEqual({ at: "head", words });
    // One found and handed on: in the confirm that asked, over any panel.
    const transfer = onTask({ field: "transfer" });
    expect(refusalView(transfer, card({ id: "task-2" }), "task-1")).toEqual({ at: "confirm", words: WORDS });
    expect(refusalView(onTask(), null, "task-1")).toEqual({ at: "head", words });
  });

  it("of a transfer goes with its confirm, the open task's or a found one's, and no other does", () => {
    const words = WORDS;
    expect([saysTransferRefused({ at: "confirm", words }), saysTransferRefused({ at: "field", field: "transfer", words })]).toEqual([true, true]);
    expect([null, { at: "field", field: "parent", words } as const, { at: "card", words } as const, { at: "head", words } as const].map(saysTransferRefused)).toEqual([false, false, false, false]);
  });

  it("is the form for a task it could not make, and away from the form names it", () => {
    const create: ActRefusal = { act: "create", taskId: null, field: null, why: WHY };
    expect(refusalView(create, { kind: "form" })).toEqual({ at: "form", words: WORDS });
    expect(refusalView(create, card())).toEqual({ at: "panel", words: `New task: ${WORDS}` });
    expect(refusalView(create, null)).toEqual({ at: "head", words: `New task: ${WORDS}` });
  });

  it("is the head for the database's restore, and nothing with nothing refused", () => {
    expect(refusalView({ act: "restore", taskId: null, field: null, why: { kind: "store", error: { code: "diskFull" } } }, null)).toEqual({ at: "head", words: "The disk is full" });
    expect(refusalView(null, card())).toBeNull();
  });
});
