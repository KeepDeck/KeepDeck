import { CommandRefusal } from "../../presentation/commandFailure";
import type { ArgSpec, CommandRegistry, CommandSource } from "../../domain/commands";
import { paneDisplayTitle, teamOfPane } from "../../domain/deck";
import { commandAsker } from "../asker";
import { typeIntoPane } from "../typeIntoPane";
import { agentIntentOutcomeText, refusalText, restartOutcomeText } from "../../presentation/lifecycleWords";
import { resumeOutcomeText } from "../../presentation/resumeWords";
import { personAsked } from "../../presentation/stage/landing";
import { suspendResultText } from "../../presentation/suspendWords";
import { requiredStr, str, text } from "./args";
import type { CoreCommandDeps } from ".";
import { targetPane, targetWorkspace } from "./targets";

/**
 * The `agent.*` and `pane.*` area of the core set: addressing a pane that
 * exists — focus, close, suspend, resume, and typing into it. Landing one
 * is its own area (`./spawn`).
 */
export function registerPaneCommands(
  registry: CommandRegistry,
  deps: Pick<CoreCommandDeps, "deck" | "agents" | "showPane" | "revealPane" | "requestCloseAgent" | "stopAgent" | "restartAgent" | "suspendAgent" | "resumeAgent" | "reachOf">,
): (() => void)[] {
  /** A pane brought in front of the person as its caller asks: the
   * person's call — through a plugin, the voice — shows it, as a tray chip
   * does; an agent's, or an outside call no pane on the deck holds,
   * reveals it. */
  const bringForward = (source: CommandSource, wsId: string, paneId: string) => {
    const shown = personAsked(commandAsker(source, deps.deck().workspaces)?.kind);
    (shown ? deps.showPane : deps.revealPane)(wsId, paneId);
  };
  const paneArgs: ArgSpec[] = [
    {
      name: "agent",
      type: "string",
      description: "Agent pane title, name, or id; the selected one when omitted",
    },
    {
      name: "workspace",
      type: "string",
      description: "Workspace name or id; the active one when omitted",
    },
  ];
  return [
    registry.register({
      id: "pane.target",
      title: "Resolve the active pane input target, and the team it is on",
      args: [],
      run: () => {
        const deck = deps.deck();
        const workspace = targetWorkspace(deck, undefined);
        const pane = targetPane(deck, deps.agents(), workspace, undefined);
        // The pane's team rides along for a caller that wants to add to it;
        // this is not a choice of "the active team".
        return {
          workspaceId: workspace.id,
          paneId: pane.id,
          teamId: teamOfPane(workspace, pane).id,
        };
      },
    }),
    registry.register({
      id: "agent.focus",
      title: "Select an agent pane, entering its team on the way",
      args: [
        {
          name: "agent",
          type: "string",
          required: true,
          description: "Agent pane title, name, or id",
        },
        {
          name: "workspace",
          type: "string",
          description: "Workspace name or id; the active one when omitted",
        },
      ],
      run: (args, source) => {
        const deck = deps.deck();
        const ws = targetWorkspace(deck, str(args, "workspace"));
        // `agent` is required here (unlike every other command in this set,
        // where the selected pane is the default), so a blank one must be
        // refused rather than resolve to the pane already focused.
        const pane = targetPane(deck, deps.agents(), ws, requiredStr(args, "agent"));
        bringForward(source, ws.id, pane.id);
        return { workspaceId: ws.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "agent.close",
      title: "Close an agent pane (opens the confirm dialog)",
      args: paneArgs,
      run: (args) => {
        const deck = deps.deck();
        const agents = deps.agents();
        const ws = targetWorkspace(deck, str(args, "workspace"));
        const pane = targetPane(deck, agents, ws, str(args, "agent"));
        const label = paneDisplayTitle(pane, ws.panes.indexOf(pane), agents);
        deps.requestCloseAgent(ws.id, pane.id, label);
        return { workspaceId: ws.id, paneId: pane.id, confirm: "dialog" };
      },
    }),
    registry.register({
      id: "agent.stop",
      title: "Stop an agent in place and keep its conversation",
      args: paneArgs,
      run: async (args) => {
        const deck = deps.deck();
        const agents = deps.agents();
        const ws = targetWorkspace(deck, str(args, "workspace"));
        const pane = targetPane(deck, agents, ws, str(args, "agent"));
        const label = paneDisplayTitle(pane, ws.panes.indexOf(pane), agents);
        const refused = agentIntentOutcomeText(await deps.stopAgent(ws, pane.id), label);
        if (refused !== null) throw new CommandRefusal(refused);
        return { workspaceId: ws.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "agent.restart",
      title: "Restart an agent in its current conversation or explicitly start a new session",
      args: [...paneArgs, {
        name: "mode",
        type: "string",
        description: 'Use "resume" (default) to keep the current conversation or "fresh" to start a new session',
      }],
      run: async (args) => {
        const mode = args.mode === undefined ? "resume" : requiredStr(args, "mode");
        if (mode !== "resume" && mode !== "fresh") throw new CommandRefusal('Expected mode "resume" or "fresh".');
        const deck = deps.deck();
        const agents = deps.agents();
        const ws = targetWorkspace(deck, str(args, "workspace"));
        const pane = targetPane(deck, agents, ws, str(args, "agent"));
        const label = paneDisplayTitle(pane, ws.panes.indexOf(pane), agents);
        const refused = restartOutcomeText(await deps.restartAgent(ws.id, pane.id, mode), mode);
        if (refused !== null) throw new CommandRefusal(`${label} — ${refused}`);
        return { workspaceId: ws.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "agent.suspend",
      title: "Suspend an agent pane (stops it, keeps the pane)",
      args: paneArgs,
      // Not destructive, and so not behind the confirm dialog `agent.close`
      // uses: the pane, its worktree and its session all survive, and the
      // agent comes back with a resume.
      run: async (args) => {
        const deck = deps.deck();
        const agents = deps.agents();
        const ws = targetWorkspace(deck, str(args, "workspace"));
        const pane = targetPane(deck, agents, ws, str(args, "agent"));
        const label = paneDisplayTitle(pane, ws.panes.indexOf(pane), agents);
        // A caller that hears "ok" must be able to believe it, and one that
        // hears "no" deserves the real reason — the same sentence the hotkey
        // shows, not a second guess at it.
        const refused = suspendResultText(await deps.suspendAgent(ws.id, pane.id), label);
        if (refused !== null) throw new CommandRefusal(refused);
        return { workspaceId: ws.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "agent.resume",
      title: "Resume a stopped agent pane",
      args: paneArgs,
      // The inverse of `agent.suspend`. Without it an automation that parks an
      // agent has stranded it: nothing it can address brings the pane back.
      run: async (args) => {
        const deck = deps.deck();
        const agents = deps.agents();
        const ws = targetWorkspace(deck, str(args, "workspace"));
        const pane = targetPane(deck, agents, ws, str(args, "agent"));
        const label = paneDisplayTitle(pane, ws.panes.indexOf(pane), agents);
        // The flow decides and reports; guessing the answer here is what let
        // the sibling command claim success for a resume that did nothing.
        const refused = resumeOutcomeText(await deps.resumeAgent(ws.id, pane.id), label);
        if (refused !== null) throw new CommandRefusal(refused);
        return { workspaceId: ws.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "pane.write",
      title: "Send text into an agent pane",
      args: [
        { name: "text", type: "string", required: true, description: "Text to send" },
        {
          name: "agent",
          type: "string",
          description: "Agent pane title, name, or id; the selected one when omitted",
        },
        {
          name: "workspace",
          type: "string",
          description: "Workspace name or id; the active one when omitted",
        },
        {
          name: "submit",
          type: "boolean",
          description: "Also press Enter after the text",
        },
        {
          name: "mode",
          type: "string",
          description:
            "'type' inserts raw keystrokes that stay inline and editable (no [Pasted…] collapse); 'paste' uses bracketed paste (default)",
        },
        {
          name: "focusInput",
          type: "boolean",
          description: "Select the target pane and return keyboard focus to it",
        },
      ],
      run: async (args, source) => {
        // Validate the mode up front: a misspelled value must NOT silently
        // fall through to paste — that is the exact [Pasted…] collapse this
        // command's type mode exists to avoid (args-validation philosophy,
        // domain/commands/args.ts: reject rather than silently do nothing).
        const mode = str(args, "mode");
        if (mode !== undefined && mode !== "type" && mode !== "paste") {
          throw new CommandRefusal(
            `unknown pane.write mode ${JSON.stringify(String(mode))} — expected "type" or "paste"`,
          );
        }
        const deck = deps.deck();
        const ws = targetWorkspace(deck, str(args, "workspace"));
        const pane = targetPane(deck, deps.agents(), ws, str(args, "agent"));
        // Through the shared reader, VERBATIM: a lone space is legitimate text
        // to send a terminal, so this is the one argument kind that must not be
        // trimmed or refused for being blank.
        const payload = text(args, "text");
        const took = await typeIntoPane(pane.id, deps.reachOf(pane.id), { kind: mode === "type" ? "text" : "paste", text: payload, submit: args.submit === true });
        // Refused in the words every surface says it in.
        if (took === "leaving") throw new CommandRefusal(refusalText({ kind: "targetLeaving" }));
        if (took !== "taken") throw new CommandRefusal("the pane has no live session");
        if (args.focusInput === true) bringForward(source, ws.id, pane.id);
        return { workspaceId: ws.id, paneId: pane.id };
      },
    }),
  ];
}
