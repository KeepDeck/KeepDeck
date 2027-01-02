// The whole page on the host: the app's own runtime (createAppRuntime), its
// one built-in the stub plugin, against the app itself in the host process.
// Modules are loaded afresh per deck, so each test's page is a page of its
// own — the registry, the settings and the session table included.
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Window as HappyWindow } from "happy-dom";
import { inject, vi } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import type { JournalEntry, RawArgs } from "../../domain/commands";
import { INVALID_PARAMS, toolNameOf } from "../../domain/mcp";
import type { Pane, Project } from "../../domain/deck";
import type { MemberAsker } from "../../domain/lifecycle";
import type { Notification } from "../../domain/notifications";
import type { Settings } from "../../domain/settings/types";
import type { ProjectRef } from "../../domain/projectInstance";
import type { Snapshot as Arrangement } from "../../ipc/generated/arrangement/Snapshot";
import type { TeamShape } from "../../ipc/generated/arrangement/TeamShape";
import type { Consent } from "../../ipc/generated/lifecycle/Consent";
import type { Intent } from "../../ipc/generated/lifecycle/Intent";
import type { Preview } from "../../ipc/generated/lifecycle/Preview";
import type { SessionId } from "../../ipc/generated/lifecycle/SessionId";
import type { Site } from "../../ipc/generated/lifecycle/Site";
import type { CssRect } from "../../ipc/generated/terminal/CssRect";
import type { Grid } from "../../ipc/generated/terminal/Grid";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import type { Press } from "../../ipc/generated/terminal/Press";
import type { StageArea } from "../../ipc/generated/terminal/StageArea";
import type { Size } from "../../ipc/generated/window/Size";
import type { WindowPhase } from "../../ipc/generated/window/WindowPhase";
import type { PaneLaunch, PaneSessionState, PaneSpawnSpec, PtyManager } from "../../app/ptyManager";
import type { AppRuntime } from "../../app/runtime";
import { shownFrame } from "../../app/stageGesture";
import { layoutOf, sends } from "../../presentation/terminal/surfaceLayout";
import { BRIDGE_ENV, type SpawnPlan } from "../../app/spawnSpecs/plans";
import { px, readStyles, ruleBody, styledDocument } from "../../styles/testSupport";
import { answersTo, callsOf, settledCalls, type Host } from "./host";
import { STUB_AGENT, STUB_PLUGIN_ID, stubPlugin, type StubAgentControl } from "./stubPlugin";
import { displayed } from "./terminals";
import { pageUsage, type PageUsage } from "./usage";

/** One process the page started for a pane, as it asked the host for it. */
export interface Launch {
  pane: string;
  args: string[];
  /** The folder it runs in. */
  cwd: string | null;
}

/** An agent to add: its role, and the team it joins — or, with none, the
 * site of the new team it is the first of — or the agent server it runs on,
 * for one that runs on another machine — in the deck's first project
 * unless another is named. */
type NewTree = Extract<Site, { kind: "new" }>;

/** Where a scenario puts a team. `root` is its project's first folder, and
 * a directory the project does not hold yet is added to it as a folder. A
 * new worktree that names no source is made from the project's only one. */
export type ScenarioSite = Exclude<Site, NewTree> | (Omit<NewTree, "source"> & Partial<Pick<NewTree, "source">>) | { kind: "root" };

export interface AgentAsk {
  agentType?: string;
  role: string;
  team?: string;
  /** Where a new team runs, for an agent that joins none. Absent: the
   * project's first folder. */
  site?: ScenarioSite;
  share?: true;
  endpoint?: string;
  project?: ProjectRef;
  /** It runs with its permission prompts off. */
  yolo?: boolean;
  /** Who asked for it. Absent: an agent — it lands quietly, and the view
   * stays as the scenario set it; a scenario of the person's door says
   * `user`. */
  asker?: MemberAsker;
}

/** One envelope a pane's reporter sends through the bridge: what it leaves
 * out is the plan's — the pane, its token — and, in the payload, the stub's
 * name and the sending process. */
export interface Envelope {
  type: string;
  paneId?: string;
  token?: string;
  payload?: Record<string, unknown>;
}

/** What a call came back with, as its caller reads it: the value it was
 * carried out with, or why it was not. */
export type Answer = { ok: true; value: unknown } | { ok: false; error: { message: string } };

/** The box, in CSS px, of the view the deck shows each pane's terminal in:
 * wide and tall enough that a scenario's lines are all on screen — 120 ×
 * 200 cells on the host's display. */
const VIEW = { width: 960, height: 3200 };

/** How many columns the deck's view holds on the host's display: its
 * width at 2×, over a cell 16 px wide, beside overlay scrollbars. */
const VIEW_COLS = (VIEW.width * 2) / 16;

/** A view's text with the rows a line wrapped onto joined back into it: a
 * row as wide as the view went on in the next. */
function unwrapped(text: string): string {
  const rows = text.split("\n");
  return rows.map((row, i) => (i < rows.length - 1 && Array.from(row).length !== VIEW_COLS ? `${row}\n` : row)).join("");
}

/** The app's chrome beside and over the stage, as its styles size it: the
 * left strip's width and the bar's height. */
const STRIP = px(ruleBody(readStyles("strip.css"), ".strip").width);
const BAR = px(ruleBody(readStyles("deck.css"), ".deck__bar").height);

/** The stage of a shell standing in `view`: the view less the strip beside
 * it and the bar over it — none of it where the view is smaller, as the
 * page's flex lays it. */
function stageIn(view: Size): StageArea {
  return { width: Math.max(0, view.width - STRIP), height: Math.max(0, view.height - BAR) };
}

/** The box of a tile's hole of `form` at the stage's `area`, as the page's
 * styles lay it: its share of each side of the area, plus its pixels. */
export function boxOf(form: HoleForm, area: StageArea): Size {
  return { width: form.widthOf * area.width + form.widthPx, height: form.heightOf * area.height + form.heightPx };
}

/** Size `page`'s viewport as `size` — happy-dom's own setter: the test's
 * environment, no API of the app's. The page hears it resized. */
function sizeViewport(page: Document, size: Size): void {
  const view = page.defaultView;
  if (!(view instanceof HappyWindow)) throw new Error("the harness's page is no happy-dom window");
  view.happyDOM.setViewport({ width: size.width, height: size.height });
}

/** What a stub agent told `sizes` names its terminal: `size <resized>
 * <rows> <cols>`. */
const SIZE_TITLE = /^size (\d+) (\d+) (\d+)$/;

/** A pane's program's own word on its terminal's size: its grid, and how
 * many times it heard it change since it started. */
export interface PtySaid {
  grid: Grid;
  resized: number;
}

/** Whether the page's channel heard, from `mark` on, that a person entered
 * something in `session`'s terminal. */
function enteredSince(host: Host, mark: number, session: SessionId): boolean {
  return host.tape.slice(mark).some(({ way, line }) => {
    if (way !== "← host" || !line.startsWith('{"channel"') || !line.includes('"entered"')) return false;
    const said: unknown = JSON.parse(line);
    const fact: unknown = isJsonRecord(said) ? said.message : null;
    return isJsonRecord(fact) && fact.kind === "entered" && fact.session === session;
  });
}

/** A key without its modifiers held. */
const plain = { shift: false, alt: false, ctrl: false, meta: false };

/** The keys a scenario presses, as a person's keyboard gives them to a
 * terminal: Enter, the arrows and pages that only move, and a letter. */
export const keys = {
  enter: { key: "Enter", ...plain },
  up: { key: "Up", ...plain },
  pageUp: { key: "PageUp", ...plain },
  /** Option+Left: a word back. */
  wordLeft: { key: "Left", ...plain, alt: true },
  /** The letter `letter`, lower case. */
  letter(letter: string): Press {
    return { key: "Char", code: "Letter", value: letter.toUpperCase().charCodeAt(0), char: letter, text: letter, ...plain };
  },
} satisfies Record<string, Press | ((letter: string) => Press)>;

/** A tools/call reply as its caller reads it. An argument the registry
 * refused is an answer; a caller the door or the page refused is not. */
function answerOf(reply: Record<string, unknown>, command: string): Answer {
  const { error, result } = reply;
  if (isJsonRecord(error)) {
    if (error.code !== INVALID_PARAMS) throw new Error(`${command} was refused: ${JSON.stringify(error)}`);
    return { ok: false, error: { message: String(error.message) } };
  }
  const content = isJsonRecord(result) && Array.isArray(result.content) ? result.content[0] : undefined;
  const text = isJsonRecord(content) ? content.text : undefined;
  if (!isJsonRecord(result) || typeof text !== "string") throw new Error(`${command} answered no text: ${JSON.stringify(reply)}`);
  return result.isError === true ? { ok: false, error: { message: text } } : { ok: true, value: JSON.parse(text) };
}

/** Who sends a report for a pane: its agent; its agent naming no process, as
 * a hook that could not tell its process does; a process the agent started
 * in its terminal; a hook, run by a shell the agent started detached and
 * naming the agent; a worker, in such a session too and naming itself, as a
 * daemon's worker does; or a reporter outside every pane's terminal, which
 * names no process — a hook outliving its agent. */
export type Reporter = "agent" | "unnamed" | "child" | "hook" | "worker" | "outside";

export interface Deck {
  runtime: AppRuntime;
  /** What the page has of the usage it was told of. */
  usage: PageUsage;
  /** What the stub agent's next plans do. */
  stub: StubAgentControl;
  /** The page's own state of the pane's process slot. */
  slot(paneId: string): PaneSessionState["kind"];
  /** The pane's phase as the page last heard the machine say it — what the
   * page reads to tell a suspend still under way from one that is over. */
  phase(paneId: string): string | null;
  /** Whether the machine, as the page last heard it, has no operation's
   * command still out to the page. */
  settled(): boolean;
  /** Whether the machine, as the page last heard it, holds the newest set
   * of facts the page made of its panes. */
  factsTaken(): boolean;
  /** Whether the machine has decided on the newest set of facts the page
   * made, and has no command still out to the page: both read from the one
   * snapshot the page last heard. What the machine starts for those facts
   * it commands in that same snapshot, so a pane it holds then stays down
   * until something else reaches it. That may still be on its way: what a
   * process, a folder's probe or a timer has yet to tell the page — wait
   * for the page to have it first; the deck's next move, as when its
   * journal's lines are on disk and leave it; and what the page told the
   * machine besides its facts, which `decidedAnew` waits for. */
  decided(): boolean;
  /** Move the deck — the first team's name, which no start reads — and wait
   * until the machine has decided on it. The page's answers to commands, its
   * facts and its saves reach the machine in the order the page made them,
   * so all of those it made by this call the machine has taken too, and what
   * it made of them is in the snapshot heard: even an answer that changed
   * nothing, which no snapshot would show. An intent and an exit reported
   * are not in that order: the facts may overtake one still unanswered, so
   * this covers only those answered before the call. */
  decidedAnew(): Promise<void>;
  /** Why the machine is not starting the pane now, as the page last heard
   * it: the first cause that holds — `running` for one that is up — or null
   * for a pane it does not know. */
  cause(paneId: string): string | null;
  /** Whether every operation the machine took from `mark` on the tape is
   * over, as the page last heard the machine say it: its work done and its
   * entry off the journal. One taken before the app's current launch counts
   * only if that launch restored it — over before, or never journaled, it
   * is not owed. Over says nothing of how it went. */
  over(mark: number): boolean;
  /** The operations the app's current launch restored from the journal, as
   * its boot answered — null until it has. */
  restored(): number[] | null;
  /** The first project's phase as the page last heard the machine say it. */
  projectPhase(): string | null;
  /** The window's phase as the harness last heard the window's machine say
   * it, on a subscription of its own — none before the first. */
  windowPhase(): WindowPhase | null;
  /** Type a line into the pane's terminal, as a person's text — dictation,
   * an input method — then Enter: its process reads it. No key a person
   * pressed. Nothing, for a pane with no live session. */
  type(paneId: string, line: string): Promise<void>;
  /** A key a person presses in the pane, given to its terminal: done once
   * the terminal has told the page what was entered. Nothing, for a pane
   * with no live session — the key goes nowhere. */
  press(paneId: string, press: Press): Promise<void>;
  /** What the pane's terminals show, each in the view the deck lays it out
   * in, oldest first: its lines, a line wrapped onto rows joined back. */
  output(paneId: string): string;
  /** The session the pane's program runs in, or ran in while its terminal
   * is kept. */
  session(paneId: string): SessionId | null;
  /** What the program of the pane's session last said of its terminal's
   * size — its stub agent told `sizes` — or null before it said any. */
  ptySize(paneId: string): PtySaid | null;
  /** Send one report for the pane through the bridge, and wait for the
   * bridge's answer — and, when the bridge took it, for the page to have
   * heard it. The answer's HTTP status. */
  report(paneId: string, envelope: Envelope, from?: Reporter): Promise<number>;
  /** Every process the page started for the pane, in order. */
  launches(paneId: string): Launch[];
  /** Whether the page still holds a launch plan for the pane. */
  holdsPlan(paneId: string): boolean;
  /** The launch plan the page holds for the pane, if it holds one — its
   * secrets with it. */
  plan(paneId: string): SpawnPlan | undefined;
  /** The deck's first project, as the page holds it now. */
  project(): Project;
  /** A pane of any project, as the page holds it now. */
  pane(paneId: string): Pane;
  /** The deck's first project, made at the test's work folder, its
   * worktrees in the test's own, if there is none yet. */
  projectUp(): Promise<ProjectRef>;
  /** Another project, made at `cwd` — the deck opens it as it lands. */
  anotherProject(name: string, cwd: string): Promise<ProjectRef>;
  /** A stub agent asked for — accepted, not yet up. */
  addAgent(ask: AgentAsk): Promise<string>;
  /** A team with nobody on it, made at `site` in the first project, or
   * in the one named. */
  teamUp(name: string, site: ScenarioSite, project?: ProjectRef, options?: { share: true }): Promise<string>;
  /** The intents the page asked of the machine, in order, as they went. */
  intents(): Intent[];
  /** Wait for the pane to be up, its process live and its conversation
   * bound, and for the machine to be `settled`; its conversation. */
  upAndBound(paneId: string): Promise<string>;
  /** Wait until the machine offers Restart for the current live conversation. */
  restartReady(paneId: string): Promise<void>;
  /** Wait until the machine sees a restored pane parked and ask it to
   * resume. The scenario observes how the attempt ends. */
  resumeParked(paneId: string): Promise<void>;
  /** A project at the test's work folder with one stub agent in it, up
   * and bound to its conversation. */
  agentUp(): Promise<{ project: ProjectRef; paneId: string; session: string }>;
  /** Another stub agent on `teamId`, up and bound. */
  memberUp(teamId: string, role: string): Promise<string>;
  /** What the machine previews of `intent`, as a dialog asks for it. */
  preview(intent: Intent): Promise<Preview>;
  /** The consent a close's dialog would send: what the machine's preview
   * says it ends — and, when the person ticks them, the folders it offers
   * to delete. */
  consentFor(intent: Intent, deleting?: boolean): Promise<Consent>;
  /** Close the agent as a person does who agreed to what the close stops,
   * deleting nothing — accepted — and wait until its pane leaves the deck. */
  closeAgent(paneId: string): Promise<void>;
  /** Make the test's work folder a git repository with one commit. */
  gitRepo(): void;
  /** Change settings as the settings page does. */
  updateSettings(patch: Partial<Settings>): void;
  /** What the bell lists, the newest first. */
  notices(): readonly Notification[];
  /** Wait until the page has told the machine that the deck as it stands
   * now is on disk. */
  deckSaved(): Promise<void>;
  /** Wait until the machine has handled the page's word that the deck as it
   * stands now is on disk, and published what it made of it. `deckSaved`
   * ends when the page says so, and the app answers that call once the word
   * is in the machine's mailbox: neither shows it handled. The machine takes
   * its mail in order and answers a request only after it has published, so
   * its answer to one sent behind the word does. */
  saveHandled(): Promise<void>;
  /** Wait until the arrangement's machine has read its shapes' file and
   * taken everything the page fed it, from its deck's members on, as of
   * the call — the page's own gate, opened by the machine's snapshot — and
   * the machine's snapshot the page heard last, on its own channel. */
  arrangement(): Promise<Arrangement>;
  /** A session registry of the page's own kind, built afresh over the app's
   * sessions machine — for a test of the registry itself, apart from the
   * deck's panes. */
  sessionRegistry(): PtyManager;
  /** A launch the machine leases now: one process the stub plugin runs in
   * the first project, held by no pane and in no folder of ours. */
  leaseLaunch(): Promise<PaneLaunch>;
  /** The stub program as a plain process, in no folder, its output the
   * page's: it says `stub: ready` at start — or nothing, `silent` — then
   * what its typed cues ask. */
  stubProcess(silent?: boolean): PaneSpawnSpec;
  /** A command as the agent in `paneId` calls it: a tools/call line through
   * the deck's MCP socket, from the stub agent running there and greeted
   * with its pane's secret — judged by the socket door, run by the page's
   * projection over its own registry. A refused caller fails the test. */
  ask(paneId: string, id: string, args: RawArgs): Promise<Answer>;
  /** The tools the agent in `paneId` is offered: a tools/list line through
   * the same socket, by the same door, the names as the deck answers them. */
  tools(paneId: string): Promise<string[]>;
  /** What that registry ran, oldest first, with who asked for each. */
  journal(): readonly JournalEntry[];
  dispose(): void;
}

/** Whether the page has heard the machine of the app's current launch open
 * its barrier: a lifecycle snapshot that says so, on the pipe the page reads
 * it from. */
function heardOpen(host: Host): boolean {
  return host.tape.slice(host.launchedAt()).some(({ way, line }) => way === "← host" && line.includes('"open":true'));
}

/** The machine's last snapshot the page heard in the app's current launch,
 * from the lifecycle channel. */
function lastSnapshot(host: Host): object | null {
  for (let at = host.tape.length - 1; at >= host.launchedAt(); at -= 1) {
    const { way, line } = host.tape[at];
    if (way !== "← host" || !line.includes('"kind":"snapshot"')) continue;
    const said: unknown = JSON.parse(line);
    const message = typeof said === "object" && said !== null ? Reflect.get(said, "message") : null;
    const versioned = typeof message === "object" && message !== null ? Reflect.get(message, "versioned") : null;
    const snapshot = typeof versioned === "object" && versioned !== null ? Reflect.get(versioned, "snapshot") : null;
    if (typeof snapshot === "object" && snapshot !== null) return snapshot;
  }
  return null;
}

/** Whether `snapshot` has no command out to the page. */
function noneOut(snapshot: object | null): boolean {
  const commands: unknown = snapshot ? Reflect.get(snapshot, "commands") : null;
  return Array.isArray(commands) && commands.length === 0;
}

/** How `snapshot` says the panes are brought up: the number of the facts it
 * decided on, and each pane's start. */
function startsIn(snapshot: object | null): { seq: unknown; panes: unknown } {
  const starts: unknown = snapshot ? Reflect.get(snapshot, "starts") : null;
  return isJsonRecord(starts) ? { seq: starts.seq, panes: starts.panes } : { seq: null, panes: null };
}

/** The operation an answer of the machine's says it took, if it took one. */
function opTaken(reply: unknown): number[] {
  const answer = typeof reply === "object" && reply !== null && Reflect.get(reply, "kind") === "answered" ? Reflect.get(reply, "answer") : null;
  const op = typeof answer === "object" && answer !== null && Reflect.get(answer, "kind") === "accepted" ? Reflect.get(answer, "op") : null;
  return typeof op === "number" ? [op] : [];
}

/** The operations the app's current launch restored from the journal, as
 * its boot answered — null until it has. */
function restoredBy(host: Host): number[] | null {
  for (const reply of answersTo(host, "lifecycle_boot_handshake", host.launchedAt())) {
    const answer = typeof reply === "object" && reply !== null && Reflect.get(reply, "kind") === "answered" ? Reflect.get(reply, "answer") : null;
    const finishing = typeof answer === "object" && answer !== null && Reflect.get(answer, "kind") === "booted" ? Reflect.get(answer, "finishing") : null;
    if (Array.isArray(finishing)) return finishing.filter((op): op is number => typeof op === "number");
  }
  return null;
}

/** The operations the machine took from `mark` on the tape, by the numbers
 * the app's current launch knows them by: one taken in an earlier launch
 * only if this one restored it from the journal, under the number it had —
 * null while the launch has not said what it restored. */
function takenSince(host: Host, mark: number): number[] | null {
  const taken = (from: number) => answersTo(host, "lifecycle_intent", from).flatMap(opTaken);
  const launched = host.launchedAt();
  if (mark >= launched) return taken(mark);
  const restored = restoredBy(host);
  if (restored === null) return null;
  const now = taken(launched);
  const since = taken(mark);
  const before = since.slice(0, since.length - now.length);
  return [...before.filter((op) => restored.includes(op)), ...now];
}

/** Whether `value` reads as a team's shape, as the arrangement's snapshot
 * says it. */
function isTeamShape(value: unknown): value is TeamShape {
  if (!isJsonRecord(value)) return false;
  const places: unknown = value.places;
  const offers: unknown = value.offers;
  return (
    typeof value.team === "string" &&
    typeof value.custom === "boolean" &&
    Array.isArray(places) &&
    places.every((place: unknown) => typeof place === "string") &&
    (value.lead === null || typeof value.lead === "string") &&
    isJsonRecord(offers) &&
    [offers.even, offers.leadOthers, offers.undo].every(isJsonRecord) &&
    (value.undo === null || isJsonRecord(value.undo))
  );
}

/** Whether `value` reads as the arrangement's snapshot. */
function isArrangement(value: unknown): value is Arrangement {
  if (!isJsonRecord(value)) return false;
  const teams: unknown = value.teams;
  return typeof value.seen === "number" && typeof value.read === "boolean" && Array.isArray(teams) && teams.every(isTeamShape);
}

/** The arrangement's last snapshot the page started at `from` on the tape
 * heard on its own channels — those it subscribed with from there: a page
 * before it, gone, is still told on its own — or null before any. */
function lastArrangement(host: Host, from: number): Arrangement | null {
  const channels = callsOf(host, "arrangement_subscribe", from).flatMap((args) => {
    const channel = isJsonRecord(args) ? args.onSnapshot : null;
    return typeof channel === "string" ? [Number(channel.replace("__CHANNEL__:", ""))] : [];
  });
  for (let at = host.tape.length - 1; at >= from; at -= 1) {
    const { way, line } = host.tape[at];
    if (way !== "← host" || !line.startsWith('{"channel"')) continue;
    const said: unknown = JSON.parse(line);
    if (!isJsonRecord(said) || typeof said.channel !== "number" || !channels.includes(said.channel)) continue;
    if (isArrangement(said.message)) return said.message;
  }
  return null;
}

/** The highest deck revision the page told the machine is on disk in the
 * app's current launch, from what it sent on the pipe; -1 for none. */
function savedRevision(host: Host): number {
  return highestRevision(callsOf(host, "lifecycle_deck_saved", host.launchedAt()));
}

/** The highest of those the app has answered: each is in the machine's
 * mailbox. */
function queuedSave(host: Host): number {
  return highestRevision(settledCalls(host, "lifecycle_deck_saved", host.launchedAt()).flatMap((call) => ("ok" in call ? [call.args] : [])));
}

/** The highest `revision` among the arguments of calls, -1 for none. */
function highestRevision(calls: unknown[]): number {
  const revisions = calls.map((args) => (typeof args === "object" && args !== null ? Reflect.get(args, "revision") : null));
  return Math.max(-1, ...revisions.filter((revision): revision is number => typeof revision === "number"));
}

/** An intent as the page sent it: an object with its kind — the wire's own
 * type, read back off the tape. */
function isIntent(value: unknown): value is Intent {
  return typeof value === "object" && value !== null && typeof Reflect.get(value, "kind") === "string";
}

/** A process the page asked the host for: its launch, and the bridge its
 * plan armed, as its env holds it. */
interface Opened extends Launch {
  armed: string | null;
}

/** The bridge's answer to the post `cue` named, by what the stub printed —
 * null while it is not in. */
function answerTo(said: string, cue: string): number | null {
  const answered = new RegExp(`stub: posted \\S+ (\\d{3}) ${cue}\\b`).exec(said);
  return answered ? Number(answered[1]) : null;
}

function openedOf(line: string): Opened | null {
  const said: unknown = JSON.parse(line);
  if (typeof said !== "object" || said === null || Reflect.get(said, "cmd") !== "pty_open") return null;
  const args: unknown = Reflect.get(said, "args");
  if (typeof args !== "object" || args === null) return null;
  const owner: unknown = Reflect.get(args, "owner");
  const spec: unknown = Reflect.get(args, "spec");
  const pane = typeof owner === "object" && owner !== null ? Reflect.get(owner, "pane") : null;
  const argv = typeof spec === "object" && spec !== null ? Reflect.get(spec, "args") : null;
  const cwd = typeof spec === "object" && spec !== null ? Reflect.get(spec, "cwd") : null;
  const env: unknown = typeof spec === "object" && spec !== null ? Reflect.get(spec, "env") : null;
  if (typeof pane !== "string" || !Array.isArray(argv)) return null;
  return {
    pane,
    args: argv.map(String),
    cwd: typeof cwd === "string" ? cwd : null,
    armed: bridgeIn(env),
  };
}

/** The bridge an environment carries, as a plan arms it. */
function bridgeIn(env: unknown): string | null {
  const armed: unknown = Array.isArray(env) ? env.find((pair) => Array.isArray(pair) && pair[0] === BRIDGE_ENV) : undefined;
  return Array.isArray(armed) && typeof armed[1] === "string" ? armed[1] : null;
}

/** The deck as the app saved it in `host`'s home, or "" before it has. */
export function deckOnDisk(host: Host): string {
  const file = join(host.home, "deck.json");
  return existsSync(file) ? readFileSync(file, "utf8") : "";
}

/** While the app is down, rewrite what the deck on disk says of one pane —
 * what the next launch boots from. */
function rewritePaneOnDisk(host: Host, said: string, now: string): void {
  const saved = deckOnDisk(host);
  if (!saved.includes(said)) throw new Error(`deck.json does not say ${said}`);
  writeFileSync(join(host.home, "deck.json"), saved.split(said).join(now));
}

/** While the app is down, the pane's agent loses its plugin: the deck names
 * an agent nothing provides. */
export function retireOnDisk(host: Host, paneId: string): void {
  rewritePaneOnDisk(host, `"id":"${paneId}","agentType":"${STUB_AGENT}"`, `"id":"${paneId}","agentType":"retired-cli"`);
}

/** While the app is down, the deck records a conversation for the pane that
 * no process of it bound. */
export function bindOnDisk(host: Host, paneId: string, sessionId: string): void {
  rewritePaneOnDisk(host, `"id":"${paneId}",`, `"id":"${paneId}","session":{"id":"${sessionId}","boundAt":"2026-01-01T00:00:00.000Z"},`);
}

/** Start a deck, set it up, wait until the deck on disk says `saved` of
 * what the setup made, then quit the app and launch it again on the same
 * home — `meanwhile` run while it is down: what the next launch boots from.
 * What the setup made. */
export async function quitAfter<T>(
  host: Host,
  setUp: (deck: Deck) => Promise<T>,
  saved: (onDisk: string, made: T) => boolean,
  meanwhile?: (made: T) => void,
): Promise<T> {
  const deck = await startDeck(host);
  let made: T;
  try {
    made = await setUp(deck);
    const kept = made;
    await host.until("the deck is on disk as it was set up", () => saved(deckOnDisk(host), kept), 15_000);
  } finally {
    deck.dispose();
  }
  const kept = made;
  await host.relaunch("quit", meanwhile && (() => meanwhile(kept)));
  return made;
}

/** How the deck lays out its panes' terminals: `"rects"`, each in a view of
 * its own as large as `VIEW`, every pane with a terminal shown; or
 * `"tiles"`, as the page does — each pane on a tile of the project on
 * screen in its tile's hole, of the form the frame gives it, at the stage's
 * area as measured, and no other shown. Under `"tiles"`, `output` joins no
 * row a line wrapped onto: its views are as wide as their tiles. */
export type Lay = "rects" | "tiles";

/** How a deck starts: by default it is up once its shell stands in the settled
 * window's view, the stage measured in it, the machine has opened, its plugins
 * are active and the task boards on or off; a test of the page before the
 * machine or its plugins asks for it at once. The stage the page measures is
 * the one the window's view holds, unless `stage` says another. A test that
 * needs to start before the first measurement sets `measured: false`
 * and measures the stage itself through the runtime's measure. Its
 * panes' terminals are laid out in rects, unless `lay` says otherwise. */
export interface DeckStart {
  plugins?: import("../../plugins/host/host").PluginInstall[];
  /** A scenario holding the settled window event can ask for a start first. */
  waitForWindow?: boolean;
  waitForOpen?: boolean;
  waitForPlugins?: boolean;
  stage?: StageArea;
  measured?: boolean;
  lay?: Lay;
}

/** The MCP calls the deck's agents were cued to make: each one's JSON-RPC
 * id, and the file its answer is written to — counted across the app's
 * launches, so no call's answer is another's. */
let mcpCalls = 0;

/** Start the page's runtime on `host`, and wait for its shell to stand in the
 * settled window's view, the stage measured in it, the machine to open, the
 * stub plugin to be active and the task boards to be on or off — its stub
 * agent told `told` from the first plan on and its panes' terminals laid
 * out as `lay` says. */
export async function startDeck(
  host: Host,
  told: Partial<StubAgentControl> = {},
  { plugins = [], waitForWindow = true, waitForOpen = true, waitForPlugins = true, stage, measured = true, lay = "rects" }: DeckStart = {},
): Promise<Deck> {
  vi.resetModules();
  const { createAppRuntime } = await import("../../app/runtime");
  const { createCommandRegistry } = await import("../../app/commands/registry");
  const sessions = await import("../../app/ptyManager");
  const { askLease, locationFor, previewIntent, sendIntent } = await import("../../ipc/lifecycle");
  const { openSession } = await import("../../ipc/session");
  const { inputTerminal, layoutTerminals } = await import("../../ipc/terminal");
  const { windowSubscribe } = await import("../../ipc/window");
  const { pluginLaunch } = await import("../../app/plugins/pluginSessions");
  const { peekPaneSpawnSpec } = await import("../../app/spawnSpecs");
  const settings = await import("../../app/settingsManager");
  const { getNotifications } = await import("../../app/notificationCenter");
  const stub: StubAgentControl = {
    plans: [],
    rejectResumes: 0,
    rejectForks: false,
    resumePlanFails: null,
    deaf: false,
    unbound: false,
    startsWaiting: false,
    sizes: false,
    resumes: true,
    storeDir: join(host.home, "stub-store"),
    sessions: null,
    commands: null,
    spawnPlanFails: null,
    programGone: false,
    voiceless: false,
    turnStartWord: "turn-start",
    keepsStore: true,
    tailed: true,
    limitsRead: null,
    sweep: null,
    lookups: 0,
    lookupHeld: null,
    lookupMisses: false,
    covers: true,
    statusWatchesCalls: false,
    callsTailed: false,
    proves: false,
    yolo: false,
    history: false,
    dockView: false,
    liveRegistry: "files",
    liveDir: join(host.home, "stub-live"),
    ...told,
  };
  const registry = createCommandRegistry();
  // As the app boots (appBoot): what reads roles is made once the first
  // catalog is in.
  const { bootRuntime } = await import("../../app/appBoot");
  const runtime = await bootRuntime(page => createAppRuntime(page, undefined, registry, () => Promise.resolve([stubPlugin(stub), ...plugins])));
  const { usageLedger } = await import("../../app/usageFeed");
  // What the display shows from here on is this page life's.
  const shownFrom = host.tape.length;
  // The app's styles in a document of their own: the host's page loads none
  // of them. It is shown in the window's view, as a window shows its web
  // view: the harness hears the window's machine itself, on a subscription
  // of its own, and sizes the viewport as the view each phase says; the
  // window's phase on the page hears the same machine, lays the shell by
  // the phase and the viewport and says whether the shell stands in that
  // view. The stage is measured as the page's surface measures it in each
  // frame. The area comes from the window's view unless the scenario
  // supplies one. The phase tells us which settled window it belongs to.
  const page = styledDocument();
  /** The window's phase as the harness last heard it. */
  let windowPhase: WindowPhase | null = null;
  let hearing = true;
  const measureStage = () => {
    const view = windowPhase?.view ?? null;
    if (view === null || !measured) return;
    runtime.stageMeasure.set({ area: stage ?? stageIn(view), n: runtime.windowPhase.inView() });
  };
  await windowSubscribe((phase) => {
    if (!hearing) return;
    windowPhase = phase;
    if (phase.view === null) return;
    sizeViewport(page, phase.view);
    measureStage();
  });
  // Measure again when the page lays the shell for a new window phase.
  const stopMeasuring = [
    () => {
      hearing = false;
    },
    runtime.windowPhase.subscribe(measureStage),
  ];
  // As the app starts: the runtime hears the window's phase, claims the
  // window's terminals, and feeds the arrangement the stage's chrome off the
  // page it starts on.
  runtime.start(page);

  /** The view each session of the deck's panes is shown in, from the
   * moment it is seen; the views of each pane, oldest first. */
  const viewOf = new Map<SessionId, number>();
  const viewsOfPane = new Map<string, number[]>();
  /** The view `session`, `paneId`'s, is shown in. */
  const viewFor = (paneId: string, session: SessionId): number => {
    let view = viewOf.get(session);
    if (view === undefined) {
      view = viewOf.size + 1;
      viewOf.set(session, view);
      viewsOfPane.set(paneId, [...(viewsOfPane.get(paneId) ?? []), view]);
    }
    return view;
  };
  /** The session the pane's program runs in, or ran in while its terminal
   * is kept. */
  const sessionOf = (paneId: string): SessionId | null => {
    const state = sessions.paneSessionState(paneId);
    return state.kind === "live" || state.kind === "exited" ? state.session : null;
  };
  /** One view laid out: the terminal it shows, its hole's box, and its
   * hole's form when it is a tile's. */
  interface Laid {
    view: number;
    session: SessionId;
    rect: CssRect;
    form: HoleForm | null;
  }
  /** Every terminal of the deck's panes, each in a view of its own as large
   * as `VIEW`, one under another — as the page's holes would show them, by
   * their boxes. */
  const inRects = (): Laid[] =>
    runtime.deckStore
      .getSnapshot()
      .projects.flatMap((project) => project.panes)
      .flatMap(({ id }) => {
        const session = sessionOf(id);
        return session === null ? [] : [{ view: viewFor(id, session), session, form: null }];
      })
      .map((shown, i) => ({ ...shown, rect: { x: 0, y: i * VIEW.height, ...VIEW } }));
  /** The terminal of each pane on a tile of the project on screen, in its
   * tile's hole as the frame its stage shows gives it (`shownFrame`: the
   * press's picture while a divider's gesture is pinned there) — its form,
   * its box at the stage's `area` — one under another; none without an
   * area measured. */
  const onTiles = (area: StageArea | null): Laid[] => {
    const deck = runtime.deckStore.getSnapshot();
    const project = deck.projects.find((candidate) => candidate.id === deck.activeId);
    const shown = project && area ? shownFrame(runtime.stageFrames, runtime.stageGesture, project, deck.viewByProject[project.id]) : null;
    if (shown === null || area === null) return [];
    return shown.frame.tiles
      .flatMap(({ pane, hole }) => {
        const session = sessionOf(pane);
        return session === null ? [] : [{ view: viewFor(pane, session), session, form: hole }];
      })
      .map((laid, i) => ({ ...laid, rect: { x: 0, y: i * area.height, ...boxOf(laid.form, area) } }));
  };
  /** The key of the layout sent last; none until a pane has a terminal: a
   * scenario that lays out terminals of its own is not laid over. */
  let sent: string | null = null;
  let epoch = 0;
  /** Lay out the deck's panes' terminals as `lay` says — under `"tiles"`
   * with the stage's area as measured — held while a divider's gesture
   * holds them, whenever that changes: the display shows what each prints.
   * The page's surface makes and sends the layout: each view's hole as
   * this measures it — shown, off any stage, taking input — and nothing
   * over them. */
  const layOut = () => {
    const area = lay === "tiles" ? (runtime.stageMeasure.current()?.area ?? null) : null;
    const views = lay === "tiles" ? onTiles(area) : inRects();
    if (sent === null && views.length === 0) return;
    const layout = layoutOf(
      views.map(({ view, session, form, rect }) => ({ view, session, form, input: true, rect, visibility: "visible", staged: false, docked: false })),
      { blur: 0, cut: null },
      { box: area === null ? null : { x: 0, y: 0, ...area }, held: runtime.stageGesture.held() },
      [],
    );
    if (!sends(layout, sent)) return;
    sent = layout.key;
    epoch += 1;
    void layoutTerminals(
      { epoch, shown: layout.shown, ghost: null, blur: layout.blur, gone: [...layout.gone], held: layout.held, stage: layout.stage },
      layout.terminals,
    );
  };
  /** The last title each session's program gave its terminal, as the
   * window's terminals told the page. */
  const titles = new Map<SessionId, string>();
  const stopHearingTitles = runtime.terminals.subscribe((fact) => {
    if (fact.kind === "title") titles.set(fact.session, fact.title);
  });
  const stopLayingOut = [
    stopHearingTitles,
    ...stopMeasuring,
    sessions.subscribeSessions(layOut),
    runtime.deckStore.subscribe(layOut),
    runtime.stageFrames.subscribe(layOut),
    runtime.stageGesture.subscribe(layOut),
    runtime.stageMeasure.subscribe(layOut),
  ];
  /** The last text each view was shown, read off the tape as it grows. */
  const shows = new Map<number, string>();
  let shownTo = shownFrom;
  const shownIn = (view: number): string => {
    for (const call of displayed(host, shownTo)) if (call.display === "show") shows.set(call.view, call.text);
    shownTo = host.tape.length;
    return unwrapped(shows.get(view) ?? "");
  };
  /** A line typed into the pane's terminal as a person's text, Enter after. */
  async function type(paneId: string, line: string): Promise<void> {
    const session = sessions.livePaneSession(paneId);
    if (session !== null) await inputTerminal(session, { kind: "text", text: line, submit: true, by: "person" });
  }
  // The page's own word: the window it heard is settled, the shell stands in
  // that window's view, and the stage is measured there — if the harness
  // measures it.
  if (waitForWindow) {
    await host.until(
      "the shell stands in the settled window's view, the stage measured in it",
      () => {
        const phase = windowPhase;
        return phase?.settled === true && runtime.windowPhase.inView() === phase.n && (!measured || runtime.stageMeasure.current()?.n === phase.n);
      },
      15_000,
    );
  }
  if (waitForOpen) await host.until("the machine opened its barrier", () => heardOpen(host), 15_000);
  // A page is up once its plugins are: a plan asked before the stub's
  // activation finds no agent to build it.
  if (waitForPlugins) {
    await host.until("the stub plugin is active", () => runtime.plugins.pluginRegistries.agents.list().some(({ entry }) => entry.id === STUB_AGENT), 15_000);
    // The board's commands stand while the deck's socket does.
    await host.until("the board's commands are offered", () => registry.has("task.create"), 15_000);
    // A scenario may ask the boards past the page, which waits for them.
    await host.until("the boards are open", () => runtime.tasks.feed.on(), 15_000);
  }

  /** The stub agents run outside the deck, ended with it. */
  const outside: ChildProcess[] = [];
  const project = (): Project => {
    const project = runtime.deckStore.getSnapshot().projects[0];
    if (!project) throw new Error("no project on the deck");
    return project;
  };
  const pane = (paneId: string): Pane => {
    const found = runtime.deckStore
      .getSnapshot()
      .projects.flatMap((project) => project.panes)
      .find((candidate) => candidate.id === paneId);
    if (!found) throw new Error(`no pane ${paneId} on the deck`);
    return found;
  };
  const opened = (paneId: string): Opened[] =>
    host.tape.flatMap(({ way, line }) => {
      const open = way === "page →" ? openedOf(line) : null;
      return open && open.pane === paneId ? [open] : [];
    });
  const launches = (paneId: string): Launch[] => opened(paneId).map(({ pane, args, cwd }) => ({ pane, args, cwd }));
  const output = (paneId: string): string => (viewsOfPane.get(paneId) ?? []).map(shownIn).join("\n");
  /** Cue a stub in the pane's terminal — its agent, the process the agent
   * started, or a hook or worker the agent starts detached — to send the
   * envelope; the bridge's answer. */
  async function postInTerminal(paneId: string, envelope: Envelope, from: Exclude<Reporter, "outside">, cue: string): Promise<number> {
    const named = { worker: "self", unnamed: "" }[from as string];
    const sent = named === undefined ? envelope : { ...envelope, payload: { ...envelope.payload, reporter: named } };
    const said = JSON.stringify({ ...sent, cue });
    const line = { agent: `post ${said}`, unnamed: `post ${said}`, child: `child post ${said}`, hook: `hook ${said}`, worker: `hook ${said}` }[from];
    await type(paneId, line);
    let answer: number | null = null;
    await host.until(`${paneId}'s report ${cue} is answered`, () => (answer = answerTo(output(paneId), cue)) !== null);
    return answer ?? 0;
  }
  /** A stub run outside every pane's terminal, armed with the pane's
   * bridge, sends the envelope naming no process — its reporter blank, as
   * a shell hook that could not tell its process fills it; the bridge's
   * answer. The bridge is the one its last process was opened with — or,
   * while that open has not gone out, the one its plan armed. */
  async function postOutside(paneId: string, envelope: Envelope, cue: string): Promise<number> {
    const armed = opened(paneId).pop()?.armed ?? bridgeIn(peekPaneSpawnSpec(paneId)?.env);
    if (!armed) throw new Error(`no bridge armed for ${paneId}`);
    const reporter = spawn(process.execPath, [inject("stubAgent"), "--child"], { env: { ...process.env, [BRIDGE_ENV]: armed }, stdio: ["pipe", "pipe", "ignore"] });
    outside.push(reporter);
    let said = "";
    reporter.stdout.on("data", (chunk) => (said += String(chunk)));
    reporter.stdin.write(`post ${JSON.stringify({ ...envelope, payload: { reporter: "", ...envelope.payload }, cue })}\n`);
    let answer: number | null = null;
    await host.until(`the outside report ${cue} for ${paneId} is answered`, () => (answer = answerTo(said, cue)) !== null);
    reporter.kill();
    return answer ?? 0;
  }
  /** Reports sent so far, each named by its own cue. */
  let reports = 0;
  async function report(paneId: string, envelope: Envelope, from: Reporter = "agent"): Promise<number> {
    const mark = host.tape.length;
    const cue = `r${++reports}`;
    const answer = from === "outside" ? await postOutside(paneId, envelope, cue) : await postInTerminal(paneId, envelope, from, cue);
    // The bridge emits what it takes before it answers; the page hears it
    // on the pipe. This report's own event: its lane (the bridge names each
    // `a.b` envelope's event `deck://a/b`), its pane, and every plain field
    // it said — not another event about the pane, such as one its agent
    // sent of its own accord.
    if (answer === 204) {
      const lane = `{"event":"deck://${envelope.type.replace(".", "/")}"`;
      const about = `"paneId":"${envelope.paneId ?? paneId}"`;
      const said = Object.entries(envelope.payload ?? {})
        .filter(([, value]) => typeof value !== "object" || value === null)
        .map(([key, value]) => `"${key}":${JSON.stringify(value)}`);
      await host.until(`the page heard ${envelope.type} for ${paneId}`, () =>
        host.tape.slice(mark).some(({ way, line }) => way === "← host" && line.startsWith(lane) && line.includes(about) && said.every((field) => line.includes(field))));
    }
    return answer;
  }
  /** The pane is up, its process live, its conversation bound, and the machine
   * done with making it: until the deck that has it is on disk, the machine
   * holds the pane and refuses what is asked of it as busy. */
  async function upAndBound(paneId: string): Promise<string> {
    await host.until(
      `${paneId} is up and bound, nothing of it owed`,
      () => sessions.paneSessionState(paneId).kind === "live" && pane(paneId).session !== undefined && noneOut(lastSnapshot(host)),
      15_000,
    );
    return pane(paneId).session?.id ?? "";
  }
  /** A project made, on the deck and with nothing of it owed: until the
   * deck that has it is on disk, what is asked of it is refused as busy. */
  async function makeProject(name: string, cwd: string, worktreeBaseDir: string | null): Promise<ProjectRef> {
    const made = await runtime.orchestrator.createProject({ name, folders: [cwd], worktreeBaseDir });
    const id = made.kind === "accepted" ? made.minted.project : null;
    if (!id) throw new Error(`no project: ${JSON.stringify(made)}`);
    const onDeck = () => runtime.deckStore.getSnapshot().projects.find((project) => project.id === id);
    await host.until(`${name} is on the deck, nothing of it owed`, () => onDeck() !== undefined && noneOut(lastSnapshot(host)), 15_000);
    const project = onDeck();
    if (!project) throw new Error(`${name} left the deck`);
    return { id, instance: project.instance };
  }
  async function projectUp(): Promise<ProjectRef> {
    if (runtime.deckStore.getSnapshot().projects.length === 0) return makeProject("ws", host.work, host.trees);
    const activeProject = project();
    return { id: activeProject.id, instance: activeProject.instance };
  }
  /** What a person agrees to for `intent`: what it stops, and — only when
   * they let it delete — its folders and tickets. */
  async function consentFor(intent: Intent, deleting = false): Promise<Consent> {
    const preview = await previewIntent(intent);
    return { stops: preview.stops, folders: deleting ? preview.folders : [], tickets: deleting ? preview.creations : [] };
  }
  /** The number of the newest set of facts the page made of its panes. */
  const newestFacts = (): number => runtime.orchestrator.startFacts.current().seq;
  function startCause(paneId: string): string | null {
    const { panes } = startsIn(lastSnapshot(host));
    const start = isJsonRecord(panes) ? panes[paneId] : null;
    return isJsonRecord(start) && typeof start.cause === "string" ? start.cause : null;
  }
  /** Read from one snapshot: two could each say half of it. */
  function decided(): boolean {
    const snapshot = lastSnapshot(host);
    return noneOut(snapshot) && startsIn(snapshot).seq === newestFacts();
  }
  /** One MCP request from the stub agent in `paneId`, through the deck's
   * socket greeted with its pane's secret, and the reply to it — written to
   * a file of the test's, whatever its length. */
  async function mcpAsk(paneId: string, method: string, params: Record<string, unknown>, what: string): Promise<Record<string, unknown>> {
    await host.until("the MCP socket is up", () => runtime.mcp.status().socket !== null, 15_000);
    const call = ++mcpCalls;
    const answer = join(host.work, `mcp-${call}.json`);
    const line = JSON.stringify({ jsonrpc: "2.0", id: call, method, params });
    const failed = () => /stub: mcp failed: (.*)/.exec(output(paneId))?.[1];
    await type(paneId, `mcp ${runtime.mcp.status().socket ?? ""} ${answer} ${line}`);
    await host.until(`${paneId}'s ${what} is answered`, () => existsSync(answer) || failed() !== undefined, 15_000);
    const why = failed();
    if (why !== undefined) throw new Error(`an MCP call failed: ${why}`);
    const reply: unknown = JSON.parse(readFileSync(answer, "utf8"));
    if (!isJsonRecord(reply) || reply.id !== call) throw new Error(`${what} answered another call: ${JSON.stringify(reply)}`);
    return reply;
  }
  /** The place as the machine takes it: the folder is named, as the form
   * names the one a person picked. */
  async function placement(ref: ProjectRef, site: ScenarioSite, share?: true): Promise<Site> {
    const row = () => {
      const project = runtime.deckStore.getSnapshot().projects.find(({ id, instance }) => id === ref.id && instance === ref.instance);
      if (!project) throw new Error("the project is gone before its team is asked for");
      return project;
    };
    if (site.kind === "checked") return site;
    if (site.kind === "new") {
      if (share) throw new Error("a new worktree has nobody to share with");
      const { place, base } = site;
      if (site.source) return { kind: "new", place, base, source: site.source };
      const { folders } = row();
      if (folders.length !== 1) throw new Error("name the folder the new worktree is made from");
      const { source } = await locationFor(ref.id, place, folders[0].id);
      if (!source) throw new Error("the folder has no repository to make a worktree from");
      return { kind: "new", place, base, source };
    }
    const path = site.kind === "root" ? row().folders[0].path : site.cwd;
    const held = () => row().folders.find((folder) => folder.path === path);
    if (!held()) {
      const added = await runtime.orchestrator.addFolder(ref, path);
      if (added.kind !== "accepted") throw new Error(`no folder: ${JSON.stringify(added)}`);
      await host.until(`${path} is a folder of the project`, () => held() !== undefined && noneOut(lastSnapshot(host)), 15_000);
    }
    const folder = held();
    if (!folder) throw new Error(`${path} left the project`);
    if (!share) return { kind: "existing", cwd: folder.path };
    const project = row();
    const shown = await runtime.previewTeamTarget(project, folder.id, { kind: "main" });
    if (shown.kind !== "ready") throw new Error(`cannot share: ${JSON.stringify(shown)}`);
    return { kind: "checked" as const, checked: shown.checked, users: shown.users, share };
  }
  async function addAgent({ agentType = STUB_AGENT, endpoint, project: into, yolo, role, team, site, share, asker = "agent" }: AgentAsk): Promise<string> {
    const draft = { agentType, ...(endpoint !== undefined && { location: { kind: "remote" as const, endpoint } }), yolo };
    const ref = into ?? (await projectUp());
    // As the app does it: onto the team named, or as a new team's first
    // agent, where `team.create` puts one.
    const added =
      team !== undefined
        ? await runtime.orchestrator.createPane({ project: ref, pane: draft, team, role, asker })
        : await runtime.orchestrator.createTeam({ project: ref, name: "", site: await placement(ref, site ?? { kind: "root" }, share), member: { pane: draft, role, asker } });
    if (added.kind !== "accepted") throw new Error(`no agent: ${JSON.stringify(added)}`);
    const paneId = added.minted.panes[0];
    if (!paneId) throw new Error("the machine minted no pane");
    return paneId;
  }

  return {
    runtime,
    usage: pageUsage(host, runtime, usageLedger),
    stub,
    slot: (paneId) => sessions.paneSessionState(paneId).kind,
    phase(paneId) {
      const panes = lastSnapshot(host);
      const phases = panes ? Reflect.get(panes, "panes") : null;
      const phase = typeof phases === "object" && phases !== null ? Reflect.get(phases, paneId) : null;
      return typeof phase === "string" ? phase : null;
    },
    settled: () => noneOut(lastSnapshot(host)),
    factsTaken: () => startsIn(lastSnapshot(host)).seq === newestFacts(),
    decided,
    async decidedAnew() {
      const project = runtime.deckStore.getSnapshot().projects.find((candidate) => candidate.teams?.length);
      const team = project?.teams?.[0];
      if (!project || !team) throw new Error("no team on the deck to rename");
      const before = newestFacts();
      runtime.deckStore.dispatch({ type: "renameTeam", projectId: project.id, teamId: team.id, name: `${team.name} again` });
      if (newestFacts() === before) throw new Error(`renaming ${team.id} made no new facts`);
      await host.until("the machine decided on the deck moved", decided, 15_000);
    },
    cause: startCause,
    over(mark) {
      const snapshot = lastSnapshot(host);
      const operations = snapshot ? Reflect.get(snapshot, "operations") : null;
      const below = typeof operations === "object" && operations !== null ? Reflect.get(operations, "begunBelow") : null;
      const open = typeof operations === "object" && operations !== null ? Reflect.get(operations, "open") : null;
      const taken = takenSince(host, mark);
      if (typeof below !== "number" || !Array.isArray(open) || taken === null) return false;
      return taken.every((op) => op < below && !open.includes(op));
    },
    restored: () => restoredBy(host),
    projectPhase() {
      const snapshot = lastSnapshot(host);
      const phases = snapshot ? Reflect.get(snapshot, "projects") : null;
      const phase = typeof phases === "object" && phases !== null ? Reflect.get(phases, project().id) : null;
      return typeof phase === "string" ? phase : null;
    },
    windowPhase: () => windowPhase,
    type,
    holdsPlan: (paneId) => peekPaneSpawnSpec(paneId) !== undefined,
    plan: (paneId) => peekPaneSpawnSpec(paneId),
    async press(paneId, press) {
      const session = sessions.livePaneSession(paneId);
      if (session === null) return;
      const mark = host.tape.length;
      const took = await inputTerminal(session, { kind: "key", view: viewOf.get(session) ?? 0, press });
      if (took === "taken") await host.until(`${paneId}'s key was entered`, () => enteredSince(host, mark, session));
    },
    output,
    session: sessionOf,
    ptySize(paneId) {
      const session = sessionOf(paneId);
      const said = session === null ? null : SIZE_TITLE.exec(titles.get(session) ?? "");
      return said ? { grid: { cols: Number(said[3]), rows: Number(said[2]) }, resized: Number(said[1]) } : null;
    },
    report,
    launches,
    project,
    pane,
    projectUp,
    anotherProject: (name, cwd) => makeProject(name, cwd, null),
    addAgent,
    async teamUp(name, site, into, options) {
      const project = into ?? (await projectUp());
      const made = await runtime.orchestrator.createTeam({ project, name, site: await placement(project, site, options?.share) });
      if (made.kind !== "accepted" || !made.minted.team) throw new Error(`no team: ${JSON.stringify(made)}`);
      const team = made.minted.team;
      const teams = () => runtime.deckStore.getSnapshot().projects.flatMap((project) => project.teams ?? []);
      await host.until(`${team} is on the deck`, () => teams().some((candidate) => candidate.id === team));
      return team;
    },
    intents: () =>
      callsOf(host, "lifecycle_intent").flatMap((args: unknown) => {
        const intent: unknown = typeof args === "object" && args !== null ? Reflect.get(args, "intent") : null;
        return isIntent(intent) ? [intent] : [];
      }),
    upAndBound,
    async restartReady(paneId) {
      await host.until(`Restart is offered for ${paneId}`, () => {
        const target = runtime.orchestrator.getView().paneActions[paneId]?.restart;
        return target?.slot.kind === "live" && target.conversation?.session === pane(paneId).session?.id;
      }, 15_000);
    },
    async resumeParked(paneId) {
      // Parked can arrive while a recovered worktree still holds the pane.
      await host.until(`${paneId} accepts Resume`, () =>
        decided() && startCause(paneId) === "parked" && runtime.orchestrator.getView().paneActions[paneId]?.canWake === true, 15_000);
      const project = runtime.deckStore.getSnapshot().projects.find((candidate) => candidate.panes.some((p) => p.id === paneId));
      if (!project) throw new Error(`no pane ${paneId} on the deck`);
      const result = await runtime.orchestrator.resume(project.id, paneId);
      if (result.kind !== "resuming") throw new Error(`cannot resume ${paneId}: ${JSON.stringify(result)}`);
    },
    async agentUp() {
      const project = await projectUp();
      const paneId = await addAgent({ role: "lead" });
      return { project, paneId, session: await upAndBound(paneId) };
    },
    async memberUp(teamId, role) {
      const paneId = await addAgent({ role, team: teamId });
      await upAndBound(paneId);
      return paneId;
    },
    preview: (intent) => previewIntent(intent),
    consentFor,
    async closeAgent(paneId) {
      const holds = (project: Project) => project.panes.some((candidate) => candidate.id === paneId);
      const project = runtime.deckStore.getSnapshot().projects.find(holds);
      if (!project) throw new Error(`no pane ${paneId} on the deck`);
      const consent = await consentFor({ kind: "closeAgent", project: project.id, pane: paneId, consent: { stops: [], folders: [], tickets: [] } });
      const closed = await runtime.orchestrator.close({ kind: "agent", project: { id: project.id, instance: project.instance }, paneId, consent });
      if (closed.kind !== "accepted") throw new Error(`${paneId} was not closed: ${JSON.stringify(closed)}`);
      await host.until(`${paneId} has left the deck`, () => !runtime.deckStore.getSnapshot().projects.some(holds), 15_000);
    },
    sessionRegistry: () => sessions.createPtyManager(openSession),
    async leaseLaunch() {
      // Asked as the app asks for a plugin's own process, through its port.
      const ask = pluginLaunch(STUB_PLUGIN_ID, project().id, null);
      const reply = await askLease(ask);
      if (reply.kind !== "answered" || reply.answer.kind !== "leased") throw new Error(`no launch lease: ${JSON.stringify(reply)}`);
      return { permit: reply.answer.permit, owner: ask.owner };
    },
    stubProcess: (silent = false) => ({
      command: process.execPath,
      // A child of an agent says nothing of its own and takes its cues as typed.
      args: [inject("stubAgent"), silent ? "--child" : "--unbound"],
      // A plugin's process runs in no folder of ours: its lease names none.
      cwd: null,
      cols: 80,
      rows: 24,
      // Its output comes to the page: the views attached hear it.
      mode: "bytes",
    }),
    updateSettings: (patch) => settings.updateSettings(patch),
    notices: getNotifications,
    async deckSaved() {
      const revision = runtime.deckStore.revision();
      await host.until(`the deck at revision ${revision} is saved`, () => savedRevision(host) >= revision, 15_000);
    },
    async saveHandled() {
      const revision = runtime.deckStore.revision();
      await host.until(`the save at revision ${revision} is in the machine's mailbox`, () => queuedSave(host) >= revision, 15_000);
      // A project nobody has: refused before anything is looked at, so the
      // machine answers and its state stays as the save left it.
      const reply = await sendIntent({ kind: "archive", project: "ws-nobody-has" });
      if (reply.kind !== "answered" || reply.answer.kind !== "refused" || reply.answer.refusal.kind !== "notFound") {
        throw new Error(`the machine did not refuse a project nobody has: ${JSON.stringify(reply)}`);
      }
    },
    async arrangement() {
      let taken = false;
      void runtime.arrangementFeed.taken().then(() => (taken = true));
      await host.until("the arrangement's machine read its shapes and took what the page fed it", () => taken, 15_000);
      const heard = lastArrangement(host, shownFrom);
      if (heard === null) throw new Error("the page heard no snapshot of the arrangement");
      return heard;
    },
    async ask(paneId, id, args) {
      return answerOf(await mcpAsk(paneId, "tools/call", { name: toolNameOf(id), arguments: args }, id), id);
    },
    async tools(paneId) {
      const reply = await mcpAsk(paneId, "tools/list", {}, "tools/list");
      const tools = isJsonRecord(reply.result) && Array.isArray(reply.result.tools) ? reply.result.tools : null;
      if (tools === null) throw new Error(`tools/list answered no tools: ${JSON.stringify(reply)}`);
      return tools.map((tool: unknown) => (isJsonRecord(tool) && typeof tool.name === "string" ? tool.name : ""));
    },
    journal: () => registry.journal(),
    gitRepo() {
      const git = (...args: string[]) => execFileSync("git", args, { cwd: host.work, stdio: "pipe" });
      git("init", "-q", "-b", "main");
      git("-c", "user.name=kd", "-c", "user.email=kd@localhost", "commit", "-q", "--allow-empty", "-m", "init");
    },
    dispose() {
      for (const child of outside.splice(0)) child.kill("SIGKILL");
      for (const stop of stopLayingOut) stop();
      runtime.dispose();
      // A command the app refused for its arguments is the page and the app
      // disagreeing on the wire — whatever the scenario went on to check.
      const refused = host.tape.filter(({ way, line }) => way === "← host" && line.includes('"error":"invalid args'));
      if (refused.length > 0) throw new Error(`the app refused the page's arguments:\n${refused.map(({ line }) => line).join("\n")}`);
    },
  };
}
