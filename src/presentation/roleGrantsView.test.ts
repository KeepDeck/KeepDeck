import { describe, expect, it } from "vitest";
import type { Capability } from "../ipc/generated/roles/Capability";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { Role } from "../ipc/generated/roles/Role";
import { CAPABILITY_WORDS } from "./roleCatalogWords";
import { BUILT_IN_GRANTS_HINT, GRANTS_HINT, grantsView, withGrant } from "./roleGrantsView";
import { draftOf, FRESH_DRAFT } from "./teamRolesView";

const EVERY: Capability[] = ["assignWork", "manageRoster", "createRoles", "manageAgents", "manageBoard"];

const lead = (): Role => {
  const found = shipped.roles.find((role) => role.id === "lead");
  if (!found) throw new Error("no lead in the shipped catalog");
  return found;
};

describe("grantsView", () => {
  it("shows one box per power, in the words a file's hint uses, ticked for what a role of one's own grants, each flip keeping the rest", () => {
    const pm: Role = { ...lead(), id: "pm", origin: "own", grants: ["manageBoard", "assignWork"] };
    const view = grantsView(draftOf(pm), pm);
    expect(view.rows.map((row) => row.power)).toEqual(EVERY);
    expect(view.rows.filter((row) => row.ticked).map((row) => row.power)).toEqual(["assignWork", "manageBoard"]);
    for (const row of view.rows) expect(row.label.toLowerCase()).toBe(CAPABILITY_WORDS[row.power]);
    const flip = (power: Capability) => view.rows.find((row) => row.power === power)?.flipped;
    expect(flip("createRoles")).toEqual(["assignWork", "createRoles", "manageBoard"]);
    expect(flip("assignWork")).toEqual(["manageBoard"]);
    expect(view.hint).toBe(GRANTS_HINT);
  });

  it("starts a new role with no box ticked", () => {
    expect(grantsView(FRESH_DRAFT, null).rows.some((row) => row.ticked)).toBe(false);
  });

  it("shows a built-in's powers to read, no box to flip", () => {
    const view = grantsView(draftOf(lead()), lead());
    expect(view.rows.filter((row) => row.ticked).map((row) => row.power)).toEqual(EVERY.filter((power) => lead().grants.includes(power)));
    expect(view.rows.every((row) => row.flipped === null)).toBe(true);
    expect(view.hint).toBe(BUILT_IN_GRANTS_HINT);
  });
});

describe("withGrant", () => {
  it("ticks or clears one power, the rest as they were, in the boxes' order", () => {
    expect(withGrant(["manageBoard"], "assignWork", true)).toEqual(["assignWork", "manageBoard"]);
    expect(withGrant(["assignWork", "manageBoard"], "assignWork", false)).toEqual(["manageBoard"]);
    expect(withGrant([], "createRoles", false)).toEqual([]);
  });
});
