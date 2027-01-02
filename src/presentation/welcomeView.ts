/**
 * What the welcome screen says — the screen KeepDeck shows while it has no
 * project: the greeting, the steps, the agents this machine has, and
 * the folders agents have worked in, newest first.
 */
import { formatAge } from "./format";
import { baseName, homeRelative } from "../domain/deck";
import type { RecentFolder } from "../domain/recentFolder";
import type { AgentIcon } from "../domain/agents";

/** How many recent folders show before "Show all…". */
export const WELCOME_RECENT_FIRST = 5;

/** First-paint height of a folder row (two lines and their padding) —
 * the windowed list corrects it once the row is measured. */
export const WELCOME_ROW_ESTIMATE_PX = 52;

export const WELCOME_WORDS = {
  firstTitle: "Welcome to KeepDeck",
  backTitle: "Welcome back",
  pitch: "Run teams of coding agents on your projects — side by side, with a shared board of tasks.",
  open: "New project…",
  /** The New Project command's key, beside the way in it opens. */
  shortcut: "⌘N",
  agentsFound: "Agents found:",
  noAgents: "No coding agents found on this machine yet.",
  recentHeading: "Recent folders",
  recentCaption: "Select a name for your new project.",
  showAll: "Show all…",
} as const;

export const WELCOME_STEPS: readonly { title: string; text: string }[] = [
  { title: "Create a project", text: "give it a name." },
  { title: "Start a team", text: "choose where its agents work." },
  { title: "Hand out tasks", text: "on the project's board." },
];

export interface WelcomeFolderRow {
  key: string;
  /** The folder the new project is named after — what a click hands on. */
  dir: string;
  name: string;
  path: string;
  sessions: string;
  age: string;
}

export interface WelcomeView {
  /** The screen's classes: one column, or two with the folders beside. */
  className: string;
  title: string;
  pitch: string;
  open: string;
  shortcut: string;
  steps: readonly { title: string; text: string }[];
  /** Every agent KeepDeck knows, found on this machine or not. */
  agents: { label: string; items: { name: string; icon: AgentIcon | null; className: string }[] };
  recent: {
    heading: string;
    caption: string;
    rows: WelcomeFolderRow[];
    rowEstimate: number;
    /** The "Show all…" offer, while some are not shown. */
    more: string | null;
  } | null;
}

export function welcomeView(input: {
  folders: readonly RecentFolder[];
  /** The home folder: a path under it is shown under `~`. */
  home: string | null;
  showAll: boolean;
  agents: readonly { label: string; installed: boolean; icon?: AgentIcon }[];
  now: number;
}): WelcomeView {
  const { folders } = input;
  const shown = input.showAll ? folders : folders.slice(0, WELCOME_RECENT_FIRST);
  const anyFound = input.agents.some((agent) => agent.installed);
  return {
    className: folders.length > 0 ? "welcome welcome--with-recent" : "welcome",
    // Back to work there is to come back to: the same fact the list shows.
    title: folders.length > 0 ? WELCOME_WORDS.backTitle : WELCOME_WORDS.firstTitle,
    pitch: WELCOME_WORDS.pitch,
    open: WELCOME_WORDS.open,
    shortcut: WELCOME_WORDS.shortcut,
    steps: WELCOME_STEPS,
    agents: {
      label: anyFound ? WELCOME_WORDS.agentsFound : WELCOME_WORDS.noAgents,
      items: input.agents.map((agent) => ({
        name: agent.label,
        icon: agent.icon ?? null,
        className: agent.installed ? "kd-tag kd-tag--outline welcome__agent" : "kd-tag kd-tag--outline welcome__agent welcome__agent--missing",
      })),
    },
    recent:
      folders.length === 0
        ? null
        : {
            heading: WELCOME_WORDS.recentHeading,
            caption: WELCOME_WORDS.recentCaption,
            rows: shown.map((folder) => ({
              key: folder.root,
              dir: folder.root,
              name: baseName(folder.root) || folder.root,
              path: homeRelative(folder.root, input.home),
              sessions: folder.sessions === 1 ? "1 session" : `${folder.sessions} sessions`,
              age: formatAge(folder.lastAt, input.now),
            })),
            rowEstimate: WELCOME_ROW_ESTIMATE_PX,
            more: shown.length < folders.length ? WELCOME_WORDS.showAll : null,
          },
  };
}
