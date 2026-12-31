/**
 * The OpenCode CLI plugin: identity, detection, and the spawn/resume hooks.
 * opencode creates its session id lazily — KeepDeck's own plugin
 * (injected per spawn via `OPENCODE_CONFIG_CONTENT`, which MERGES into the
 * user's config; nothing is installed on their side) reports it back
 * through the bridge, catching `/new` typed inside the TUI too.
 */
import {
  launchPlans,
  type PluginAgents,
  type PluginSettings,
  type SpawnPlanInput,
  type SpawnPlanOutput,
} from "@keepdeck/plugin-api";
import { generationOf, type Client } from "./version";
import { icon } from "./icon";
import { opencodeBinding } from "./binding";
import { opencodePresentations } from "./presentation";
import { opencodeHistory, type HistoryPorts } from "./history";
import { bareFloor, stageLaunch, type LaunchPorts } from "./launch";
import { skillsConfigDirs, type LayoutPorts } from "./layout";
import { listModels, prepareSession } from "./models";
import { opencodeModel } from "./reportedModel";
import { OPENCODE_MAIL_CHANNELS, opencodeRoleContext, renderOpencodeMail } from "./mail";
import { OPENCODE_SESSION_ENV, sessionOpening, type OpeningPorts } from "./opening";
import { attributeOpencodeEvent, normalizeOpencodeStatus } from "./status";
import { SESSION_TABS, sessionTabs } from "./tabs";
import { servicePlan, sharedServerField, validateOpenCode } from "./service";
import { normalizeOpencodeUsage } from "./usage";

/** What the plugin needs from the host — the parts of its context it uses. */
export type OpencodePorts = Omit<LaunchPorts, "configDirs" | "client" | "tabs"> &
  LayoutPorts &
  Omit<OpeningPorts, "client"> &
  HistoryPorts & {
    agents: PluginAgents;
    settings: Pick<PluginSettings, "registerSection" | "read">;
  };

interface ClientRegistration {
  client: Client;
  label: string;
  prepareLocal?(input: SpawnPlanInput, output: SpawnPlanOutput): Promise<void>;
}

export function registerOpencode(
  ctx: OpencodePorts,
  registration: ClientRegistration,
): void {
  const { client, label, prepareLocal } = registration;
  ctx.settings.registerSection({ label, fields: [SESSION_TABS, sharedServerField(client)] });
  const opening = sessionOpening({ ...ctx, client });
  const launchPorts: LaunchPorts = { ...ctx, client, configDirs: skillsConfigDirs(ctx), tabs: sessionTabs(ctx.settings) };
  const service = servicePlan(ctx, client);
  ctx.agents.register({
    id: client,
    label,
    icon,
    detect: { bin: client },
    presentation: opencodePresentations[client],
    binding: opencodeBinding,
    // opencode has a native client/server split: the host can run this pane
    // as a local thin client (`attach <ep>` on 1.x, `--server <ep>` on 2.x)
    // against an opencode server on a VPS. Support and http/https schemes are declared once in
    // the manifest; the hooks only implement the behavior.
    history: opencodeHistory(ctx),
    // Pane usage from the injected reporter's `message.updated` envelopes.
    // No account windows — opencode exposes none (see [`normalizeOpencodeUsage`]).
    usage: {
      normalize: normalizeOpencodeUsage,
    },
    model: opencodeModel,
    // Turn lifecycle from the same reporter's bus subscription — which is
    // why this agent needs no transcript recovery: an interrupt is stated
    // on the bus like everything else. It is stated as an ERROR, though,
    // named `MessageAbortedError` and published before the idle behind it,
    // so what tells an interrupted turn from a broken one is the name and
    // not the shape (see [`normalizeOpencodeStatus`]).
    //
    // The other two edges no other agent gives us: permission.replied
    // resolves an approval, and question.asked is the only word anywhere
    // for a turn standing on a choice put in front of the user.
    //
    // Mail is the courier's half: it asks, and what it gets back it puts
    // straight into the session — with a turn for somebody's words,
    // without one for standing context. Which is also why this pane is
    // never woken by typing at it: `wake: "bridge"` sends the deck's nudge
    // to the courier, which is already inside the process and can start a
    // turn properly. Declared statically, so an install missing
    // mail-courier.js leaves mail to expire rather than fall back to the
    // terminal — a broken install should look broken, not different.
    status: {
      normalize: normalizeOpencodeStatus,
      attribute: attributeOpencodeEvent,
      mail: { channels: OPENCODE_MAIL_CHANNELS, render: renderOpencodeMail, roleContext: opencodeRoleContext },
      wake: "bridge",
    },
    hooks: {
      "service.validate": validateOpenCode(ctx, client),
      "service.connect": service.connect,
      ...launchPlans({
        async stage(input, output) {
          const settled = await stageLaunch(launchPorts, input, output);
          if (!settled) await prepareLocal?.(input, output);
          return settled;
        },
        // Neither client takes a model on its command line: its session is
        // made on the chosen one first, on the server the terminal joins.
        async start(input, staged) {
          const { cwd, cliVersion, modelChoice } = input;
          if (generationOf(cliVersion, client) === 1) {
            throw new Error("OpenCode 1.x cannot start on a chosen model. Install OpenCode 2.6.4 or later, or start it on its own settings.");
          }
          const recipe = await service.prepare(input, staged);
          return opening.open(await prepareSession({ ...ctx, service: recipe }, cwd, modelChoice), cliVersion);
        },
        // Both ask the store first where the session lives, and refuse one
        // this pane's opencode would open as something else (opening.ts).
        // A fork copies the session INTO the pane's directory (fork.ts), or
        // refuses. Remote never gets here: `stage` settled it as a client.
        resume: (input) => opening.resume(input),
        async fork(input, output) {
          if (generationOf(input.cliVersion, client) === 1) return opening.fork(input);
          const recipe = await service.prepare(input, output, input.preparation?.handoff);
          const args = await opening.fork(input, recipe);
          output.env.push([OPENCODE_SESSION_ENV, args[1]]);
          return args;
        },
      }),
      "bare.plan": bareFloor(client),
      // 1.x runs on no shared server, so it has none to ask.
      "models.list": async (input) => {
        if (generationOf(input.cliVersion, client) === 1) return { models: [] };
        return listModels({ ...ctx, service: await service.forModels(input) }, input.cwd);
      },
    },
  });
}
