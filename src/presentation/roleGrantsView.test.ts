import { describe, expect, it } from "vitest";
import type { Capability } from "../ipc/generated/roles/Capability";
import { CAPABILITY_WORDS } from "./roleCatalogWords";
import { grantRows, withGrant } from "./roleGrantsView";

const EVERY: Capability[] = ["assignWork", "manageRoster", "createRoles", "spawnAgents", "manageBoard"];

describe("grantRows", () => {
  it("shows one box per power, in the words a file's hint uses, ticked for what the role grants", () => {
    const rows = grantRows(["manageBoard", "assignWork"], true);
    expect(rows.map((row) => row.power)).toEqual(EVERY);
    expect(rows.filter((row) => row.ticked).map((row) => row.power)).toEqual(["assignWork", "manageBoard"]);
    for (const row of rows) {
      expect(row.label.toLowerCase()).toBe(CAPABILITY_WORDS[row.power]);
      expect(row.editable).toBe(true);
    }
  });

  it("shows a built-in's powers to read, none of them to change", () => {
    expect(grantRows(EVERY, false).every((row) => row.ticked && !row.editable)).toBe(true);
  });
});

describe("withGrant", () => {
  it("ticks or clears one power, the rest as they were, in the boxes' order", () => {
    expect(withGrant(["manageBoard"], "assignWork", true)).toEqual(["assignWork", "manageBoard"]);
    expect(withGrant(["assignWork", "manageBoard"], "assignWork", false)).toEqual(["manageBoard"]);
    expect(withGrant([], "createRoles", false)).toEqual([]);
  });
});
