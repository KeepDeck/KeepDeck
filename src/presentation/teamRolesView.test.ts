import { describe, expect, it } from "vitest";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { Role } from "../ipc/generated/roles/Role";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { newRoleShape, offersRepeatable, roleEditorView, STANDING_OPTIONS, teamRolesView } from "./teamRolesView";

const role = (id: string): Role => {
  const found = shipped.roles.find((candidate) => candidate.id === id);
  if (!found) throw new Error(`no ${id} in the shipped catalog`);
  return found;
};

const docs: Role = { ...role("impl"), id: "docs", label: "Docs", origin: "own", stored: true };

describe("teamRolesView", () => {
  it("notes a role of one's own, an edited built-in, and a built-in whose file briefs nobody", () => {
    const catalog: RoleCatalog = {
      ...shipped,
      roles: [
        ...shipped.roles.map((shippedRole) =>
          shippedRole.id === "lead"
            ? { ...shippedRole, origin: "edited" as const, stored: true }
            : shippedRole.id === "tester"
              ? { ...shippedRole, stored: true }
              : shippedRole,
        ),
        docs,
      ],
    };
    const notes = Object.fromEntries(teamRolesView(catalog).rows.map((row) => [row.role.id, row.note]));
    expect(notes).toMatchObject({ lead: "edited", tester: "unreadable — see above", impl: null, docs: "yours" });
  });

  it("lists as orphans only the files that brief nobody under no role", () => {
    const catalog: RoleCatalog = {
      ...shipped,
      problems: [
        { kind: "builtInUnreadable", id: "tester", fault: { kind: "unparsed", code: "notJson" } },
        { kind: "unreadable", id: "Docs", fault: { kind: "badId", code: "notAnAddress" } },
        { kind: "notReadBack" },
      ],
    };
    const view = teamRolesView(catalog);
    expect(view.orphans).toEqual(["Docs"]);
    expect(view.problems.map((line) => line.text)).toEqual([
      "tester: the file is not valid JSON — using the built-in texts",
      "Docs: a role id is typed as an address: lowercase letters, digits and dashes, starting with a letter",
      expect.stringContaining("could not be re-read"),
    ]);
  });

  it("carries whether a change can be asked", () => {
    expect(teamRolesView(shipped).writable).toBe(true);
    expect(teamRolesView({ ...shipped, writable: false }).writable).toBe(false);
  });
});

describe("roleEditorView", () => {
  it("offers a reset where a file stands under a built-in, and none where none does", () => {
    expect(roleEditorView({ ...role("lead"), stored: true })).toEqual({ removal: "Reset to default", ownShape: false });
    expect(roleEditorView(role("lead"))).toEqual({ removal: null, ownShape: false });
  });

  it("offers a role of one's own its deletion and its shape, and a new role its shape", () => {
    expect(roleEditorView(docs)).toEqual({ removal: "Delete role", ownShape: true });
    expect(roleEditorView(null)).toEqual({ removal: null, ownShape: true });
  });

  it("asks whether a team may hold several of a role only where it may, and asks a head held once", () => {
    // The standing picked already says one per team: a box left ticked
    // from before would be refused on save.
    expect(offersRepeatable("leads")).toBe(false);
    expect(offersRepeatable("reports")).toBe(true);
    expect(newRoleShape({ standing: "leads", repeatable: true })).toEqual({ repeatable: false, standing: "leads", grants: [] });
    expect(newRoleShape({ standing: "peer", repeatable: true })).toEqual({ repeatable: true, standing: "peer", grants: [] });
    expect(STANDING_OPTIONS.map((option) => option.value)).toEqual(["leads", "reports", "peer"]);
  });
});
