import { CommandRefusal } from "../../presentation/commandFailure";
import type { ArgSpec, CommandArgs, CommandRegistry, CommandSource } from "../../domain/commands";
import { paneDisplayTitle, teamOfPane } from "../../domain/deck";
import { commandAsker } from "../asker";
import { NOTHING } from "../closing/consent";
import { typeIntoPane } from "../typeIntoPane";
import { CONTROL_WORDS } from "../../presentation/agentControlWords";
import { agentIntentOutcomeText, refusalText, restartOutcomeText } from "../../presentation/lifecycleWords";
import { resumeOutcomeText } from "../../presentation/resumeWords";
import { personAsked } from "../../presentation/stage/landing";
import { suspendResultText } from "../../presentation/suspendWords";
import { requiredStr, str, text } from "./args";
import { controlled } from "./control";
import type { CoreCommandDeps } from ".";
import { namedPane, selectedPane, targetPane, targetProject } from "./targets";

/**
 * The `agent.*` and `pane.*` area of the core set: addressing a pane that
 * exists — focus, close, suspend, resume, and typing into it. Landing one
 * is its own area (`./spawn`).
 */
export function registerPaneCommands(
  registry: CommandRegistry,
  deps: Pick<CoreCommandDeps, "deck" | "agents" | "showPane" | "revealPane" | "requestCloseAgent" | "close" | "stopAgent" | "restartAgent" | "suspendAgent" | "resumeAgent" | "reachOf" | "judgeControl">,
): (() => void)[] {
  /** A pane brought in front of the person as its caller asks: the
   * person's call — through a plugin, the voice — shows it, as a tray chip
   * does; an agent's, or an outside call no pane on the deck holds,
   * reveals it. */
  const bringForward = (source: CommandSource, projectId: string, paneId: string) => {
    const shown = personAsked(commandAsker(source, deps.deck().projects)?.kind);
    (shown ? deps.showPane : deps.revealPane)(projectId, paneId);
  };
  /** The pane a command controls, by its id, once its caller may. */
  const controlledPane = (args: CommandArgs, source: CommandSource) =>
    controlled(deps, source, () => {
      const project = targetProject(deps.deck(), str(args, "project"));
      const pane = targetPane(project, requiredStr(args, "agent"));
      return { project, pane, teamId: pane.team.teamId, label: paneDisplayTitle(pane, project.panes.indexOf(pane), deps.agents()) };
    });
  const AGENT: ArgSpec = {
    name: "agent",
    type: "string",
    required: true,
    description: "The agent's pane id, such as pane-12, from project.list. A title is not accepted",
  };
  const PROJECT: ArgSpec = {
    name: "project",
    type: "string",
    description: "Project name or id; the active one when omitted",
  };
  const paneArgs: ArgSpec[] = [AGENT, PROJECT];
  return [
    registry.register({
      id: "pane.target",
      title: "Resolve the active pane input target, and the team it is on",
      args: [],
      run: () => {
        const deck = deps.deck();
        const project = targetProject(deck, undefined);
        const pane = selectedPane(deck, project);
        // The pane's team rides along for a caller that wants to add to it;
        // this is not a choice of "the active team".
        return {
          projectId: project.id,
          paneId: pane.id,
          teamId: teamOfPane(project, pane).id,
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
          name: "project",
          type: "string",
          description: "Project name or id; the active one when omitted",
        },
      ],
      run: (args, source) => {
        const deck = deps.deck();
        const project = targetProject(deck, str(args, "project"));
        const pane = namedPane(deps.agents(), project, requiredStr(args, "agent"));
        bringForward(source, project.id, pane.id);
        return { projectId: project.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "agent.close",
      title: `Close an agent and its pane. Its team and the team's folder stay, also when it was the last one there. ${CONTROL_WORDS.needs}`,
      args: paneArgs,
      run: async (args, source) => {
        const { project, pane, label, asker } = await controlledPane(args, source);
        // A person's words can be misheard, so theirs opens the dialog of ⌘W.
        // An agent's role is its permission.
        if (asker.kind === "user") {
          deps.requestCloseAgent(project.id, pane.id, label);
          return { projectId: project.id, paneId: pane.id, confirm: "dialog" };
        }
        const outcome = await deps.close({ kind: "agent", project: { id: project.id, instance: project.instance }, paneId: pane.id, consent: NOTHING });
        const refused = agentIntentOutcomeText(outcome, label);
        if (refused !== null) throw new CommandRefusal(refused);
        return { projectId: project.id, paneId: pane.id, closing: true };
      },
    }),
    registry.register({
      id: "agent.stop",
      title: `Stop an agent in place and keep its conversation. ${CONTROL_WORDS.needs}`,
      args: paneArgs,
      run: async (args, source) => {
        const { project, pane, label } = await controlledPane(args, source);
        const refused = agentIntentOutcomeText(await deps.stopAgent(project, pane.id), label);
        if (refused !== null) throw new CommandRefusal(refused);
        return { projectId: project.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "agent.restart",
      title: `Restart an agent in its current conversation or explicitly start a new session. ${CONTROL_WORDS.needs}`,
      args: [...paneArgs, {
        name: "mode",
        type: "string",
        description: 'Use "resume" (default) to keep the current conversation or "fresh" to start a new session',
      }],
      run: async (args, source) => {
        const mode = args.mode === undefined ? "resume" : requiredStr(args, "mode");
        if (mode !== "resume" && mode !== "fresh") throw new CommandRefusal('Expected mode "resume" or "fresh".');
        const { project, pane, label } = await controlledPane(args, source);
        const refused = restartOutcomeText(await deps.restartAgent(project.id, pane.id, mode), mode);
        if (refused !== null) throw new CommandRefusal(`${label} — ${refused}`);
        return { projectId: project.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "agent.suspend",
      title: `Suspend an agent pane (stops it, keeps the pane). ${CONTROL_WORDS.needs}`,
      args: paneArgs,
      // Not destructive, and so not behind the confirm dialog a person's
      // `agent.close` opens: the pane, its worktree and its session all survive, and the
      // agent comes back with a resume.
      run: async (args, source) => {
        const { project, pane, label } = await controlledPane(args, source);
        // A caller that hears "ok" must be able to believe it, and one that
        // hears "no" deserves the real reason — the same sentence the hotkey
        // shows, not a second guess at it.
        const refused = suspendResultText(await deps.suspendAgent(project.id, pane.id), label);
        if (refused !== null) throw new CommandRefusal(refused);
        return { projectId: project.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "agent.resume",
      title: `Resume a stopped agent pane. ${CONTROL_WORDS.needs}`,
      args: paneArgs,
      // The inverse of `agent.suspend`. Without it an automation that parks an
      // agent has stranded it: nothing it can address brings the pane back.
      run: async (args, source) => {
        const { project, pane, label } = await controlledPane(args, source);
        // The flow decides and reports; guessing the answer here is what let
        // the sibling command claim success for a resume that did nothing.
        const refused = resumeOutcomeText(await deps.resumeAgent(project.id, pane.id), label);
        if (refused !== null) throw new CommandRefusal(refused);
        return { projectId: project.id, paneId: pane.id };
      },
    }),
    registry.register({
      id: "pane.write",
      title: `Send text into an agent pane. ${CONTROL_WORDS.needs}`,
      args: [
        { name: "text", type: "string", required: true, description: "Text to send" },
        AGENT,
        PROJECT,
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
        const { project, pane } = await controlledPane(args, source);
        // Through the shared reader, VERBATIM: a lone space is legitimate text
        // to send a terminal, so this is the one argument kind that must not be
        // trimmed or refused for being blank.
        const payload = text(args, "text");
        const took = await typeIntoPane(pane.id, deps.reachOf(pane.id), { kind: mode === "type" ? "text" : "paste", text: payload, submit: args.submit === true });
        // Refused in the words every surface says it in.
        if (took === "leaving") throw new CommandRefusal(refusalText({ kind: "targetLeaving" }));
        if (took !== "taken") throw new CommandRefusal("the pane has no live session");
        if (args.focusInput === true) bringForward(source, project.id, pane.id);
        return { projectId: project.id, paneId: pane.id };
      },
    }),
  ];
}
