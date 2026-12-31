import "./styles.css";
import { kimiBinding } from "./binding";
import { readKimiConfig, type KimiConfigPorts } from "./config";
import { kimiForkPlan, type ForkPorts } from "./fork";
import { kimiHistory, type HistoryPorts } from "./history";
import { readKimiLimits, type LimitsPorts } from "./limits";
import { kimiPluginsDirectory } from "./home";
import { KIMI_LIBRARY_ENV, kimiMcpEnv, kimiMcpWait } from "./mcp";
import { createKimiModelTable } from "./models";
import { kimiModelList, type ModelListPorts } from "./modelList";
import { prepareSession, restorePair, type PreparePorts } from "./prepare";
import { kimiModel } from "./reportedModel";
import { kimiSkillsArgs } from "./skills";
import {
  launchPlans,
  yoloFloor,
  yoloSwitch,
  sha256Hex,
  type KeepDeckPlugin,
  type PluginAgents,
  type PluginNotify,
  type PluginResources,
  type PluginSessions,
  type PluginSettings,
  type SpawnPlanInput,
  type SpawnPlanOutput,
} from "@keepdeck/plugin-api";
import {
  COMPANION_DESCRIPTORS,
  COMPANION_MANIFEST_RESOURCE,
  parentDirectory,
  RETIRED_DESCRIPTORS,
} from "./companion";
import { createKimiCompanionFleet } from "./fleet";
import { icon } from "./icon";
import { kimiPresentation } from "./presentation";
import { createKimiCompanionManager, type KimiCompanionDescriptor } from "./manager";
import { createKimiServerManager } from "./serverManager";
import {
  createKimiSetupController,
  type SetupState,
} from "./setupController";
import { createSetupSection } from "./SetupSection";
import {
  attributeKimiEvent,
  KIMI_MAIL_CHANNELS,
  kimiProgram,
  kimiRoleContext,
  normalizeKimiStatus,
  renderKimiMail,
} from "./status";
import { kimiTail } from "./tail";
import {
  kimiAgentsDirectory,
  kimiUsageWatches,
  kimiWireNormalizer,
  normalizeKimiUsages,
} from "./usage";

let activeController: ReturnType<typeof createKimiSetupController> | null = null;

/** kimi's YOLO switch: `--auto`, its never-ask mode — what the deck's YOLO
 * promises on every agent. kimi's own `--yolo` is "ask when needed": it still
 * asks before a dangerous command, a sensitive path, the user's own ask rules,
 * and lets the model put questions (kimi 2.4.1, task-577). Deny rules bind
 * both, and since 2.4 a plan still asks for review. `--auto` exists since
 * kimi 0.5; every kimi this plugin drives is far newer. */
const YOLO_SWITCH = ["--auto"];

/** Everything a launch of kimi carries, whichever way the pane starts it —
 * fresh, resumed, or forked into a session it names.
 *
 * One place, because a carrier added to one plan and forgotten in another is
 * not a visible mistake: that pane would simply come up without it.
 *
 * `KIMI_CODE_TRUST_WORKSPACE=1`: since 2.2 kimi stops every directory it has
 * not seen on a blocking "Trust this folder?" before any session exists, and
 * a new worktree is always one it has not seen. Trusting the directory also
 * lets kimi start that project's own MCP servers (`.kimi-code/mcp.json`,
 * `.mcp.json`) — accepted: the panes run in the user's own projects. A
 * DEFAULT, so a user who set the variable themselves keeps their answer. */
async function stageLaunch(
  services: KimiConfigPorts,
  input: Pick<SpawnPlanInput, "mcp" | "skills" | "yolo">,
  output: Pick<SpawnPlanOutput, "args" | "env" | "envDefaults" | "yolo">,
): Promise<void> {
  const servers = kimiMcpEnv(input.mcp);
  output.env.push(...servers);
  output.args.push(...(await kimiSkillsArgs(input.skills, services.env)), ...yoloSwitch(input, output, YOLO_SWITCH));
  (output.envDefaults ??= []).push(["KIMI_CODE_TRUST_WORKSPACE", "1"]);
  if (servers.some(([name]) => name === KIMI_LIBRARY_ENV)) {
    output.envDefaults.push(...kimiMcpWait(await readKimiConfig(services)));
  }
}

/** What opens a session kimi has. */
const openSession = (sessionId: string) => ["--session", sessionId];

export function setupNotification(state: SetupState): {
  title: string;
  body: string;
  severity: "warning";
  tag: string;
} | null {
  if (state.kind === "not-configured") {
    return {
      title: "Setup required",
      body: "Configure Kimi Code in Settings to restore sessions after KeepDeck restarts and to use MCP servers.",
      severity: "warning",
      tag: "setup-required",
    };
  }
  if (state.kind === "needs-attention") {
    return {
      title: "Setup needs attention",
      body: "Open Kimi Code settings and configure the integration to restore sessions reliably.",
      severity: "warning",
      tag: "setup-required",
    };
  }
  return null;
}

/** What the plugin needs from the host — the parts of its context it uses. */
export type KimiPorts = HistoryPorts &
  ForkPorts &
  LimitsPorts &
  ModelListPorts &
  PreparePorts & {
    agents: PluginAgents;
    resources: PluginResources;
    settings: Pick<PluginSettings, "registerSection">;
    notify: PluginNotify;
    services: { sessions: PluginSessions };
  };

export async function registerKimi(ctx: KimiPorts): Promise<void> {
  const history = kimiHistory(ctx);
  // The windows of kimi's models, one table for this registration: read now,
  // and again with every limits read while a kimi pane is live.
  const models = createKimiModelTable();
  void readKimiConfig(ctx.services).then(models.refresh, () => undefined);
  ctx.agents.register({
    id: "kimi",
    label: "Kimi Code",
    icon,
    detect: { bin: "kimi" },
    presentation: kimiPresentation,
    // Tokens/context ride the tailed wire.jsonl; rate windows exist only
    // behind the usages endpoint (kimi's own /usage queries it too).
    usage: {
      normalize: kimiWireNormalizer(models),
      tail: { watches: kimiUsageWatches, siblings: kimiAgentsDirectory },
      limits: { read: () => readKimiLimits(ctx, models), normalize: normalizeKimiUsages },
    },
    model: kimiModel,
    status: {
      program: kimiProgram,
      normalize: normalizeKimiStatus,
      attribute: attributeKimiEvent,
      mail: { channels: KIMI_MAIL_CHANNELS, render: renderKimiMail, roleContext: kimiRoleContext },
      tail: kimiTail(history),
    },
    // kimi reports its `/new` as `startup`; this says it is the user's new
    // conversation rather than a second session (./binding.ts).
    binding: kimiBinding,
    history,
    hooks: {
      ...launchPlans({
        stage: (input, output) => stageLaunch(ctx.services, input, output),
        start: async ({ cwd, modelChoice }) => openSession(await prepareSession(ctx, cwd, modelChoice)),
        resume: (input) => openSession(input.sessionId),
        // The clone is all a fork leaves in kimi's store besides its index
        // line, which kimi skips once the clone is gone: a rollback, before
        // the fork starts or after, takes the clone.
        fork: async (input) => {
          const fork = await kimiForkPlan(ctx, input);
          if (fork.pair) {
            const warn = (what: string) =>
              ctx.log.warn(`kimi fork of ${input.sessionId} goes on with kimi's default: ${what}`);
            try {
              await restorePair(ctx, input.cwd, fork.sessionId, fork.pair, warn);
            } catch (error) {
              await ctx.services.fsWrite.remove(fork.clone).catch(() => {});
              throw error;
            }
          }
          return { args: openSession(fork.sessionId), discard: { ifNeverStarted: [fork.clone] } };
        },
      }),
      // A plan that threw still launches kimi: in YOLO, when it was asked.
      "bare.plan": yoloFloor(YOLO_SWITCH),
      "models.list": kimiModelList(ctx),
    },
  });

  // The RESOURCES ROOT, not one companion's folder: the fleet installs
  // several plugins that live side by side under it, and each knows its
  // own directory name. Resolved through the reporter's manifest because
  // `resources.path` answers about files, and every companion's root is
  // this one's parent.
  const companionManifest = await ctx.resources.path(
    COMPANION_MANIFEST_RESOURCE,
  );
  const companionDirectory = companionManifest
    ? parentDirectory(parentDirectory(companionManifest) ?? "")
    : null;
  const server = createKimiServerManager(ctx.services.sessions, globalThis.location.origin);
  // What "current" means for a companion's script files: the bytes this
  // build SHIPS (digested once per activation), against the managed copy
  // on disk. Digested eagerly here — a resource that cannot be read at
  // activation is a packaging bug, and failing now names it instead of
  // failing per inspect, later, with less context.
  // Digested once per activation. A resource this build does not carry
  // (a dev tree without the bundle) leaves that companion's map EMPTY —
  // the manager then has nothing to compare and no claim to make, which
  // is the same state that build's configure() has always been in: it
  // cannot install the file either. No throw: registration must survive
  // a bundle-less build, as it always has.
  const companions = [];
  for (const descriptor of COMPANION_DESCRIPTORS) {
    const digests = new Map<string, string>();
    try {
      for (const { file } of descriptor.scripts) {
        const path = await ctx.resources.path(
          `${descriptor.resourceDirectoryName}/${file}`,
        );
        const read = path
          ? await ctx.services.fs.readFile(path)
          : null;
        if (read?.text) digests.set(file, await sha256Hex(read.text));
      }
    } catch {
      // Partial is fine: every file that DID read is still verifiable.
    }
    companions.push({ descriptor, digests });
  }
  const managedCopy = async (id: string) =>
    `${await kimiPluginsDirectory(ctx.services.env)}/managed/${id}`;
  const managerOf = (descriptor: KimiCompanionDescriptor, digests: ReadonlyMap<string, string>) =>
    createKimiCompanionManager(server, descriptor, {
      list: async () => {
        try {
          const entries = await ctx.services.fs.readDir(await managedCopy(descriptor.id));
          return new Set(entries.map((entry) => entry.name));
        } catch {
          return null;
        }
      },
      read: async (file) => {
        const read = await ctx.services.fs.readFile(`${await managedCopy(descriptor.id)}/${file}`);
        if (read.text === null) {
          throw new Error(`kimi: installed ${file} is not text`);
        }
        return read.text;
      },
      shipped: async () => digests,
    });
  const fleet = createKimiCompanionFleet(
    companions.map(({ descriptor, digests }) => ({ descriptor, manager: managerOf(descriptor, digests) })),
    RETIRED_DESCRIPTORS.map((descriptor) => managerOf(descriptor, new Map())),
  );
  const controller = createKimiSetupController(
    fleet,
    companionDirectory,
    ctx.log,
  );
  activeController = controller;
  ctx.settings.registerSection({
    label: "Kimi Code",
    fields: [
      {
        kind: "custom",
        key: "setup",
        Component: createSetupSection(controller),
      },
    ],
  });

  // activate() runs only for enabled plugins. Inspect Kimi's real plugin
  // state on every KeepDeck launch so an external disable/remove is visible
  // immediately rather than trusting stale KeepDeck-owned metadata.
  void controller.check().then((state) => {
    if (activeController !== controller) return;
    const notification = setupNotification(state);
    if (notification) ctx.notify(notification);
  });
}

const plugin: KeepDeckPlugin = {
  activate: (ctx) => registerKimi(ctx),

  async deactivate() {
    const controller = activeController;
    activeController = null;
    await controller?.dispose();
  },
};

export default plugin;
