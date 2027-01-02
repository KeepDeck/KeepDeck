import { describe, expect, it } from "vitest";
import type { Team, Project } from "../../domain/deck";
import { resolveNamedPanes, type NamedPane } from "../../domain/deck/teams/testSupport";
import { createProjectInstance } from "../../domain/projectInstance";
import { present } from "@keepdeck/plugin-api/testing";
import { addressBook, addressSender } from "./addressFacts";

const pane = (id: string, name: string, role: string): NamedPane => ({ id, agentType: "claude", named: { name, role } });

const makeProject = (id: string, panes: NamedPane[], teams?: Team[]): Project =>
  resolveNamedPanes({ id, instance: createProjectInstance(), name: "web", folders: [{ id: "root", path: `/${id}` }], worktreeBaseDir: null, panes, ...(teams && { teams }) });

// Who an address names is Rust's; the page hands it the deck as facts —
// ids and seats, no name and no title, since none of them names anyone.
describe("the deck as an address is resolved against", () => {
  it("is every project's teams by id and every pane's seat on its team, and nothing a name or a title says", () => {
    const here = makeProject("ws-1", [pane("pane-1", "api", "lead"), pane("pane-2", "api", "impl-1")]);
    const api = present(here.teams?.[0], "the api team").id;
    // A pane named and titled as addresses: neither is one, so neither is a
    // fact a letter could be matched against.
    here.panes[0] = { ...here.panes[0], name: "impl-1", autoTitle: "reviewer-2" };
    // A role of the user's own at a built-in's pseudonym: the role beside
    // the address goes with the seat, as the seat holds it.
    here.panes[1] = { ...here.panes[1], team: { ...here.panes[1].team, role: "reviewer-2", roleId: "deep-reviewer" } };
    // A team named as another team's id: the book holds its id alone, so
    // `lead@<that id>` can only ever be the team the id is.
    const far = "team-far";
    // An archived project is on the deck still — its panes come back with
    // a restore — so its seats are facts too; whether a letter is read
    // there is the reach's, not the book's.
    const there = {
      ...makeProject("ws-2", [pane("pane-9", api, "lead")], [{ id: far, name: api, location: { kind: "attached", cwd: "/ws-2" } }]),
      archived: { at: "2026-11-30T00:00:00Z", phase: "archived" as const },
    };
    expect(addressBook([here, there])).toEqual({
      projects: [
        {
          id: "ws-1",
          teams: [api],
          members: [
            { pane: "pane-1", team: api, seat: { address: "lead", roleId: null } },
            { pane: "pane-2", team: api, seat: { address: "reviewer-2", roleId: "deep-reviewer" } },
          ],
        },
        { id: "ws-2", teams: [far], members: [{ pane: "pane-9", team: far, seat: { address: "lead", roleId: null } }] },
      ],
    });
  });

  it("names the sender by its pane, its team and its project", () => {
    const project = makeProject("ws-1", [pane("pane-1", "api", "lead")]);
    const lead = present(project.panes[0], "the lead");
    expect(addressSender(project, lead)).toEqual({ pane: "pane-1", team: lead.team.teamId, project: "ws-1" });
  });
});
