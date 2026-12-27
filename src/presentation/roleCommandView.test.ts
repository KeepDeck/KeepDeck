import { describe, expect, it } from "vitest";
import { shipped } from "../ipc/generated/roles/catalogExamples";
import type { Role } from "../ipc/generated/roles/Role";
import { listedRole, readRole, rolesListed } from "./roleCommandView";

const deep: Role = {
  id: "deep-reviewer",
  pseudonym: "reviewer",
  label: "Deep Reviewer",
  summary: "reads deeply",
  charter: ["You READ.", "You do not ship."],
  coreLines: 1,
  repeatable: true,
  standing: "reports",
  grants: ["manageBoard"],
  origin: "own",
  stored: true,
};

describe("roleCommandView", () => {
  it("lists a role by what it is called and for, where its holders sit, where it stands, what it grants and where it comes from", () => {
    expect(listedRole(deep)).toEqual({
      id: "deep-reviewer",
      label: "Deep Reviewer",
      summary: "reads deeply",
      pseudonym: "reviewer",
      standing: "reports",
      repeatable: true,
      grants: ["manageBoard"],
      origin: "own",
    });
  });

  it("reads one role with its charter too — the one field a list leaves out — and never whether a file stands", () => {
    expect(readRole(deep)).toEqual({ ...listedRole(deep), charter: ["You READ.", "You do not ship."] });
    expect(readRole(deep)).not.toHaveProperty("stored");
  });

  it("lists every role of the catalog in its order, and the pseudonyms a new role may implement", () => {
    const listed = rolesListed({ ...shipped, roles: [...shipped.roles, deep] });
    expect(listed.roles.map((role) => role.id)).toEqual([...shipped.roles.map((role) => role.id), "deep-reviewer"]);
    expect(listed.implementable).toEqual(shipped.implementable);
  });
});
