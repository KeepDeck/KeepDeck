import { matchesPlannedRole } from "./role";
import { describe, expect, it, vi } from "vitest";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import { roleFormsOf } from "../../presentation/roleInstructions";
import { getRoleCatalog } from "../roleCatalogManager";
import { paneSpawnFacts } from ".";
import { project as makeProject } from "./planTestSupport";

vi.mock("../roleCatalogManager", () => ({ getRoleCatalog: vi.fn() }));

describe("the role installed for a seated pane", () => {
  it("uses the current charter for each new plan and does not change an earlier plan", () => {
    const [project] = makeProject([{ id: "p", agentType: "claude" }]);
    const pane = project.panes[0];
    const facts = (address: string) => paneSpawnFacts(project, {
      ...pane, team: { ...pane.team, role: address, roleId: null },
    }, "/repo", {});
    vi.mocked(getRoleCatalog).mockReturnValue(shipped);
    const first = facts("reviewer-2");
    const edited = {
      ...shipped,
      roles: shipped.roles.map((r) => r.id === "reviewer" ? { ...r, charter: ["New core.", "New details."], coreLines: 1 } : r),
    };
    vi.mocked(getRoleCatalog).mockReturnValue(edited);
    expect(facts("reviewer-2").role).toContain("New core.\nNew details.");
    expect(facts("impl-1").role).not.toContain("New core.");
    expect(facts("missing")).toMatchObject({ roleId: null, role: roleFormsOf(edited, null).full });
    expect(matchesPlannedRole(first.roleId, { address: "reviewer-3", roleId: null })).toBe(true);
    expect(matchesPlannedRole(first.roleId, { address: "impl-2", roleId: null })).toBe(false);
    expect(first.roleId).toBe("reviewer");
    expect(first.role).toBe(roleFormsOf(shipped, "reviewer").full);
  });
});
