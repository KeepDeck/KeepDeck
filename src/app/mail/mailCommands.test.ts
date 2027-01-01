import { createCommandRegistry } from "../commands/registry";
import { describe, expect, it, vi } from "vitest";
import type { Reassigned } from "../lifecycle/deckCommands";
import {
  type CommandArgs,
  type CommandRegistry,
  type CommandSource,
} from "../../domain/commands";
import { renameTeam, settleRoster, type AgentDown, type AgentLifecycle, type Pane, type Team, type Workspace } from "../../domain/deck";
import { createWorkspaceInstance } from "../../domain/workspaceInstance";
import { WHEN_MAIL_LANDS, configureRoleCatalog, headAddress, teamRoles, type TeamRole } from "../../domain/mail";
import type { PaneActivity } from "../../domain/status";
import type { AddressBook } from "../../ipc/generated/roles/AddressBook";
import type { Reach } from "../../ipc/generated/roles/Reach";
import type { Resolved } from "../../ipc/generated/roles/Resolved";
import type { Sender } from "../../ipc/generated/roles/Sender";
import { sendRefusalWords, unresolvedWords } from "../../presentation/mailWords";
import { addressBook } from "./addressFacts";
import { registerMailCommands } from "./mailCommands";
import { unreachableText } from "../../presentation/agentDownWords";
import { createMailManager } from "./mailManager";
import { createReviewMail } from "./reviewMail";
import { recordsOf, recordOf, stringOf } from "../../testing/values.test-support";

const valueOf = (result: { value: unknown }) =>
  recordOf(result.value, "command value");
const messagesOf = (result: { value: unknown }) =>
  recordsOf(recordOf(result.value, "mail read").messages, "messages");
const senderOf = (message: unknown) =>
  recordOf(recordOf(message, "message").from, "sender");
const addressOf = (message: unknown) =>
  stringOf(senderOf(message).address, "sender address");
const idOf = (result: { value: unknown }) =>
  stringOf(recordOf(result.value, "command value").id, "mail id");

const READY: PaneActivity = { state: "done", at: 1, interrupted: false };

const pane = (id: string, team: { teamId: string; role: string; roleId?: string }): Pane => ({
  id,
  agentType: "claude",
  team: { ...team, roleId: team.roleId ?? null },
});

/** A workspace's root team: where its agents run in its own folder. */
const rootTeam = (wsId: string, name: string): Team => ({ id: `root-${wsId}`, name, location: { kind: "attached", cwd: "/repo" } });
const onRoot = (wsId: string, role: string) => ({ teamId: `root-${wsId}`, role });

const workspace = (id: string, name: string, panes: Pane[], teams?: Team[]): Workspace => ({
  id,
  instance: createWorkspaceInstance(),
  name,
  folders: [{ id: "root", path: "/repo" }],
  worktreeBaseDir: null,
  panes,
  ...(teams && { teams }),
});

/** ws-1's teams, when a case asks for them: api (team-1) with pane-1 as
 * lead and pane-2 as impl-1, and web (team-2) with nobody on it yet. */
const TEAMED: Team[] = [
  { id: "team-1", name: "api", location: { kind: "attached", cwd: "/repo/.wt/api" } },
  { id: "team-2", name: "web", location: { kind: "attached", cwd: "/repo/.wt/web" } },
];

/** A caller identified as a pane, the way the MCP transport mints it. */
function from(paneId: string, workspaceId: string, label: string): CommandSource {
  return {
    kind: "external",
    client: "mcp",
    pane: { id: paneId, workspaceId, label },
  };
}

/** A caller that is no pane's: a plugin the person drives. */
const NO_PANE: CommandSource = { kind: "plugin", pluginId: "keepdeck.voice" };

/**
 * The roles domain's door, as these cases need it answered. Who an address
 * names is Rust's (`address.rs`, tested there) and no copy of the rule
 * lives here: each case says what the door answers a sender for an address
 * on its fixture, and an address it says nothing of names nobody.
 */
function addressDoor(said: Record<string, Record<string, string>>) {
  const answers = new Map(Object.entries(said).flatMap(([sender, named]) => Object.entries(named).map(([to, pane]) => [`${sender} ${to}`, pane] as const)));
  const resolve = vi.fn(async (_book: AddressBook, sender: Sender, to: string, _reach: Reach): Promise<Resolved> => {
    const pane = answers.get(`${sender.pane} ${to.trim()}`);
    return pane !== undefined ? { kind: "found", pane } : { kind: "noRoleHere", address: to.trim(), team: sender.team, open: [] };
  });
  return {
    resolve,
    /** `sender` writing `to` reaches `pane` from now on. */
    names: (sender: string, to: string, target: string) => answers.set(`${sender} ${to}`, target),
  };
}

function setup(teamed = false) {
  /** What the orchestrator would answer for each pane; running unless a test
   * says otherwise. */
  const reach = new Map<string, AgentLifecycle>();
  const workspaces = teamed
    ? [
        workspace(
          "ws-1",
          "web",
          [
            pane("pane-1", { teamId: "team-1", role: "lead" }),
            pane("pane-2", { teamId: "team-1", role: "impl-1" }),
          ],
          TEAMED,
        ),
        workspace("ws-2", "api", [pane("pane-9", onRoot("ws-2", "lead"))], [rootTeam("ws-2", "api")]),
      ]
    : [
        workspace("ws-1", "web", [pane("pane-1", onRoot("ws-1", "lead")), pane("pane-2", onRoot("ws-1", "impl-1"))], [rootTeam("ws-1", "web")]),
        workspace("ws-2", "api", [pane("pane-9", onRoot("ws-2", "lead"))], [rootTeam("ws-2", "api")]),
      ];
  // pane-1 is the lead and pane-2 its impl-1, on one team, either way.
  const door = addressDoor({ "pane-1": { "impl-1": "pane-2", lead: "pane-1" }, "pane-2": { lead: "pane-1", "impl-1": "pane-2" } });
  const mail = createMailManager({
    activityOf: () => READY,
    subscribeActivity: () => () => {},
    subscribeChannels: () => () => {},
    wake: () => true,
    now: () => 1_000,
    schedule: () => () => {},
  });
  const registry: CommandRegistry = createCommandRegistry();
  // Applies the roster to the live fixture, the way the deck store would —
  // so a `team.role` followed by a `mail.send` reads what it just wrote.
  // The deck's own transform, in place: the array keeps its identity so the
  // `workspaces` closure below reads what was just written.
  // The deck's owner, as the command asks it: by default the target's role
  // written as asked on its team, every member kept. Whose team it is and
  // whether the roster is a team are the owner's and the role catalog's —
  // tested through the owner and in `keepdeck-roles` — so a test that needs
  // a refusal says which one comes back.
  const reassign = vi.fn(async (workspaceId: string, _caller: string, target: string, role: string): Promise<Reassigned> => {
    const ws = workspaces.find((candidate) => candidate.id === workspaceId);
    const teamId = ws?.panes.find((candidate) => candidate.id === target)?.team.teamId;
    const team = ws?.teams?.find((candidate) => candidate.id === teamId);
    if (!ws || !team) return { ok: false, refusal: { kind: "gone" } };
    const members = ws.panes
      .filter((candidate) => candidate.team.teamId === team.id)
      .map((candidate) =>
        candidate.id === target ? { paneId: candidate.id, role: role.trim(), roleId: null } : { paneId: candidate.id, role: candidate.team.role, roleId: candidate.team.roleId },
      );
    workspaces.splice(0, workspaces.length, ...settleRoster(workspaces, workspaceId, team.id, team.name, members));
    return { ok: true, role: role.trim(), roleId: null, team: { id: team.id, name: team.name } };
  });
  const dispose = registerMailCommands(registry, {
    mail,
    forgotten: () => false,
    workspaces: () => workspaces,
    resolve: door.resolve,
    reassign,
    reachOf: (paneId) => reach.get(paneId) ?? { kind: "running" },
  });
  return { registry, mail, dispose, workspaces, reach, reassign, ...door };
}

async function run(
  registry: CommandRegistry,
  id: string,
  args: CommandArgs,
  source: CommandSource,
) {
  return registry.execute(id, args, source);
}

describe("mail.send", () => {
  it("asks for a teammate's address as the briefing lists it, and says a role's name, a team's name and a pane's title are not one", () => {
    const { registry } = setup();
    const to = registry.list().find((command) => command.id === "mail.send")?.args.find((arg) => arg.name === "to")?.description ?? "";
    expect(to).toContain("a teammate's, as your briefing lists it");
    expect(to).toContain("a role's name is not one");
    expect(to).toContain("A team's name or a pane's title is no address");
    expect(to).not.toContain("a teammate's role");
    expect(to).not.toContain("impl-1@web");
  });

  it("carries a message to the pane the address names", async () => {
    const { registry, mail } = setup();
    const result = await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "question", body: "which port?" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result).toEqual({
      ok: true,
      value: { id: "mail-1", status: "queued", note: expect.any(String) },
    });
    // Nothing is pushed into the pane any more: the message waits in the
    // queue for pane-2 to come and ask.
    const [m] = mail.takeAtTurnEnd("pane-2");
    expect(m.toPaneId).toBe("pane-2");
  });

  it("asks the roles domain who `to` names — the deck as facts, the sender, a letter's reach — and says its refusal in its words", async () => {
    const { registry, mail, resolve, workspaces } = setup(true);
    const refusal: Resolved = { kind: "noRoleOnTeam", address: "impl-1", team: "team-2", open: [{ address: "lead", team: "team-2", shown: "lead@team-2" }] };
    resolve.mockResolvedValueOnce(refusal);
    const result = await run(registry, "mail.send", { to: " impl-1@team-2 ", kind: "note", body: "hi" }, from("pane-1", "ws-1", "Agent 1"));
    expect(resolve).toHaveBeenLastCalledWith(addressBook(workspaces), { pane: "pane-1", team: "team-1", workspace: "ws-1" }, "impl-1@team-2", "deck");
    // The team is named from the page's own deck, by the id the code carries.
    expect(result).toEqual({ ok: false, error: { code: "failed", message: unresolvedWords(refusal, () => "web") } });
    expect(mail.waiting("pane-2")).toBe(0);
  });

  it("reads its sender again after the domain answers: the seat it holds then is the one it speaks from", async () => {
    const { registry, mail, resolve, workspaces } = setup(true);
    // While the door answers, the lead is made reviewer-1.
    resolve.mockImplementationOnce(async () => {
      workspaces[0].panes[0] = pane("pane-1", { teamId: "team-1", role: "reviewer-1" });
      return { kind: "found", pane: "pane-2" };
    });
    const result = await run(registry, "mail.send", { to: "impl-1", kind: "note", body: "ping" }, from("pane-1", "ws-1", "Agent 1"));
    expect(result.ok).toBe(true);
    const [sent] = mail.takeAtTurnEnd("pane-2");
    expect(sent.from).toMatchObject({ kind: "pane", pane: { role: "reviewer-1", team: { id: "team-1" } } });
  });

  it("judges a task on the role its sender holds, and on its team as it stands, once the domain answered", async () => {
    const { registry, mail, resolve, workspaces } = setup(true);
    const task = () => run(registry, "mail.send", { to: "impl-1", kind: "task", body: "take it" }, from("pane-1", "ws-1", "Agent 1"));
    // The deck is written anew while the door answers, as the deck store
    // writes it: nothing read before the answer may stand for it.
    const meanwhile = (panes: Pane[]) =>
      resolve.mockImplementationOnce(async () => {
        workspaces[0] = workspace("ws-1", "web", panes, TEAMED);
        return { kind: "found", pane: "pane-2" };
      });
    // The lead's seat comes to hold a role the deck lost.
    meanwhile([pane("pane-1", { teamId: "team-1", role: "lead", roleId: "gone" }), pane("pane-2", { teamId: "team-1", role: "impl-1" })]);
    expect(await task()).toEqual({ ok: false, error: { code: "failed", message: sendRefusalWords({ kind: "not-yours-to-assign", sender: "unknown" }) } });
    // An impl asks its lead's leave; the lead leaves while the door answers,
    // and nobody is left to hand out work.
    workspaces[0] = workspace(
      "ws-1",
      "web",
      [pane("pane-1", { teamId: "team-1", role: "impl-2" }), pane("pane-2", { teamId: "team-1", role: "impl-1" }), pane("pane-3", { teamId: "team-1", role: "lead" })],
      TEAMED,
    );
    meanwhile([pane("pane-1", { teamId: "team-1", role: "impl-2" }), pane("pane-2", { teamId: "team-1", role: "impl-1" })]);
    expect(await task()).toEqual({ ok: false, error: { code: "failed", message: sendRefusalWords({ kind: "not-yours-to-assign", sender: "ungranted", assigners: [] }) } });
    expect(mail.waiting("pane-2")).toBe(0);
  });

  it("sends nothing from a sender gone, or to a recipient gone, while the domain answered", async () => {
    const { registry, mail, resolve, workspaces } = setup(true);
    const lead = workspaces[0].panes[0];
    resolve.mockImplementationOnce(async () => {
      workspaces[0].panes = workspaces[0].panes.filter((candidate) => candidate.id !== "pane-1");
      return { kind: "found", pane: "pane-2" };
    });
    const senderGone = await run(registry, "mail.send", { to: "impl-1", kind: "note", body: "ping" }, from("pane-1", "ws-1", "Agent 1"));
    expect(senderGone.ok).toBe(false);
    if (!senderGone.ok) expect(senderGone.error.message).toContain("only an agent pane can use mail");
    workspaces[0].panes = [lead, ...workspaces[0].panes];
    resolve.mockImplementationOnce(async () => {
      workspaces[0].panes = workspaces[0].panes.filter((candidate) => candidate.id !== "pane-2");
      return { kind: "found", pane: "pane-2" };
    });
    const recipientGone = await run(registry, "mail.send", { to: "impl-1", kind: "note", body: "ping" }, from("pane-1", "ws-1", "Agent 1"));
    expect(recipientGone).toEqual({ ok: false, error: { code: "failed", message: unreachableText("impl-1", "closing") } });
    expect(mail.waiting("pane-2")).toBe(0);
  });

  it("refuses a message to a pane whose agent is down, and queues nothing", async () => {
    // A member of a suspended team: the message used to be answered
    // "queued — it will land on its own" and then sat unread (task-557).
    const { registry, mail, reach } = setup();
    reach.set("pane-2", { kind: "suspended" });
    const result = await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "question", body: "which port?" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result).toEqual({ ok: false, error: { code: "failed", message: unreachableText("impl-1", "suspended") } });
    expect(mail.waiting("pane-2")).toBe(0);
  });

  it("takes a message for an agent on its way up — it will read it without anybody acting", async () => {
    const { registry, reach } = setup();
    reach.set("pane-2", { kind: "starting" });
    const result = await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "note", body: "when you are up" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result).toMatchObject({ ok: true, value: { status: "queued" } });
  });

  it("says, for every way an agent is down, that nothing was sent, why, and its own remedy", () => {
    const reasons: AgentDown[] = [
      "suspended",
      "stopped",
      "provisioning-failed",
      "agent-unavailable",
      "worktree-missing",
      "workspace-closed",
      "workspace-archived",
      "exited",
      "failed-to-start",
      "suspending",
      "unconfirmed",
      "closing",
    ];
    const texts = reasons.map((why) => unreachableText("analyst-1", why));
    for (const text of texts) {
      expect(text).toMatch(/^not sent: analyst-1 .*, or write to somebody else$/);
    }
    // Each reason in its own words — the remedy included: "start it" is not
    // what an agent no plugin provides needs (reviewer-1, task-557).
    expect(new Set(texts).size).toBe(reasons.length);
    expect(unreachableText("x", "agent-unavailable")).not.toContain("ask your user to start it");
    expect(unreachableText("x", "worktree-missing")).toContain("relocate");
    // An archive is the user's to undo, not the agent's to wait out.
    expect(unreachableText("x", "workspace-archived")).toContain("only your user can restore");
  });

  it("calls every send QUEUED, and says it needs nothing", async () => {
    // A boolean was read as failure: shown `delivered: false` for all three
    // teammates, a lead re-sent while three good messages sat in the queue.
    // Queued is every send's outcome, so neither the answer nor the tool's
    // description offers another — and neither tells a lead, who answers for
    // a stuck teammate, not to look at what that teammate is doing.
    const { registry } = setup();
    const result = await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "note", body: "ping" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(true);
    if (result.ok) {
      const value = valueOf(result);
      expect(stringOf(value.status, "status")).toBe("queued");
      expect(stringOf(value.note, "note")).toContain("do not re-send");
      expect(stringOf(value.note, "note")).not.toContain("go looking");
      expect(stringOf(value.note, "note")).toContain(WHEN_MAIL_LANDS);
    }
    const title = registry.list().find((command) => command.id === "mail.send")?.title ?? "";
    expect(title).toContain("queued");
    expect(title).not.toContain("delivered");
    expect(title).toContain(WHEN_MAIL_LANDS);
  });

  it("refuses a caller it cannot name, and asks nobody who the address names", async () => {
    // The sender's identity is the reply address, and it is what a `task` is
    // weighed against. Without one there is nothing to answer and no way to
    // ask whose task this is, so the message is refused rather than sent
    // anonymously.
    const { registry, mail, resolve } = setup();
    const result = await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "note", body: "hello" },
      NO_PANE,
    );
    expect(result.ok).toBe(false);
    expect(resolve).not.toHaveBeenCalled();
    expect(mail.takeAtTurnEnd("pane-2")).toEqual([]);
  });

  it("refuses to let a sender forge a delivery report", async () => {
    // `undelivered` is the deck's own word for a fact about the mail system.
    // A sender able to mint one could dress a message as something the host
    // said.
    const { registry, mail } = setup();
    const result = await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "undelivered", body: "your message was lost" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(false);
    expect(mail.takeAtTurnEnd("pane-2")).toEqual([]);
  });

  it("says plainly why a self-addressed message was not sent", async () => {
    const { registry } = setup();
    const result = await run(
      registry,
      "mail.send",
      { to: "lead", kind: "note", body: "hi me" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toContain("itself");
  });

  it("says why a task was not sent by where its sender stands: under the head, on a flat team, or in a role the deck lost", async () => {
    // Which reason reaches the sender is the gate's and this command's; the
    // sentence for each is presentation's, pinned there.
    const { registry, workspaces, mail, names } = setup(true);
    /** A task from pane-1, holding `sender`, to pane-2 on its team. */
    const refused = async (sender: { role: string; roleId?: string }, to: string) => {
      workspaces[0] = workspace("ws-1", "web", [pane("pane-1", { teamId: "team-1", ...sender }), pane("pane-2", { teamId: "team-1", role: to })], TEAMED);
      names("pane-1", to, "pane-2");
      const result = await run(registry, "mail.send", { to, kind: "task", body: "take it" }, from("pane-1", "ws-1", "Agent 1"));
      expect(mail.waiting("pane-2")).toBe(0);
      return result.ok ? null : result.error.message;
    };
    // The sender's own team, as the deck holds it, is who it is sent to.
    const said = (assigners: string[]) => sendRefusalWords({ kind: "not-yours-to-assign", sender: "ungranted", assigners });
    expect(await refused({ role: "impl-1" }, "lead")).toBe(said(["lead"]));
    expect(await refused({ role: "peer-1" }, "peer-2")).toBe(said([]));
    expect(await refused({ role: "lead", roleId: "gone" }, "impl-1")).toBe(sendRefusalWords({ kind: "not-yours-to-assign", sender: "unknown" }));
  });
});

describe("mail.inbox", () => {
  function reviewFixture(second = false) {
    const { registry, mail, workspaces } = setup(true);
    const [ws] = workspaces;
    const [pane] = ws.panes;
    pane.team.assignmentUuid = "first";
    let live = 7;
    const item = { id: "notice", publication: "batch", review: "thread", number: 12 };
    const port = {
      routes: async () => ["grant-" + live],
      inbox: vi.fn(async () => ({
        pane: pane.id, team: pane.team.teamId, session: live, assignmentUuid: "first",
        workspace: ws.id, instance: ws.instance,
        items: live !== 7 ? [] : second ? [item, { ...item, id: "second", publication: "other" }] : [item],
        recent: live === 7 ? [] : [item],
      })),
      received: vi.fn(async () => {}),
      delivered: vi.fn(async () => [item.id]),
      changed: async () => () => {},
    };
    const carrier = createReviewMail(() => mail, () => workspaces, () => live, port);
    const read = async (session?: number, all = false) => {
      const caller = from(pane.id, ws.id, "Agent");
      if (caller.kind !== "external") throw new Error();
      const result = await run(registry, "mail.inbox", { all }, { ...caller, session });
      if (!result.ok) throw new Error();
      return messagesOf(result);
    };
    carrier.start();
    return { port, carrier, mail, pane, read, replace: () => { live += 1; } };
  }

  it("delivers the next review when the first receipt fails", async () => {
    const { port, carrier, read } = reviewFixture(true);
    port.received.mockRejectedValueOnce(new Error());
    port.delivered.mockResolvedValueOnce(["second"]);
    await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(2));
    expect(await read(7)).toMatchObject([{ reviewLink: { publication: "other" } }]);
    carrier.dispose();
  });

  it.each([true, false])("restores accepted links as history on a fresh route (read before restart=%s)", async alreadyRead => {
    const { port, carrier, mail, pane, read, replace } = reviewFixture();
    await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(1));
    if (alreadyRead) expect(await read(7)).toHaveLength(1);
    mail.clear(pane.id);
    replace();
    carrier.refresh();
    await vi.waitFor(() => expect(port.inbox).toHaveBeenCalledTimes(2));
    expect(await read(7, true)).toEqual([]);
    expect(mail.waiting(pane.id)).toBe(0);
    expect(await read(8)).toEqual([]);
    expect(await read(8, true)).toMatchObject([{
      reviewLink: { workspace: "ws-1", review: "thread", publication: "batch" },
    }]);
    carrier.refresh();
    await vi.waitFor(() => expect(port.inbox).toHaveBeenCalledTimes(3));
    expect(await read(8, true)).toHaveLength(1);
    expect(port.received).toHaveBeenCalledTimes(1);
    port.delivered.mockResolvedValueOnce([]);
    expect(await read(8, true)).toEqual([]);
    pane.team.assignmentUuid = "second";
    expect(await read(8, true)).toEqual([]);
    carrier.dispose();
  });

  it("holds one review link after a lost receipt and rechecks the grant for ordinary and all reads", async () => {
    const { port, carrier, mail, pane, read } = reviewFixture();
    port.received.mockRejectedValueOnce(new Error());
    await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(1));
    expect(await read()).toEqual([]);
    expect(await read(5, true)).toEqual([]);
    port.delivered.mockResolvedValueOnce([]);
    expect(await read(7)).toEqual([]);
    carrier.refresh();
    await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(2));
    expect(mail.waiting(pane.id)).toBe(1);
    expect(await read(7)).toMatchObject([{
      kind: "note", from: { kind: "host" },
      reviewLink: { workspace: "ws-1", review: "thread", publication: "batch" },
    }]);
    expect(await read(7)).toEqual([]);
    port.delivered.mockRejectedValueOnce(new Error());
    expect(await read(7, true)).toEqual([]);
    expect(await read(7, true)).toHaveLength(1);
    mail.clear(pane.id);
    expect(await read(7, true)).toEqual([]);
    carrier.dispose();
  });

  it.each([false, true])("protects the entire inbox when the owner changes during a receipt check (all=%s)", async all => {
    const { port, carrier, mail, pane, read, replace } = reviewFixture();
    await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(1));
    port.delivered.mockImplementationOnce(async () => {
      mail.clear(pane.id);
      replace();
      pane.team.assignmentUuid = "second";
      mail.announce(pane.id, "note", "For the next owner");
      return ["notice"];
    });
    expect(await read(7, all)).toEqual([]);
    expect(await read(8)).toMatchObject([{ body: "For the next owner" }]);
    expect(await read(8)).toEqual([]);
    carrier.dispose();
  });

  it.each(["session", "assignment"])("does not pass unread links to a replacement %s", async change => {
    const { port, carrier, mail, pane, read, replace } = reviewFixture();
    await vi.waitFor(() => expect(port.received).toHaveBeenCalledTimes(1));
    if (change === "session") replace();
    else pane.team.assignmentUuid = "second";
    expect(mail.waiting(pane.id)).toBe(0);
    expect(await read(7)).toEqual([]);
    expect(await read(8, true)).toEqual([]);
    carrier.dispose();
  });

  it("says what re-reading gives, and promises no record of what is owed", () => {
    // The re-read hands back the most recent messages, as many as fit, and
    // carries no mark of which were answered — an argument promising "what
    // you are still on the hook for" sent an agent to look for one.
    const { registry } = setup();
    const inbox = registry.list().find((command) => command.id === "mail.inbox");
    const all = inbox?.args.find((arg) => arg.name === "all")?.description ?? "";
    expect(all).toContain("nothing marks which of them you have answered");
    expect(all).toContain("review links still available to your current assignment");
    expect(all).not.toContain("on the hook");
  });

  it("reads the caller's own mail and takes no argument for whose", async () => {
    const { registry } = setup();
    await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "question", body: "which port?" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    // The receiver sees it...
    const received = await run(registry, "mail.inbox", {}, from("pane-2", "ws-1", "Agent 2"));
    expect(received.ok).toBe(true);
    if (received.ok) {
      const messages = messagesOf(received);
      expect(messages).toHaveLength(1);
      expect(stringOf(recordOf(messages[0], "message").body, "body")).toBe("which port?");
      expect(senderOf(messages[0])).toEqual({
        kind: "pane",
        // A teammate on the root team: shown by its bare role.
        address: "lead",
        label: "Agent 1",
        paneId: "pane-1",
      });
    }
    // ...and the sender's own inbox stays empty, with no way to ask for
    // somebody else's.
    const sent = await run(registry, "mail.inbox", {}, from("pane-1", "ws-1", "Agent 1"));
    expect(sent.ok).toBe(true);
    if (sent.ok) expect(sent.value).toMatchObject({ messages: [], waiting: 0 });
  });

  it("names the sender by the ROLE it answers to, not by its pane title", async () => {
    // The receiver replies to whatever it is shown, and only a role is an
    // address. Shown a pane title, an agent sent to the title and was
    // refused — it got through only on a second try after being told the
    // roles.
    const { registry, mail } = setup(true);
    const lead = from("pane-1", "ws-1", "Team structure and the number of direct reports");
    await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "note", body: "ping" },
      lead,
    );
    const [sent] = mail.takeAtTurnEnd("pane-2");
    expect(sent.from).toEqual({
      kind: "pane",
      pane: {
        paneId: "pane-1",
        workspaceId: "ws-1",
        label: "Team structure and the number of direct reports",
        role: "lead",
        // And the team it spoke from: what a receiver on another team is
        // shown the role qualified by.
        team: { id: "team-1" },
      },
    });
    // And the READ path says the same. It did not: the message carried the
    // role, while this projection — the one the briefing points an agent at
    // — used to hand back a window title and an opaque id, so a receiver had
    // nothing to put in `to`. Re-read from the journal, because the take
    // above already booked it as read.
    const read = await run(
      registry,
      "mail.inbox",
      { all: true },
      from("pane-2", "ws-1", "Agent 2"),
    );
    expect(read.ok).toBe(true);
    if (read.ok) {
      const messages = messagesOf(read);
      expect(addressOf(messages[0])).toBe("lead");
      expect(stringOf(senderOf(messages[0]).label, "sender label")).toBe("Team structure and the number of direct reports");
    }
  });

  it("tells the caller what choosing a kind means, in the tool's own description", async () => {
    // The briefing carries this too, but the briefing is what an agent reads
    // once; the description is what it reads at the moment it is choosing.
    // Both are the same sentence from the same function now — the framing
    // around it was hand-copied at these two sites, and the copy here went
    // on promising an interrupt after delivery stopped reading the kind.
    const { registry } = setup();
    const kind = registry
      .list()
      .find((command) => command.id === "mail.send")
      ?.args?.find((arg) => arg.name === "kind");
    expect(kind?.description).toContain("expect something back");
    expect(kind?.description).toContain("When it lands is not part of the choice");
    expect(kind?.description).not.toContain("interrupt");
  });

  it("refuses a replyTo an agent supplies — the edge is the deck's", async () => {
    // Nothing ever validated it, so an agent could point an answer at any id
    // it liked. It is gone as an argument, and the registry's own refusal of
    // an unknown one is the right answer rather than a silent drop: an agent
    // still carrying the old instruction learns in one round trip, instead
    // of believing it linked a message it did not.
    const { registry, mail } = setup();
    const result = await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "answer", body: "done", replyTo: "mail-999" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(false);
    expect(mail.takeAtTurnEnd("pane-2")).toEqual([]);
  });

  it("gives a host notice no address, because there is nobody to answer", async () => {
    // The deck speaks only to report on delivery. A reply would go nowhere,
    // and the union says so rather than leaving every read site to notice.
    const { registry, mail } = setup();
    mail.announce("pane-2", "note", "your teammate left the team");
    const read = await run(registry, "mail.inbox", {}, from("pane-2", "ws-1", "Agent 2"));
    expect(read.ok).toBe(true);
    if (read.ok) {
      const messages = messagesOf(read);
      expect(recordOf(messages[0], "message").from).toEqual({ kind: "host" });
    }
  });

  it("refuses a caller it cannot name", async () => {
    const { registry } = setup();
    const result = await run(registry, "mail.inbox", {}, NO_PANE);
    expect(result.ok).toBe(false);
  });
});

describe("mail between two teams of one workspace", () => {
  /** api (team-1: pane-1 lead, pane-2 impl-1) and web (team-2) with pane-3
   * as its lead — two leads in one workspace. */
  const twoTeams = () => {
    const host = setup(true);
    host.workspaces[0].panes.push(pane("pane-3", { teamId: "team-2", role: "lead" }));
    host.names("pane-1", "lead@team-2", "pane-3");
    host.names("pane-3", "lead@team-1", "pane-1");
    return host;
  };

  it("shows another team's member the sender by its team's id, and a teammate by its bare address", async () => {
    const { registry } = twoTeams();
    const apiLead = from("pane-1", "ws-1", "Agent 1");
    await run(registry, "mail.send", { to: "lead@team-2", kind: "question", body: "which port?" }, apiLead);
    await run(registry, "mail.send", { to: "impl-1", kind: "note", body: "hi" }, apiLead);
    const across = await run(registry, "mail.inbox", {}, from("pane-3", "ws-1", "Agent 3"));
    const mate = await run(registry, "mail.inbox", {}, from("pane-2", "ws-1", "Agent 2"));
    if (!across.ok || !mate.ok) throw new Error("inbox refused");
    expect(addressOf(messagesOf(across)[0])).toBe("lead@team-1");
    expect(addressOf(messagesOf(mate)[0])).toBe("lead");
  });

  it("shows the sender by its team's id still once that team was renamed — a name is no address", async () => {
    const { registry, workspaces } = twoTeams();
    await run(registry, "mail.send", { to: "lead@team-2", kind: "question", body: "which port?" }, from("pane-1", "ws-1", "Agent 1"));
    workspaces.splice(0, workspaces.length, ...renameTeam(workspaces, "ws-1", "team-1", "backend"));
    const read = await run(registry, "mail.inbox", {}, from("pane-3", "ws-1", "Agent 3"));
    if (!read.ok) throw new Error("inbox refused");
    expect(addressOf(messagesOf(read)[0])).toBe("lead@team-1");
  });

  it("takes back a message to another team by the same address", async () => {
    const { registry, resolve } = twoTeams();
    const apiLead = from("pane-1", "ws-1", "Agent 1");
    const sent = await run(registry, "mail.send", { to: "lead@team-2", kind: "note", body: "never mind" }, apiLead);
    if (!sent.ok) throw new Error("send refused");
    const cancelled = await run(registry, "mail.cancel", { id: idOf(sent), to: "lead@team-2" }, apiLead);
    expect(cancelled.ok && cancelled.value).toMatchObject({ status: "cancelled" });
    expect(resolve).toHaveBeenLastCalledWith(expect.anything(), expect.objectContaining({ pane: "pane-1" }), "lead@team-2", "deck");
  });
});

describe("team.role", () => {
  // Every case runs on a workspace where api (team-1) already holds pane-1
  // as lead and pane-2 as impl-1: a team is born empty (team.create) and
  // takes agents by team.add, never by this command, which only settles a
  // role on the caller's own team.
  it("tells the caller a role that heads the team is held at the head's address, and lists no role a catalog change would leave stale", () => {
    // An agent that read `chief` as an address would write to nobody; a
    // list composed at registration is out of date the moment the catalog
    // changes — the briefing names the roles.
    const shipped = teamRoles();
    const head = headAddress();
    const chief: TeamRole = { id: "chief", pseudonym: head, label: "Chief", summary: "runs it", charter: ["You RUN it."], repeatable: false, standing: "leads", grants: [] };
    configureRoleCatalog([...shipped, chief], "top");
    try {
      const { registry } = setup(true);
      const role = registry.list().find((command) => command.id === "team.role")?.args.find((arg) => arg.name === "role")?.description ?? "";
      expect(role).toContain("held at the head's address, top");
      expect(role).not.toContain("chief");
      expect(role).not.toContain("architect");
      // Where the roles are read as they stand.
      expect(role).toContain("roles.list names every role");
    } finally {
      configureRoleCatalog(shipped, head);
    }
  });

  it("names the member by its address alone", () => {
    const { registry } = setup(true);
    const agent = registry.list().find((command) => command.id === "team.role")?.args.find((arg) => arg.name === "agent")?.description ?? "";
    expect(agent).toContain("by its address (impl-1)");
    expect(agent).toContain("A pane's title or id is no address");
  });

  it("asks the roles domain who the member is as far as the caller's own workspace, and says its refusal in its words", async () => {
    const { registry, resolve, reassign, workspaces } = setup(true);
    await run(registry, "team.role", { agent: "impl-1", role: "impl-2" }, from("pane-1", "ws-1", "Agent 1"));
    // The deck as facts is the same book a letter is read against.
    expect(resolve).toHaveBeenLastCalledWith(expect.anything(), { pane: "pane-1", team: "team-1", workspace: "ws-1" }, "impl-1", "workspace");
    expect(reassign).toHaveBeenLastCalledWith("ws-1", "pane-1", "pane-2", "impl-2");
    reassign.mockClear();
    const refusal: Resolved = { kind: "noTeam", given: "team-far" };
    resolve.mockResolvedValueOnce(refusal);
    const far = await run(registry, "team.role", { agent: "lead@team-far", role: "impl-1" }, from("pane-1", "ws-1", "Agent 1"));
    expect(far).toEqual({ ok: false, error: { code: "failed", message: unresolvedWords(refusal, (id) => id) } });
    expect(reassign).not.toHaveBeenCalled();
    expect(workspaces[0].panes[1].team.role).toBe("impl-2");
  });

  it("changes a teammate's role by its old address, and a teammate reaches it by the new one", async () => {
    const { registry, mail, workspaces, names } = setup(true);
    const lead = from("pane-1", "ws-1", "Agent 1");
    const reroled = await run(registry, "team.role", { agent: "impl-1", role: "impl-2" }, lead);
    expect(reroled.ok && reroled.value).toEqual({
      paneId: "pane-2",
      team: { id: "team-1", name: "api", role: "impl-2" },
    });
    expect(workspaces[0].panes[1].team).toEqual({ teamId: "team-1", role: "impl-2", roleId: null });
    mail.takeAtTurnEnd("pane-2");
    // The address a lead can actually be told to use.
    names("pane-1", "impl-2", "pane-2");
    const sent = await run(
      registry,
      "mail.send",
      { to: "impl-2", kind: "task", body: "take the parser" },
      lead,
    );
    expect(sent.ok).toBe(true);
    const [m] = mail.takeAtTurnEnd("pane-2");
    expect(m.toPaneId).toBe("pane-2");
  });

  it("asks the deck's owner for the member's team, and says the catalog's refusal of the seat", async () => {
    const { registry, reassign, workspaces } = setup(true);
    const lead = from("pane-1", "ws-1", "Agent 1");
    const open = [{ role: "reviewer", address: "reviewer-1" }];
    reassign.mockResolvedValueOnce({ ok: false, refusal: { kind: "refused", refusal: { why: { kind: "taken" }, address: "lead", open } } });
    const clash = await run(registry, "team.role", { agent: "impl-1", role: "lead" }, lead);
    expect(reassign).toHaveBeenLastCalledWith("ws-1", "pane-1", "pane-2", "lead");
    expect(clash.ok).toBe(false);
    if (!clash.ok) expect(clash.error.message).toContain('"lead" is taken on that team — an address is one member, so it has to be unique; this team is open to reviewer-1');
    expect(workspaces[0].panes[1].team).toEqual({ teamId: "team-1", role: "impl-1", roleId: null });
  });

  it("answers the role as the deck's owner wrote it, and the role beside the address when the place holds another", async () => {
    const { registry, reassign } = setup(true);
    reassign.mockResolvedValueOnce({ ok: true, role: "impl-2", roleId: null, team: { id: "team-1", name: "api" } });
    const reroled = await run(registry, "team.role", { agent: "impl-1", role: " IMPL-2 " }, from("pane-1", "ws-1", "Agent 1"));
    expect(reroled.ok && reroled.value).toEqual({ paneId: "pane-2", team: { id: "team-1", name: "api", role: "impl-2" } });
    // The head of another role is still `lead`: the answer says which role.
    reassign.mockResolvedValueOnce({ ok: true, role: "lead", roleId: "chief", team: { id: "team-1", name: "api" } });
    const headed = await run(registry, "team.role", { agent: "lead", role: "chief" }, from("pane-1", "ws-1", "Agent 1"));
    expect(headed.ok && headed.value).toEqual({ paneId: "pane-1", team: { id: "team-1", name: "api", role: "lead", roleId: "chief" } });
  });

  it("records the role that changed, and briefs nobody from here", async () => {
    // Recording the role alone once built teams whose members never learned
    // they were on one, and this command briefed them itself to close that.
    // It was the second of two producers, reading the roster from the plan
    // because the deck "might not have caught up" — and the first, the
    // roster dialog, was deleted with its call. The briefing now follows
    // MEMBERSHIP off the deck (`membershipWatch`), for this door and every
    // other; the command's whole job is the roster write.
    const { registry, mail, workspaces } = setup(true);
    const lead = from("pane-1", "ws-1", "Agent 1");
    await run(registry, "team.role", { agent: "impl-1", role: "impl-2" }, lead);

    expect(workspaces[0].panes[1].team).toEqual({ teamId: "team-1", role: "impl-2", roleId: null });
    expect(mail.takeAtTurnEnd("pane-2")).toEqual([]);
    expect(mail.takeAtTurnEnd("pane-1")).toEqual([]);
  });

  it("refuses a blank role rather than settling nothing", async () => {
    // The registry accepts "" for a required string; a member with no
    // address is one no teammate can reach, so the blank is refused in words
    // — an agent cannot see a silent no-op and keeps building on it.
    const { registry, mail, workspaces } = setup(true);
    const lead = from("pane-1", "ws-1", "Agent 1");
    const blank = await run(registry, "team.role", { agent: "impl-1", role: "  " }, lead);
    expect(blank.ok).toBe(false);
    if (!blank.ok) expect(blank.error.message).toContain("needs a role");
    expect(workspaces[0].panes[1].team).toEqual({ teamId: "team-1", role: "impl-1", roleId: null });
    expect(mail.takeAtTurnEnd("pane-2")).toEqual([]);
  });

  it("says why a roster with nobody to hand out work is no team", async () => {
    // The catalog's rule, said on the path an agent drives: a leaderless
    // team is one where sendRefusal would refuse every task with nobody
    // able to explain why.
    const { registry, reassign } = setup(true);
    const leaderless = { why: { kind: "misfit" as const, problem: { kind: "leaderless" as const } }, address: "impl-2", open: [] };
    reassign.mockResolvedValueOnce({ ok: false, refusal: { kind: "refused", refusal: leaderless } });
    const headless = await run(registry, "team.role", { agent: "lead", role: "impl-2" }, from("pane-1", "ws-1", "Agent 1"));
    expect(headless.ok).toBe(false);
    if (!headless.ok) expect(headless.error.message).toContain('role "impl-2" does not fit that team — a team needs one lead');
  });

  it("asks the deck's owner as the caller, and says by name whose team a member of another one is", async () => {
    // A role is an address inside one team: whose team the member is is
    // judged by the owner, in the step that writes it — the caller asking
    // as itself — and the refusal says whose the member is rather than
    // pretending it is nowhere.
    const { registry, workspaces, reassign, names } = setup(true);
    workspaces[0].panes.push(pane("pane-3", { teamId: "team-2", role: "lead" }));
    names("pane-1", "lead@team-2", "pane-3");
    reassign.mockResolvedValueOnce({ ok: false, refusal: { kind: "elsewhere", team: "web", mine: "api" } });
    const foreign = await run(registry, "team.role", { agent: "lead@team-2", role: "impl-1" }, from("pane-1", "ws-1", "Agent 1"));
    expect(reassign).toHaveBeenLastCalledWith("ws-1", "pane-1", "pane-3", "impl-1");
    expect(foreign.ok).toBe(false);
    if (!foreign.ok) {
      expect(foreign.error.message).toContain('on team "web"');
      expect(foreign.error.message).toContain('not on "api"');
    }
    expect(workspaces[0].panes[2].team).toEqual({ teamId: "team-2", role: "lead", roleId: null });
  });

  it("names the team a member stood on when named, should it be gone by the time the owner looks", async () => {
    const { registry, reassign } = setup(true);
    reassign.mockResolvedValueOnce({ ok: false, refusal: { kind: "gone" } });
    const gone = await run(registry, "team.role", { agent: "impl-1", role: "impl-2" }, from("pane-1", "ws-1", "Agent 1"));
    expect(gone.ok).toBe(false);
    if (!gone.ok) expect(gone.error.message).toContain('impl-1 is no longer on team "api"');
  });

  it("keeps every role reachable through a rename — the name is an address, not a key", async () => {
    // The roster is held by team id: renaming the team touches no pane, and
    // a role settled a moment later lands on the same team under its new name.
    const { registry, workspaces } = setup(true);
    const lead = from("pane-1", "ws-1", "Agent 1");
    workspaces.splice(0, workspaces.length, ...renameTeam(workspaces, "ws-1", "team-1", "platform"));
    expect(workspaces[0].panes.map((pane) => pane.team)).toEqual([
      { teamId: "team-1", role: "lead", roleId: null },
      { teamId: "team-1", role: "impl-1", roleId: null },
    ]);
    const reroled = await run(registry, "team.role", { agent: "impl-1", role: "impl-2" }, lead);
    expect(reroled.ok && reroled.value).toMatchObject({ team: { id: "team-1", name: "platform" } });
  });
});

describe("registerMailCommands", () => {
  it("takes every command away again, so they stop being MCP tools", () => {
    const { registry, dispose } = setup();
    for (const id of ["mail.send", "mail.inbox", "team.role"]) {
      expect(registry.has(id)).toBe(true);
    }
    dispose();
    for (const id of ["mail.send", "mail.inbox", "team.role"]) {
      expect(registry.has(id)).toBe(false);
    }
  });
});

describe("mail.cancel", () => {
  /** Send one message and hand back the id the tool answered with. */
  async function sent(registry: CommandRegistry, body = "ship it") {
    const result = await run(
      registry,
      "mail.send",
      { to: "impl-1", kind: "task", body },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(true);
    return result.ok ? idOf(result) : "";
  }

  it("takes back a message nobody has come for", async () => {
    const { registry, mail } = setup();
    const id = await sent(registry);
    const result = await run(
      registry,
      "mail.cancel",
      { id, to: "impl-1" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result).toEqual({
      ok: true,
      value: { status: "cancelled", note: expect.any(String) },
    });
    expect(mail.takeAtTurnEnd("pane-2")).toEqual([]);
  });

  it("says too-late once the recipient has read it", async () => {
    const { registry, mail } = setup();
    const id = await sent(registry);
    mail.inbox("pane-2");
    const result = await run(
      registry,
      "mail.cancel",
      { id, to: "impl-1" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(true);
    if (result.ok) expect(result.value).toMatchObject({ status: "too-late" });
  });

  it("names a role as what it is, rather than calling it a missing message", async () => {
    // Every other mail argument is an address, so this is the likeliest slip.
    // Telling the agent "no such message" would send it hunting for the wrong
    // problem entirely.
    const { registry } = setup();
    await sent(registry);
    const result = await run(
      registry,
      "mail.cancel",
      { id: "impl-1", to: "impl-1" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toContain("is not a message id");
  });

  it("answers a borrowed id exactly as it answers one that never existed", async () => {
    // The whole point of merging those refusals. If somebody else's id read
    // differently from a made-up one, an agent could walk the ids until the
    // wording changed and count a conversation it never saw.
    const { registry } = setup();
    const real = await sent(registry);
    const borrowed = await run(
      registry,
      "mail.cancel",
      { id: real, to: "lead" },
      from("pane-2", "ws-1", "Agent 2"),
    );
    const invented = await run(
      registry,
      "mail.cancel",
      { id: "mail-999", to: "lead" },
      from("pane-2", "ws-1", "Agent 2"),
    );
    expect(borrowed.ok).toBe(false);
    expect(invented.ok).toBe(false);
    if (!borrowed.ok && !invented.ok) {
      expect(borrowed.error.message).toBe(
        invented.error.message.replace("mail-999", real),
      );
    }
  });

  it("refuses an address that reaches nobody before it looks at the route", async () => {
    // Step three, and it is reached only because the id already proved to be
    // the caller's — so the answer says something about the caller's own
    // address book and nothing about anyone else's traffic.
    const { registry, mail } = setup();
    const id = await sent(registry);
    const result = await run(
      registry,
      "mail.cancel",
      { id, to: "impl-9" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toContain("impl-9");
    expect(mail.takeAtTurnEnd("pane-2")).toHaveLength(1);
  });

  it("refuses when the recipient named is not the one it went to", async () => {
    // The confirmation earns its place here: a mistyped id would otherwise
    // reach into a message the caller never meant to touch. Its own traffic,
    // so this refusal may be plain.
    const { registry, mail } = setup();
    const id = await sent(registry);
    const result = await run(
      registry,
      "mail.cancel",
      { id, to: "lead" },
      from("pane-1", "ws-1", "Agent 1"),
    );
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.message).toContain("went somewhere else");
    // And the message is untouched.
    expect(mail.takeAtTurnEnd("pane-2")).toHaveLength(1);
  });
});

describe("mail between workspaces", () => {
  /** Two projects: ws-1 holds api (team-1, lead pane-1); ws-2 holds team-x
   * (lead pane-9). */
  const projects = () => {
    const workspaces = [
      workspace(
        "ws-1",
        "keepdeck",
        [pane("pane-1", { teamId: "team-1", role: "lead" })],
        [{ id: "team-1", name: "api", location: { kind: "attached", cwd: "/a" } }],
      ),
      workspace(
        "ws-2",
        "mocha",
        [pane("pane-9", { teamId: "team-x", role: "lead" })],
        [{ id: "team-x", name: "android", location: { kind: "attached", cwd: "/m" } }],
      ),
    ];
    const door = addressDoor({ "pane-1": { "lead@team-x": "pane-9" }, "pane-9": { "lead@team-1": "pane-1" } });
    const mail = createMailManager({
      activityOf: () => READY,
      subscribeActivity: () => () => {},
      subscribeChannels: () => () => {},
      wake: () => true,
      now: () => 1_000,
      schedule: () => () => {},
    });
    const registry: CommandRegistry = createCommandRegistry();
    registerMailCommands(registry, {
      mail,
      forgotten: () => false,
      workspaces: () => workspaces,
      resolve: door.resolve,
      reassign: async () => ({ ok: false, refusal: { kind: "gone" } }),
      reachOf: () => ({ kind: "running" }),
    });
    return { registry, mail };
  };
  const keepdeckLead = from("pane-1", "ws-1", "Agent 1");
  const mochaLead = from("pane-9", "ws-2", "Agent 9");

  it("shows another project's lead the sender by its team's id, and a reply copying it comes back", async () => {
    const { registry, mail } = projects();
    const sent = await run(registry, "mail.send", { to: "lead@team-x", kind: "task", body: "feedback: three problems" }, keepdeckLead);
    expect(sent.ok).toBe(true);
    const read = await run(registry, "mail.inbox", {}, mochaLead);
    if (!read.ok) throw new Error("inbox refused");
    const messages = messagesOf(read);
    expect(messages[0]).toMatchObject({ kind: "task", from: { address: "lead@team-1" } });
    const reply = await run(registry, "mail.send", { to: addressOf(messages[0]), kind: "answer", body: "on it" }, mochaLead);
    expect(reply.ok).toBe(true);
    expect(mail.takeAtTurnEnd("pane-1").map((m) => m.kind)).toEqual(["answer"]);
  });

  it("takes back a message sent across by the same address", async () => {
    const { registry } = projects();
    const sent = await run(registry, "mail.send", { to: "lead@team-x", kind: "note", body: "draft" }, keepdeckLead);
    if (!sent.ok) throw new Error("send refused");
    const cancelled = await run(registry, "mail.cancel", { id: idOf(sent), to: "lead@team-x" }, keepdeckLead);
    expect(cancelled.ok).toBe(true);
  });
});
