import type { ProjectRef as PluginProjectRef } from "@keepdeck/plugin-api";
import {
  findProject,
  paneDisplayTitle,
  type Project,
} from "../domain/deck";
import type { AgentInfo } from "../domain/agents";
import type { NotificationSource } from "../domain/notifications";
import {
  activityTransition,
  type PaneActivity,
} from "../domain/status";
import { activityBadge } from "../presentation/activityBadge";
import { startFailureText } from "../presentation/lifecycleWords";
import { unconnectedLaunchView } from "../presentation/unconnectedLaunchView";
import type { SpawnPlan } from "./spawnSpecs";
import { projectInstanceOf } from "../domain/projectInstance";
import { DEFAULT_SETTINGS } from "../domain/settings";
import type { AgentStatusTracker } from "./agentStatusTracker";
import { notify } from "./notificationCenter";
import { getSettings } from "./settingsManager";
import { getUpdateState, subscribeUpdates } from "./updateManager";

/**
 * The built-in notification producers — thin adapters that turn moments the
 * app already observes into [`notify`] calls. Pane-scoped ones are invoked
 * from the composition root (it holds the deck state that names projects
 * and panes); the update producer subscribes to `updateManager` at boot.
 */

function paneContext(
  projects: Project[],
  projectId: string,
  paneId: string,
  agents: AgentInfo[],
): {
  title: string;
  projectName: string;
  project: { id: string; instance: Project["instance"] };
  /** The pane's agent in the catalog — absent while it loads, or when its
   * plugin is gone. */
  agent: AgentInfo | undefined;
} | null {
  const project = findProject(projects, projectId);
  const index = project?.panes.findIndex((p) => p.id === paneId) ?? -1;
  if (!project || index === -1) return null;
  const pane = project.panes[index];
  return {
    title: paneDisplayTitle(pane, index, agents),
    projectName: project.name,
    project: { id: project.id, instance: project.instance },
    agent: agents.find((agent) => agent.id === pane.agentType),
  };
}

/** Preserve the exact project lifetime supplied by a plugin notification so
 * delayed delivery can never attach to a replacement that reused its id. */
export function pluginNotificationSource(
  pluginId: string,
  project?: PluginProjectRef,
  viewId?: string,
): Extract<NotificationSource, { type: "plugin" }> {
  return {
    type: "plugin",
    pluginId,
    ...(project !== undefined && {
      project: {
        id: project.id,
        instance: projectInstanceOf(project.instance),
      },
    }),
    ...(viewId !== undefined && { viewId }),
  };
}

/** An agent's process died abnormally (non-zero code, or killed). Clean exits
 * never come here — they're the user's own doing, on screen. */
export function notifyAgentCrashed(
  projects: Project[],
  projectId: string,
  paneId: string,
  code: number | null,
  agents: AgentInfo[],
): void {
  const ctx = paneContext(projects, projectId, paneId, agents);
  if (!ctx) return; // the pane closed before the exit event landed
  notify({
    title: `${ctx.title} crashed`,
    body:
      code === null
        ? `Terminated · ${ctx.projectName}`
        : `Exit code ${code} · ${ctx.projectName}`,
    severity: "error",
    source: { type: "pane", project: ctx.project, paneId },
    tag: `pane:${paneId}:crash`,
  });
}

/** The spawn itself failed — there never was a process. */
export function notifyAgentSpawnFailed(
  projects: Project[],
  projectId: string,
  paneId: string,
  message: string,
  agents: AgentInfo[],
): void {
  const ctx = paneContext(projects, projectId, paneId, agents);
  if (!ctx) return;
  notify({
    title: `${ctx.title} failed to start`,
    body: `${startFailureText(message)} · ${ctx.projectName}`,
    severity: "error",
    source: { type: "pane", project: ctx.project, paneId },
    tag: `pane:${paneId}:spawn`,
  });
}

/** The slice of the plan cache the launch notices read: when any pane's plan
 * changes, and a pane's current one. */
export interface PanePlansPort {
  subscribe(listener: () => void): () => void;
  peek(paneId: string): Pick<SpawnPlan, "unconnected"> | undefined;
}

/**
 * Announce a pane whose agent the deck cannot hear — launched without
 * KeepDeck's setup (task-572), or given no bridge to report through — once
 * per launch: the plan is the launch, so one plan is one
 * entry, and a restart that fails the same way replaces it (one tag per
 * pane) rather than stacking a second. The pane's own dot carries the state
 * for as long as it lasts; this is the moment it began.
 */
export function initUnconnectedLaunchNotifications(
  plans: PanePlansPort,
  read: () => { projects: Project[]; agents: AgentInfo[] },
): () => void {
  const announced = new WeakSet<object>();
  const sweep = () => {
    const { projects, agents } = read();
    for (const project of projects) {
      for (const pane of project.panes) {
        const plan = plans.peek(pane.id);
        if (!plan?.unconnected || announced.has(plan)) continue;
        announced.add(plan);
        const ctx = paneContext(projects, project.id, pane.id, agents);
        if (!ctx) continue;
        const view = unconnectedLaunchView(plan.unconnected);
        notify({
          title: `${ctx.title} — ${view.sentence}`,
          body: `${view.reason} · ${ctx.projectName}`,
          severity: "error",
          source: { type: "pane", project: ctx.project, paneId: pane.id },
          tag: `pane:${pane.id}:unconnected`,
        });
      }
    }
  };
  sweep();
  return plans.subscribe(sweep);
}

/** [`paneContext`] when only the pane id is known (the status tracker keys
 * by pane alone) — the deck is scanned for the owning project. */
function paneContextById(
  projects: Project[],
  paneId: string,
  agents: AgentInfo[],
) {
  for (const project of projects) {
    if (project.panes.some((p) => p.id === paneId)) {
      return paneContext(projects, project.id, paneId, agents);
    }
  }
  return null;
}

type ReadActivityContext = () => { projects: Project[]; agents: AgentInfo[] };

/**
 * Watch the activity tracker and announce the transitions worth leaving the
 * app for: the agent needs the user (approval or a question), finished a
 * turn, or died on an API error. Every announcement is its own dated entry
 * — no tag, nothing replaced, nothing withdrawn: a resolved wait is a past
 * fact, and facts stand. The banner side stays flap-proof independently:
 * the center's cooldown keys an untagged entry on its source (one pane =
 * one cooling unit), so a question machine-gunning the center cannot
 * machine-gun the OS. Suppression while the pane is on screen is the
 * center's own rule ([`bannerVerdict`]), not re-derived here — and WHICH
 * transitions speak at all is the domain's ([`activityTransition`]); this
 * module only words the message.
 *
 * `read` supplies the deck facts a message needs (names change and panes
 * close while this subscription lives) — the composition root binds it.
 */
export function initActivityNotifications(
  tracker: AgentStatusTracker,
  read: ReadActivityContext,
): () => void {
  return tracker.onActivityChange((paneId, before, after) => {
    // The service and the terminal can report the same approval in
    // either order. The first announces it. Returning to the main chat
    // can repeat the terminal prompt while the service still holds it.
    // A server can group a form under approvals while the terminal
    // calls it a question. An asynchronous question is independent.
    if (after.serviceApproval && !before.serviceApproval && !before.programPrompt) {
      announceActivity(read, paneId, before.activity, {
        state: "waiting", reason: "permission", since: Date.now(),
      });
    }
    if (!after.activity || before.activity === after.activity) return;
    if (after.programPrompt && after.serviceApproval) return;
    announceActivity(read, paneId, before.activity, after.activity);
  });
}

function announceActivity(
  read: ReadActivityContext,
  paneId: string,
  before: PaneActivity | undefined,
  activity: PaneActivity,
): void {
  const verdict = activityTransition(before, activity);
  if (verdict === "none") return;
  const { projects, agents } = read();
  const c = paneContextById(projects, paneId, agents);
  if (!c) return;
  const badge = activityBadge(activity, c.agent?.failureLabels);
  const source = {
    type: "pane",
    project: c.project,
    paneId,
  } as const;
  switch (activity.state) {
    case "waiting":
      notify({
        title: `${c.title} — ${badge.sentence}`,
        body: c.projectName,
        severity: "warning",
        source,
      });
      return;
    case "failed":
      // `sentence`, not a lowercased label: a CLI's own error identifier
      // must keep its casing ("failed: QuotaCliff", never "quotacliff").
      notify({
        title: `${c.title} — ${badge.sentence}`,
        body: activity.detail ? `${activity.detail} · ${c.projectName}` : c.projectName,
        severity: "error",
        source,
      });
      return;
    // Named, not `default`: a state the transition table lets through by
    // mistake must say nothing rather than call itself "finished".
    case "done":
      notify({
        title: `${c.title} finished`,
        body: c.projectName,
        source,
      });
  }
}

let notifiedUpdateVersion: string | null = null;

/**
 * Watch the update flow and announce each newly-found version once. The
 * 4-hourly re-check keeps landing on `available` for the same version —
 * remembering the announced one is what keeps this quiet; a dismissed update
 * is not re-announced until a NEWER version appears. The memory is
 * deliberately per-run: a still-pending update earns one fresh reminder per
 * launch. A version found while notifications are OFF is not recorded — a
 * later re-enable lets the next check announce it.
 */
export function initUpdateNotifications(): () => void {
  return subscribeUpdates(() => {
    const state = getUpdateState();
    if (state.phase !== "available" || state.version === null) return;
    if (state.version === notifiedUpdateVersion) return;
    const prefs = getSettings()?.notifications ?? DEFAULT_SETTINGS.notifications;
    if (!prefs.enabled) return;
    notifiedUpdateVersion = state.version;
    notify({
      title: `KeepDeck ${state.version} is available`,
      body: "Open Settings → Updates to download it.",
      source: { type: "app" },
      tag: "app:update",
    });
  });
}

/** Test hook: forget which update version was announced. */
export function resetUpdateNotifications(): void {
  notifiedUpdateVersion = null;
}
