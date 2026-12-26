/**
 * The mail commands — `mail.send`, `mail.inbox`, `mail.cancel` — and
 * `team.role`, the one roster write an agent may make: what an agent uses
 * to reach another agent and to say what a teammate is called, and
 * therefore the MCP tools it sees for both.
 *
 * Registered by `createMailService` rather than with the core set, because
 * they must come and go with the feature's toggle: a registered command is
 * an MCP tool, and one that exists only to refuse advertises a capability
 * the deck has switched off.
 *
 * Every command here reads WHO IS CALLING and refuses anyone it cannot
 * name. That is not a formality — the sender's identity is the reply
 * address, the thing a `task` is weighed against, the only answer to "whose
 * inbox is this", and the team whose roles may be changed.
 */
import { AGENT_DOWN_WORDS } from "../../presentation/agentDownWords";
import {
  type CommandArgs,
  type CommandRegistry,
  type CommandSource,
} from "../../domain/commands";
import {
  findTeamInDeck,
  findWorkspaceOfPane,
  teamOfPane,
  type AgentDown,
  type AgentReach,
  type Pane,
  type Workspace,
} from "../../domain/deck";
import type { WriteSource } from "../../domain/lifecycle";
import {
  SENDABLE_KINDS,
  WHEN_MAIL_LANDS,
  headAddress,
  isMessageId,
  kindGuidance,
  seatsOnTeam,
  senderAddress,
  senderOf,
  teamOf,
  type Mail,
  type MailCaller,
  type MailSender,
} from "../../domain/mail";
import type { AddressBook } from "../../ipc/generated/roles/AddressBook";
import type { Reach } from "../../ipc/generated/roles/Reach";
import type { Resolved } from "../../ipc/generated/roles/Resolved";
import type { Sender } from "../../ipc/generated/roles/Sender";
import { sendRefusalWords, unresolvedWords } from "../../presentation/mailWords";
import { reassignRefusalWords } from "../../presentation/rosterWords";
import type { DeckOwner } from "../lifecycle/deckCommands";
import { addressBook, addressSender } from "./addressFacts";
import type { MailManager } from "./mailManager";
import { isOneOf } from "../../domain/json";

export interface MailCommandDeps {
  mail: MailManager;
  /** The deck as it stands, as WORKSPACES and nothing else.
   *
   * Not the `Deck` surface: that is the return type of a React hook, so
   * naming it here would make a command handler's contract depend on the view
   * layer's shape — every action, every selector, all of it — for the one
   * field it reads. What these commands need is a list of workspaces, and
   * saying so keeps them testable with a literal. */
  workspaces(): readonly Workspace[];
  /** Who an address names for `sender`, as far as `reach` goes, on the deck
   * as `book` says it — the roles domain's answer, in Rust. */
  resolve(book: AddressBook, sender: Sender, to: string, reach: Reach): Promise<Resolved>;
  /** A member of a team takes a role from now on: the deck's owner plans
   * the team as it would be, has the catalog judge its roster, and writes
   * it — every role in one change — in one step of its queue. */
  reassign: DeckOwner["reassign"];
  /** Whether a pane's agent would read something sent to it now — the
   * orchestrator's answer, which owns that question. */
  reachOf(paneId: string): AgentReach | null;
  /** Whether the lifecycle has forgotten what a write is for — a close of
   * its pane, team or workspace under way. */
  forgotten(source: WriteSource): boolean;
}

/** Where the deck holds a caller's pane, or null for one it no longer
 * holds — a pane closed between the call and now. */
function locateCaller(
  deps: MailCommandDeps,
  sender: MailCaller,
): { workspace: Workspace; pane: Pane } | null {
  const workspace = findWorkspaceOfPane(deps.workspaces(), sender.paneId);
  const pane = workspace?.panes.find((p) => p.id === sender.paneId);
  return workspace && pane ? { workspace, pane } : null;
}

/** The workspace a caller belongs to, refusing anyone who belongs to none.
 * Every command that ACTS starts with this: the caller's workspace is both
 * who they are and how far they can reach. */
function callerWorkspace(
  deps: MailCommandDeps,
  sender: MailCaller,
): { workspace: Workspace; pane: Pane } {
  const found = locateCaller(deps, sender);
  if (!found) throw new Error(NOT_AN_AGENT_MESSAGE);
  return found;
}

/** The team a reader stands on — its id, or null for a pane the deck no
 * longer holds: reading is not acting, and a closed pane's inbox is
 * answered (empty) rather than refused, so its addresses are read the way a
 * stranger would read them. */
function readerTeamOf(deps: MailCommandDeps, reader: MailCaller): string | null {
  const found = locateCaller(deps, reader);
  return found ? teamOfPane(found.workspace, found.pane).id : null;
}


const NOT_AN_AGENT_MESSAGE =
  "only an agent pane can use mail — this connection is not attached to one";

/** A send from a pane the lifecycle is closing. */
const FORGOTTEN_SENDER_MESSAGE = "not sent: this agent is being closed, so nothing it sends is kept";

/** Who `to` names for the agent at `pane`, as far as `reach` goes: its
 * pane id, or the words why nobody — asked of the roles domain against the
 * deck as it stands now. */
async function resolveTo(deps: MailCommandDeps, workspace: Workspace, pane: Pane, to: string, reach: Reach): Promise<string> {
  const workspaces = deps.workspaces();
  const resolved = await deps.resolve(addressBook(workspaces), addressSender(workspace, pane), to, reach);
  if (resolved.kind === "found") return resolved.pane;
  throw new Error(unresolvedWords(resolved, (id) => findTeamInDeck(workspaces, id)?.team.name ?? id));
}

/** The name of the team pane `paneId` stands on as the deck holds it now,
 * or nothing for a pane it no longer holds. */
function teamNameOfPane(deps: MailCommandDeps, paneId: string): string {
  const workspace = findWorkspaceOfPane(deps.workspaces(), paneId);
  const pane = workspace?.panes.find((candidate) => candidate.id === paneId);
  return workspace && pane ? teamOfPane(workspace, pane).name : "";
}

function requireSender(source: CommandSource): MailCaller {
  const sender = senderOf(source);
  if (!sender) throw new Error(NOT_AN_AGENT_MESSAGE);
  return sender;
}

function str(args: CommandArgs, name: string): string | undefined {
  const value = args[name];
  return typeof value === "string" && value.trim() ? value.trim() : undefined;
}

/**
 * One message as the calling agent sees it.
 *
 * The sender is named THREE ways because a receiver asks three different
 * questions about it, and answering them with one field is what sent an
 * agent looking for a window title: `address` is what goes in `to`, `label`
 * is how a person reads it, `paneId` is who spoke and stays the same as long
 * as that pane lives. Only `address` is an address, and the domain answers
 * it — the two delivery channels ask the same rule through [`senderName`],
 * which is [`senderAddress`] for a whole message — and a
 * projection with an opinion of its own is how this read path came to be the
 * one that showed a title while the other two showed a role.
 *
 * Field by field on purpose, never a spread: what an agent may read is a
 * decision, and a message gaining an internal field later must not start
 * arriving on the wire because nobody thought about it here.
 *
 * `readerTeamId` is the team the READER stands on: the address is shown the
 * way this reader can answer it — a teammate's bare role, another team's
 * `role@<team id>`.
 */
function wire(mail: Mail, readerTeamId: string | null) {
  return {
    id: mail.id,
    kind: mail.kind,
    body: mail.body,
    at: mail.at,
    ...(mail.replyTo ? { replyTo: mail.replyTo } : {}),
    from:
      mail.from.kind === "host"
        ? { kind: "host" as const }
        : {
            kind: "pane" as const,
            address: senderAddress(mail.from.pane, readerTeamId),
            label: mail.from.pane.label,
            paneId: mail.from.pane.paneId,
          },
  };
}

export function registerMailCommands(
  registry: CommandRegistry,
  deps: MailCommandDeps,
): () => void {
  const disposers = [
    registry.register({
      id: "mail.send",
      title: `Send a message to another agent. Answers status: queued — accepted, and handed over at ${WHEN_MAIL_LANDS}; that is normal and needs nothing from you. A recipient whose agent is not running (suspended, exited, never started — workspace.list shows which) is refused, and nothing is sent`,
      args: [
        {
          name: "to",
          type: "string",
          required: true,
          // Named the way a reply is actually addressed. Saying "title, name,
          // or id" described the fallback and left out the one name a
          // teammate can be sure of, while the briefing taught roles — so
          // the two surfaces an agent reads disagreed about how to answer.
          description:
            "Recipient's address: a teammate's, as your briefing lists it (lead, impl-1, reviewer-2) — a role's name is not one; a member of another team as <address>@<team id> (impl-1@team-3f9a1c20) — the form a message from that team shows as `from.address`, so a reply copies it. A team id reaches another workspace as well; workspace.list shows every team's id. A team's name or a pane's title is no address",
        },
        {
          name: "kind",
          type: "string",
          required: true,
          // Not a bare list any more. The kind decides what the deck books as
          // outstanding, so an agent choosing one is deciding who is left
          // waiting — and it can only weigh that if it is told. The telling
          // is [`kindGuidance`]'s whole job; this only names the values.
          description: `What this is: ${SENDABLE_KINDS.join(", ")}. ${kindGuidance(SENDABLE_KINDS)}`,
        },
        { name: "body", type: "string", required: true, description: "The message" },
        // No `replyTo`. The deck derives the edge from what this pane was
        // handed for the turn it is in — see [`MailManager.send`]. Left as an
        // argument it would be bookkeeping an agent maintains by hand, which
        // costs briefing lines, is checked by nothing, and taught agents to
        // hoard message ids they then fed to `mail.inbox`'s `since`.
      ],
      run: async (args, source) => {
        const from = requireSender(source);
        const kind = str(args, "kind");
        if (!isOneOf(SENDABLE_KINDS, kind)) {
          throw new Error(
            `unknown mail kind ${JSON.stringify(String(args.kind))} — expected one of ${SENDABLE_KINDS.join(", ")}`,
          );
        }
        const to = str(args, "to") ?? "";
        // Who `to` names is the roles domain's: a seat on the sender's own
        // team, or one on any team by its id — across workspaces too (lead
        // to lead across projects, the user's case). No consent gate: the
        // user ruled one needless.
        const asking = callerWorkspace(deps, from);
        const toPaneId = await resolveTo(deps, asking.workspace, asking.pane, to, "deck");
        // Everything below is read again AFTER the answer, in the one run
        // that writes: while the door answered, the sender may have gone, or
        // taken another seat, and a message sent under the old address
        // would be judged on powers it no longer holds.
        const { workspace, pane } = callerWorkspace(deps, from);
        // Stamp the ADDRESS the sender answers to, and the TEAM it answers
        // on. The receiver replies to whatever it is shown as the sender, so
        // showing anything that is not an address is showing it a dead end
        // — and a bare address reaches only inside the sender's own team,
        // so the team rides along for a receiver on another one.
        const standing = teamOf(workspace, pane);
        const speaking: MailSender = { ...from, role: standing.role, team: { id: standing.id } };
        // An agent that is down would not read it, and a queued message would
        // sit there while the deck told the sender it would land on its own —
        // the suspended team nobody noticed (task-557). Refused, so the sender
        // knows now and decides what to do.
        const reach = deps.reachOf(toPaneId);
        if (reach?.kind === "down") throw new Error(unreachableText(to, reach.why));
        // The lifecycle's fence: a pane it has forgotten — its close under
        // way — neither writes mail nor is written to; what it had goes
        // with the close's cleanup.
        if (deps.forgotten({ workspace: workspace.id, team: standing.id, pane: pane.id })) {
          throw new Error(FORGOTTEN_SENDER_MESSAGE);
        }
        // The recipient the address named when asked: one closed while the
        // door answered is gone, as one closing is.
        const recipientWs = findWorkspaceOfPane(deps.workspaces(), toPaneId);
        const recipient = recipientWs?.panes.find((candidate) => candidate.id === toPaneId);
        if (!recipientWs || !recipient) throw new Error(unreachableText(to, "leaving"));
        if (deps.forgotten({ workspace: recipientWs.id, team: teamOf(recipientWs, recipient).id, pane: toPaneId })) {
          throw new Error(unreachableText(to, "leaving"));
        }
        // The registry has refused a missing or wrong-typed body already.
        const body = args.body;
        if (typeof body !== "string") throw new Error("body must be a string");
        const result = deps.mail.send({
          from: speaking,
          roleId: pane.team.roleId,
          team: seatsOnTeam(workspace, standing.id),
          toPaneId,
          kind,
          body,
        });
        if (!result.ok) throw new Error(sendRefusalWords(result.refusal));
        // Said in a word rather than a boolean. Shown `delivered: false`, a
        // lead read it as failure and re-sent, while three perfectly good
        // messages sat in the queue. `queued` is every send's outcome — the
        // queue empties only at the reader's turn boundary or its own read,
        // never inside the send — and it is not
        // something the sender can or should fix. What the reader is DOING
        // is a different question, and the roster answers it.
        return {
          id: result.id,
          status: "queued",
          note: `waiting for ${WHEN_MAIL_LANDS} — it will land on its own; do not re-send`,
        };
      },
    }),

    registry.register({
      id: "mail.inbox",
      title: "Read the messages waiting for you",
      args: [
        {
          name: "all",
          type: "boolean",
          description:
            "Re-read the most recent messages still held, including ones you have already read — for when your context was rebuilt. As many as fit, newest last; nothing marks which of them you have answered. Omit for just the new ones",
        },
      ],
      run: (args, source) => {
        const reader = requireSender(source);
        // A pane reads its OWN inbox and cannot name another's. There is no
        // argument for whose mail to read, which is the cheapest possible
        // form of that rule. Its team decides how every sender is addressed
        // in the answer — see `wire`.
        const readerTeam = readerTeamOf(deps, reader);
        const { messages, waiting } = deps.mail.inbox(reader.paneId, {
          all: args.all === true,
        });
        return {
          messages: messages.map((mail) => wire(mail, readerTeam)),
          // Said in the answer because the alternative is an agent that
          // stops at what it was given: a turn's worth of mail is capped,
          // and what did not fit is invisible unless the deck says so.
          waiting,
          note:
            waiting > 0
              ? `${waiting} more waiting — read them with another mail.inbox call`
              : "nothing else is waiting for you",
        };
      },
    }),
    registry.register({
      id: "mail.cancel",
      title:
        "Take back a message you sent, if the recipient has not read it yet. It does NOT stop or interrupt the recipient — a working teammate keeps working, and the fix for a message already read is a new message, not this tool",
      args: [
        {
          name: "id",
          type: "string",
          required: true,
          description:
            "The id mail.send answered with, passed through unchanged (mail-7)",
        },
        {
          name: "to",
          type: "string",
          required: true,
          // Both, always. An agent that mistyped an id would otherwise reach
          // into a message it never meant; naming the recipient as well turns
          // that slip into a refusal instead of somebody else's mail
          // disappearing.
          description:
            "Who you sent it to, as the address that reaches them today — confirms you mean this message and not another",
        },
      ],
      run: async (args, source) => {
        const from = requireSender(source);
        const id = str(args, "id") ?? "";
        // Shape first, so a caller that passed a ROLE — the likeliest slip,
        // since every other mail argument is an address — is told what it did
        // rather than told its message does not exist.
        if (!isMessageId(id)) {
          throw new Error(
            `${JSON.stringify(id)} is not a message id — pass the id exactly as mail.send answered`,
          );
        }
        // Ownership BEFORE the address is resolved, and that order is the
        // rule rather than a preference. "That message is not yours" would
        // confirm the id exists, and an agent could walk the ids until the
        // wording changed and count a conversation it never saw. One answer
        // covers not-yours, never-existed and long-forgotten alike.
        const mail = deps.mail.findSent(from.paneId, id);
        if (!mail) {
          throw new Error(
            `no message of yours with id ${JSON.stringify(id)} — it may never have existed, or the deck may no longer be tracking it`,
          );
        }
        const { workspace, pane } = callerWorkspace(deps, from);
        const toPaneId = await resolveTo(deps, workspace, pane, str(args, "to") ?? "", "deck");
        // Its own traffic, so this one may be plain: the sender is being told
        // where its own message went. One read meanwhile answers too-late
        // below, as it would have a moment later.
        if (mail.toPaneId !== toPaneId) {
          throw new Error(
            `${id} is yours but went somewhere else — check which message you meant`,
          );
        }
        const outcome = deps.mail.cancel(from.paneId, id);
        return outcome.kind === "cancelled"
          ? { status: "cancelled", note: "it will not be delivered" }
          : {
              status: "too-late",
              note: `${id} has left the deck and cannot be taken back — send a correction as a new message if it matters`,
            };
      },
    }),
    registry.register({
      id: "team.role",
      title: "Change a teammate's role on your own team — it takes a role that grants changing roles, and the role given grants no more than yours. A different role starts a fresh conversation for an idle agent. Busy agents are refused. Stopped agents stay stopped. Changing only the address number keeps the conversation. A launch of starting means the role was saved and the new conversation is still unconfirmed.",
      args: [
        {
          name: "agent",
          type: "string",
          required: true,
          description: "A member of your own team, by its address (impl-1). A pane's title or id is no address",
        },
        {
          name: "role",
          type: "string",
          required: true,
          // No list of the roles: one composed at registration is stale the
          // moment the catalog changes — roles.list reads it as it stands. A
          // role is held at its pseudonym's address, not at its own id.
          description: `The role it takes from now on: an address (impl-2) as it is, or a role (impl, reviewer) at its next free address — the address teammates then write to, which is the role's pseudonym, not always its id: a role that heads the team is held at the head's address, ${headAddress()}, and a role of the user's own may sit at a built-in's (deep-reviewer at reviewer-2). A role of the pseudonym the member already sits at keeps its address. roles.list names every role and where it sits. Refused when the team cannot take it, or when your own role may not give it`,
        },
      ],
      /**
       * A roster settle, from an agent — the one way a role is written.
       *
       * It goes through the deck's owner, written as one deck change, rather
       * than writing the role straight in: the team's plan and the shape its
       * roster must have — one lead, unique addresses, known roles, the
       * catalog's in Rust — are asked there, in one step of the owner's
       * queue, rather than by a second, weaker copy. The roster it settles is
       * the team AS IT WILL BE: everyone on it, this member under what it was
       * asked to become.
       *
       * The team is the CALLER'S own. An address is one member inside one team,
       * so the only agents whose address this may change are the caller's
       * teammates; a member of another team in the same workspace is refused
       * by name rather than quietly re-roled. Nothing here moves an agent or
       * takes it off a team: an agent runs where its team runs, ending it is
       * `agent.close`, and an agent puts members on its own team only
       * (team.add) — another team's are that team's, or the person's.
       */
      run: async (args, source) => {
        const caller = requireSender(source);
        const { workspace, pane: me } = callerWorkspace(deps, caller);
        const ref = str(args, "agent") ?? "";
        // The address mail reads, as far as the caller's own workspace and
        // no further — the deck's owner keeps it inside the caller's team.
        const paneId = await resolveTo(deps, workspace, me, ref, "workspace");
        // The team it stood on when named — what a refusal says if it is
        // gone by the time the owner looks.
        const theirTeam = teamNameOfPane(deps, paneId);
        // A member with no address — none given, or a blank one — is one
        // no teammate can reach.
        const role = str(args, "role");
        if (role === undefined || role.trim() === "") {
          throw new Error(`${ref} needs a role — its address is the one teammates use`);
        }
        // The roster is one deck change, every role, so a handed-over
        // address is free the moment its new holder takes it — and whose
        // team it is, judged and written by the deck's owner against the
        // deck as it stands then: it finds both panes again itself. Whoever's
        // roster changed hears about it off the deck, not from here.
        const reassigned = await deps.reassign(workspace.id, me.id, paneId, role);
        if (!reassigned.ok) throw new Error(reassignRefusalWords(reassigned.refusal, ref, theirTeam));
        // The role, said beside the address when the place holds another
        // than the one its address spells: the head of `chief` is `lead`.
        const holds = reassigned.roleId !== null && { roleId: reassigned.roleId };
        return { paneId, team: { ...reassigned.team, role: reassigned.role, ...holds }, ...(reassigned.launch && { launch: reassigned.launch }) };
      },
    }),
  ];
  return () => {
    for (const dispose of disposers) dispose();
  };
}

/** Why a message to `to` was not sent: its agent is down, and what would
 * bring it back — each reason its own remedy, because asking the user to
 * "start" an agent no plugin provides sends them after the wrong thing.
 * Nothing is queued — the sender decides. */
export function unreachableText(to: string, why: AgentDown): string {
  const by = why === "suspended" || why === "suspending" ? " by the user" : "";
  const remedy = ((): string => {
    switch (why) {
      case "suspended":
        return "ask your user to resume it";
      case "parked":
        return "ask your user to start it";
      case "provisioning-failed":
        return "ask your user to retry it on the team's card";
      case "agent-unavailable":
        return "it cannot start until a plugin provides that agent";
      case "worktree-missing":
        return "ask your user to relocate it";
      case "workspace-closed":
        return "it starts when your user opens that workspace";
      case "workspace-archived":
        return "only your user can restore that workspace";
      case "exited":
        return "ask your user to restart it";
      case "failed-to-start":
        return "ask your user to retry it";
      case "suspending":
        return "ask your user to resume it once it has stopped";
      case "leaving":
        return "it is going away";
    }
  })();
  return `not sent: ${to} ${AGENT_DOWN_WORDS[why]}${by}, so its agent is not running and would not read it — ${remedy}, or write to somebody else`;
}
