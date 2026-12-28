// FIRST, before anything that reaches the mocked IPC — see testSupport.
import { PERSON, resetCoreCommandTestState, setup, workspace } from "./testSupport";
import { beforeEach, describe, expect, it } from "vitest";
import type { CommandSource } from "../../domain/commands";
import type { Workspace } from "../../domain/deck";
import { shipped } from "../../ipc/generated/roles/catalogExamples";
import type { Role } from "../../ipc/generated/roles/Role";
import { configureRoleCatalog } from "../../domain/mail";
import { formFaultWords, NEW_ROLE_LABEL_HINT, noSuchRoleWords, roleNotDoneWords, ROLES_NOT_A_PANE, CATALOG_NOT_READ } from "../../presentation/roleCatalogWords";
import { readRole, rolesListed } from "../../presentation/roleCommandView";

beforeEach(() => {
  resetCoreCommandTestState();
});

/** The agent in pane `id` of ws-1, calling from it. */
const from = (id: string): CommandSource => ({ kind: "external", client: "claude", pane: { id, workspaceId: "ws-1", label: id } });

const deep: Role = {
  id: "deep-reviewer",
  pseudonym: "reviewer",
  label: "Deep Reviewer",
  summary: "reads deeply",
  charter: ["You READ."],
  coreLines: 0,
  repeatable: true,
  standing: "reports",
  grants: ["manageBoard"],
  origin: "own",
  stored: true,
};

/** A lead and a reviewer on one team, and an archived workspace whose one
 * pane holds a role of the user's own. */
function deck(): Workspace[] {
  const team = { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo" } } as const;
  const working = workspace({
    teams: [team],
    panes: [
      { id: "p1", agentType: "claude", team: { teamId: "team-1", role: "lead", roleId: null } },
      { id: "p2", agentType: "claude", team: { teamId: "team-1", role: "reviewer-1", roleId: null } },
    ],
  });
  const archived = workspace({
    id: "ws-2",
    name: "old",
    archived: { at: "2026-11-30T00:00:00Z", phase: "archived" },
    teams: [{ ...team, id: "team-2" }],
    panes: [{ id: "p9", agentType: "claude", team: { teamId: "team-2", role: "docs-2", roleId: null } }],
  });
  return [working, archived];
}

describe("roles.list and roles.read", () => {
  it("lists the catalog the page holds, as an agent reads it", async () => {
    const { registry, roles } = setup(deck());
    roles.catalog.mockReturnValue({ ...shipped, roles: [...shipped.roles, deep] });
    const result = await registry.execute("roles.list", {}, from("p2"));
    expect(result).toEqual({ ok: true, value: rolesListed({ ...shipped, roles: [...shipped.roles, deep] }) });
  });

  it("reads one role by its id as an id is typed, with its charter, and names none it does not have", async () => {
    const { registry, roles } = setup(deck());
    roles.catalog.mockReturnValue({ ...shipped, roles: [...shipped.roles, deep] });
    expect(await registry.execute("roles.read", { id: " Deep-Reviewer " }, from("p2"))).toEqual({ ok: true, value: readRole(deep) });
    const missing = await registry.execute("roles.read", { id: " Wizard " }, from("p2"));
    expect(missing.ok).toBe(false);
    // Named as the catalog was asked for it.
    if (!missing.ok) expect(missing.error.message).toBe(noSuchRoleWords("wizard"));
  });

  it("answers nothing before the page holds a catalog", async () => {
    const { registry, roles } = setup(deck());
    roles.catalog.mockReturnValue(null);
    const result = await registry.execute("roles.list", {}, from("p2"));
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toBe(CATALOG_NOT_READ);
  });

  it("distinguishes a missing role from an unreadable catalog without disclosing filesystem details", async () => {
    const { registry, roles } = setup(deck());
    roles.catalog.mockReturnValue({
      ...shipped, writable: false,
      problems: [{ kind: "folderUnreadable", fault: { kind: "failed", detail: "/private/roles" } }],
    });
    const listed = await registry.execute("roles.list", {}, from("p2"));
    const found = await registry.execute("roles.read", { id: "lead" }, from("p2"));
    const missing = await registry.execute("roles.read", { id: "docs" }, from("p2"));
    expect(listed).toMatchObject({ ok: true, value: { warning: expect.any(String) } });
    expect(found).toMatchObject({ ok: true, value: { id: "lead", warning: expect.any(String) } });
    expect(missing.ok).toBe(false);
    if (!missing.ok) expect(missing.error.message).not.toBe(noSuchRoleWords("docs"));
    expect(JSON.stringify([listed, found, missing])).not.toContain("/private/roles");
  });
});

describe("roles.create as an agent reads it", () => {
  it("advertises the required fields, the Settings label rules and the catalog's head pseudonym", () => {
    configureRoleCatalog(shipped.roles, "top");
    try {
      const { registry } = setup(deck());
      const create = registry.list().find((command) => command.id === "roles.create");
      expect(create?.title).toMatch(/createRoles.*only powers you hold.*user can edit or remove.*Settings/);
      expect(create?.args.find((arg) => arg.name === "label")?.description).toBe(NEW_ROLE_LABEL_HINT);
      expect(create?.args.find((arg) => arg.name === "core")).toMatchObject({ type: "string" });
      const required = create?.args.filter((arg) => arg.required).map((arg) => arg.name);
      expect(new Set(required)).toEqual(new Set(["label", "summary", "charter"]));
      expect(create?.args.find((arg) => arg.name === "implements")?.description).toContain("top");
    } finally {
      configureRoleCatalog(shipped.roles, shipped.head);
    }
  });
});

describe("the doors that take a role", () => {
  it("send an agent to roles.list for the roles as they stand, listing none of their own", () => {
    const { registry } = setup(deck());
    for (const id of ["team.add", "team.create"]) {
      const role = registry.list().find((command) => command.id === id)?.args.find((arg) => arg.name === "role")?.description ?? "";
      expect(role, id).toContain("roles.list names every role");
    }
  });
});

describe("roles.create", () => {
  it("asks the catalog as the agent that calls, beside every seat on the deck — an archived workspace's too — its arguments as they came", async () => {
    const { registry, roles } = setup(deck());
    roles.create.mockResolvedValueOnce({ kind: "asked", asked: { kind: "done", id: "deep-reviewer" } });
    const args = { label: " Deep Reviewer ", summary: "reads deeply", core: " You READ.\n\nYou do not ship.", charter: "", implements: "reviewer", grants: "manageBoard" };
    expect(await registry.execute("roles.create", args, from("p1"))).toEqual({ ok: true, value: { id: "deep-reviewer" } });
    expect(roles.create).toHaveBeenCalledWith(
      { kind: "agent", seat: { address: "lead", roleId: null }, teamId: "team-1" },
      [
        { address: "lead", roleId: null },
        { address: "reviewer-1", roleId: null },
        { address: "docs-2", roleId: null },
      ],
      { ...args, standing: null, repeatable: null },
    );
  });

  it("hands a place of its own over as it came, a numbering among it", async () => {
    const { registry, roles } = setup(deck());
    roles.create.mockResolvedValueOnce({ kind: "asked", asked: { kind: "done", id: "docs" } });
    await registry.execute("roles.create", { label: "Docs", summary: "writes", charter: "You WRITE.", standing: "peer", repeatable: false }, from("p1"));
    expect(roles.create.mock.calls[0]?.[2]).toMatchObject({ core: null, charter: "You WRITE.", implements: null, standing: "peer", repeatable: false, grants: null });
  });

  it("says why a role was not made, in the catalog's words — a fault of the form, a refusal, or no answer", async () => {
    const { registry, roles } = setup(deck());
    const args = { label: "Docs", summary: "writes", charter: "You WRITE." };
    roles.create.mockResolvedValueOnce({ kind: "badForm", fault: { kind: "bothPlaces" } });
    const form = await registry.execute("roles.create", args, from("p2"));
    expect(form.ok).toBe(false);
    if (!form.ok) expect(form.error.message).toBe(formFaultWords({ kind: "bothPlaces" }));
    const refusal = { kind: "power", code: { kind: "mayNot", power: "createRoles" } } as const;
    roles.create.mockResolvedValueOnce({ kind: "asked", asked: { kind: "refused", refusal } });
    const refused = await registry.execute("roles.create", args, from("p2"));
    expect(refused.ok).toBe(false);
    if (!refused.ok) expect(refused.error.message).toBe(roleNotDoneWords({ kind: "refused", refusal }));
    roles.create.mockResolvedValueOnce({ kind: "asked", asked: {
      kind: "refused", refusal: { kind: "writeFailed", code: { fault: { kind: "failed", detail: "private-marker" } } },
    } });
    const failed = await registry.execute("roles.create", args, from("p2"));
    expect(failed).toMatchObject({ ok: false, error: { message: expect.stringContaining("role file") } });
    expect(JSON.stringify(failed)).not.toContain("private-marker");
    roles.create.mockResolvedValueOnce({ kind: "asked", asked: { kind: "unanswered" } });
    const unanswered = await registry.execute("roles.create", args, from("p2"));
    expect(unanswered.ok).toBe(false);
    if (!unanswered.ok) expect(unanswered.error.message).toBe(roleNotDoneWords({ kind: "unanswered" }));
  });

  it("asks as the person for a plugin, and makes nothing for a call no pane on the deck holds", async () => {
    const { registry, roles } = setup(deck());
    roles.create.mockResolvedValueOnce({ kind: "asked", asked: { kind: "done", id: "docs" } });
    const args = { label: "Docs", summary: "writes", charter: "You WRITE." };
    await registry.execute("roles.create", args, PERSON);
    expect(roles.create.mock.calls[0]?.[0]).toEqual({ kind: "user" });
    const stray = await registry.execute("roles.create", args, from("p404"));
    expect(stray.ok).toBe(false);
    if (!stray.ok) expect(stray.error.message).toBe(ROLES_NOT_A_PANE);
    expect(roles.create).toHaveBeenCalledTimes(1);
  });
});
