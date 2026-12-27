import { describe, expect, it } from "vitest";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { Role } from "../ipc/generated/roles/Role";
import type { RoleCatalog } from "../ipc/generated/roles/RoleCatalog";
import { STANDING_WORDS } from "./rolePlaceView";
import { draftOf, FRESH_DRAFT, ROLE_FORM_WORDS, roleChangeOf, roleEditorView, teamRolesView } from "./teamRolesView";

const role = (id: string): Role => {
  const found = shipped.roles.find((candidate) => candidate.id === id);
  if (!found) throw new Error(`no ${id} in the shipped catalog`);
  return found;
};

const docs: Role = { ...role("impl"), id: "docs", pseudonym: "docs", label: "Docs", origin: "own", stored: true };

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

  it("shows each role at the addresses its holders answer to, its id only where they do not say it", () => {
    const deep: Role = { ...docs, id: "deep-reviewer", pseudonym: "reviewer" };
    const rows = Object.fromEntries(teamRolesView({ ...shipped, roles: [...shipped.roles, docs, deep] }).rows.map((row) => [row.role.id, row]));
    expect(rows.lead).toMatchObject({ address: "lead", id: null, standing: STANDING_WORDS.leads });
    expect(rows.impl).toMatchObject({ address: "impl-1, impl-2, …", id: null, standing: STANDING_WORDS.reports });
    expect(rows.docs).toMatchObject({ address: "docs-1, docs-2, …", id: null });
    expect(rows["deep-reviewer"]).toMatchObject({ address: "reviewer-1, reviewer-2, …", id: "deep-reviewer", standing: STANDING_WORDS.reports });
  });

  it("says a member sits at its role's pseudonym, a head always at the head's address, and names every role", () => {
    const hint = teamRolesView({ ...shipped, head: "top", roles: [...shipped.roles, docs] }).teamHint;
    expect(hint).toContain("where it sits is the role's pseudonym — the address teammates write to");
    expect(hint).toContain("as a role that heads the team always sits at top.");
    expect(hint).toContain("An address is one member, whichever role is on it.");
    expect(hint).toContain("exactly one head: the built-in lead, or a role of yours that heads the team");
    expect(hint).toContain(`give each a role — ${[...shipped.roles.map((shippedRole) => shippedRole.label), "Docs"].join(", ")}.`);
    expect(hint).toContain("make everyone a peer for a flat team");
  });

  it("names the built-ins as the catalog it is given labels them, not as the page last heard", () => {
    const relabelled = shipped.roles.map((shippedRole) =>
      shippedRole.standing === "leads" ? { ...shippedRole, label: "Captain" } : shippedRole.standing === "peer" ? { ...shippedRole, label: "Mate" } : shippedRole,
    );
    const hint = teamRolesView({ ...shipped, roles: relabelled }).teamHint;
    expect(hint).toContain("the built-in captain, or a role of yours");
    expect(hint).toContain("make everyone a mate for a flat team");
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
    expect(roleEditorView({ ...role("lead"), stored: true })).toMatchObject({ removal: "Reset to default", ownShape: false });
    expect(roleEditorView(role("lead"))).toMatchObject({ removal: null, ownShape: false });
  });

  it("offers a role of one's own its deletion and its shape, and a new role its shape", () => {
    expect(roleEditorView(docs)).toMatchObject({ removal: "Delete role", ownShape: true });
    expect(roleEditorView(null)).toMatchObject({ removal: null, ownShape: true });
  });

  it("says its holders' addresses at the role's pseudonym, and none for a role not made yet", () => {
    const deep: Role = { ...docs, id: "deep-reviewer", pseudonym: "reviewer" };
    expect(roleEditorView(deep).several).toBe("a team may hold several (reviewer-1, reviewer-2, …)");
    expect(roleEditorView(docs).several).toBe("a team may hold several (docs-1, docs-2, …)");
    // Its address is the catalog's to make, from a label not saved yet.
    expect(roleEditorView(null).several).toBe("a team may hold several, each at a number of its own (1, 2, …)");
  });

  it("shows a new role's empty label an example of what a label is", () => {
    expect(ROLE_FORM_WORDS.labelExample).toBe("e.g. Deep Reviewer");
  });

  it("says a new label moves no address, for a role made — built-in or one's own", () => {
    const deep: Role = { ...docs, id: "deep-reviewer", pseudonym: "reviewer" };
    expect(roleEditorView(deep).addressStays).toBe("The address stays reviewer-1, reviewer-2, … — a label changes what people read, not where its holders sit.");
    expect(roleEditorView(role("lead")).addressStays).toBe("The address stays lead — a label changes what people read, not where its holders sit.");
    expect(roleEditorView(null).addressStays).toBeNull();
  });

});

describe("the role editor's draft", () => {
  it("opens a role on its texts, its place and its powers, and a new one on a place of its own under the lead, granting nothing", () => {
    const deep: Role = { ...docs, coreLines: 0, id: "deep-reviewer", pseudonym: "reviewer", grants: ["manageBoard"] };
    // Written before a charter had a core: all of it is details.
    expect(draftOf(deep)).toEqual({ label: "Docs", summary: deep.summary, core: "", details: deep.charter.join("\n"), place: { kind: "implements", pseudonym: "reviewer" }, grants: ["manageBoard"] });
    const cored: Role = { ...docs, charter: ["You READ.", "Ask first.", "You do not ship."], coreLines: 2 };
    expect(draftOf(cored)).toMatchObject({ core: "You READ.\nAsk first.", details: "You do not ship." });
    expect(draftOf(docs).place).toEqual({ kind: "declares", standing: "reports", repeatable: true });
    // A built-in's powers are the deck's: the draft holds none to send.
    expect(draftOf(role("lead")).grants).toBeNull();
    expect(FRESH_DRAFT).toEqual({ label: "", summary: "", core: "", details: "", place: { kind: "declares", standing: "reports", repeatable: true }, grants: [] });
  });

  it("asks a new role at the place picked, granting what is ticked; an own role's edit with its powers; a built-in's with none", () => {
    const draft = { label: "Deep Reviewer", summary: "reads", core: "You READ.", details: "You do not ship.", place: { kind: "implements", pseudonym: "reviewer" }, grants: ["manageBoard"] } as const;
    const ticked = { ...draft, grants: [...draft.grants] };
    expect(roleChangeOf({ kind: "create" }, ticked)).toEqual({ kind: "create", label: "Deep Reviewer", summary: "reads", core: "You READ.", details: "You do not ship.", shape: { place: draft.place, grants: ["manageBoard"] } });
    expect(roleChangeOf({ kind: "edit", id: "deep-reviewer" }, ticked)).toEqual({ kind: "edit", id: "deep-reviewer", label: "Deep Reviewer", summary: "reads", core: "You READ.", details: "You do not ship.", grants: ["manageBoard"] });
    expect(roleChangeOf({ kind: "edit", id: "lead" }, { ...draft, grants: null })).toMatchObject({ kind: "edit", grants: null });
  });
});
