import { describe, expect, it } from "vitest";
import type { Workspace } from "../../domain/deck";
import { resolveNamedPanes, type NamedPane } from "../../domain/deck/teams/testSupport";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { present } from "@keepdeck/plugin-api/testing";
import { addressBook, addressSender } from "./addressFacts";

const pane = (id: string, name: string, role: string): NamedPane => ({ id, agentType: "claude", named: { name, role } });

const workspace = (id: string, panes: NamedPane[]): Workspace =>
  resolveNamedPanes({ id, instance: createWorkspaceInstance(), name: "web", cwd: `/${id}`, worktreeBaseDir: null, panes });

// Who an address names is Rust's; the page hands it the deck as facts —
// ids and seats, no name and no title, since none of them names anyone.
describe("the deck as an address is resolved against", () => {
  it("is every workspace's teams by id and every pane's seat on its team, and nothing a name or a title says", () => {
    const here = workspace("ws-1", [pane("pane-1", "api", "lead"), pane("pane-2", "api", "impl-1")]);
    const there = workspace("ws-2", [pane("pane-9", "far", "lead")]);
    const api = present(here.teams?.[0], "the api team").id;
    const far = present(there.teams?.[0], "the far team").id;
    expect(addressBook([here, there])).toEqual({
      workspaces: [
        {
          id: "ws-1",
          teams: [api],
          members: [
            { pane: "pane-1", team: api, seat: { address: "lead", roleId: null } },
            { pane: "pane-2", team: api, seat: { address: "impl-1", roleId: null } },
          ],
        },
        { id: "ws-2", teams: [far], members: [{ pane: "pane-9", team: far, seat: { address: "lead", roleId: null } }] },
      ],
    });
  });

  it("names the sender by its pane, its team and its workspace", () => {
    const ws = workspace("ws-1", [pane("pane-1", "api", "lead")]);
    const lead = present(ws.panes[0], "the lead");
    expect(addressSender(ws, lead)).toEqual({ pane: "pane-1", team: lead.team.teamId, workspace: "ws-1" });
  });
});
