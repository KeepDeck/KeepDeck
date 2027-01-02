import type {
  CommandArgs,
  PluginContext,
  SpeechCapture,
  SpeechLevel,
  SpeechTranscript,
} from "@keepdeck/plugin-api";
import { SPAWN_HINT } from "./commandList";
import { bestMatch, isName, saysNameAlone } from "./fuzzy";
import { commandVocabulary, normalize, parseCommand, type Intent } from "./grammar";
import { createVoiceAlerts } from "./alerts";
import { activeModel, readModelPick } from "./modelChoice";
import { MIC_KEY, readMicPick, startOptionsFor, type MicPick } from "./microphone";
import {
  HOLD_PROBLEMS,
  holdProblems,
  problemOfError,
  START_PROBLEMS,
  type VoiceProblem,
} from "./problems";
import {
  didNotCatchLine,
  problemLine,
  problemWords,
  tooShortLine,
  type ProblemWords,
} from "./problemWords";
import type { VoiceModelInfo } from "./modelCatalog";
import { errorMessage, isJsonRecord } from "@keepdeck/plugin-api";

/**
 * The voice controller — one push-to-talk state machine shared by the hotkey
 * handler, the mic button, the dock tab, and the overlay pill. Everything an
 * utterance becomes flows through here: capture → transcript → (command
 * grammar → deck command | dictation → pane.write) → a history entry per
 * step, so the tab reads as a log of what was heard and what was done.
 *
 * The log runs NEWEST-FIRST: what was just said sits at the top, where it is
 * read and copied from, instead of scrolling away downwards. `at` still
 * carries the real timestamp, so chronology is never inferred from position.
 */
export type VoiceMode = "command" | "dictation";
export type VoicePhase = "idle" | "listening" | "transcribing";

export interface HistoryEntry {
  at: number;
  tone: "heard" | "done" | "error" | "info";
  text: string;
}

export interface VoiceSnapshot {
  phase: VoicePhase;
  mode: VoiceMode | null;
  /** Coarse mic RMS while listening, for the meter. */
  level: number;
  /** The device the current (or last) capture recorded from. */
  device: string | null;
  /** The latest meter reading of this capture, and when it arrived (ms). */
  reading: SpeechLevel | null;
  readingAt: number;
  /** What the last finished hold measured — the mic block's evidence. */
  lastHold: SpeechTranscript | null;
  /** The microphone the user picked; null = the system default. */
  micPick: MicPick | null;
  history: readonly HistoryEntry[];
}


const HISTORY_CAP = 100;

interface ProjectRow {
  id: string;
  name: string;
  active: boolean;
  folders: { path: string }[];
  panes: { id: string; title: string }[];
}

function isProjectRow(value: unknown): value is ProjectRow {
  return (
    isJsonRecord(value) &&
    typeof value.id === "string" &&
    typeof value.name === "string" &&
    typeof value.active === "boolean" &&
    Array.isArray(value.folders) &&
    value.folders.every((folder) => isJsonRecord(folder) && typeof folder.path === "string") &&
    Array.isArray(value.panes) &&
    value.panes.every((pane) => isJsonRecord(pane) && typeof pane.id === "string" && typeof pane.title === "string")
  );
}

/** What a folder is called aloud: the last part of its path. */
function folderName(path: string): string {
  return path.split("/").filter(Boolean).pop() ?? path;
}

/** The project's folders called exactly what was heard. Never a near match:
 * the folder decides where the agent works. */
function foldersCalled(project: ProjectRow, spoken: string): ProjectRow["folders"] {
  const heard = normalize(spoken).normalize("NFC");
  return project.folders.filter((f) => normalize(folderName(f.path)).normalize("NFC") === heard);
}

interface PaneTarget {
  projectId: string;
  paneId: string;
}

export interface VoiceController {
  snapshot(): VoiceSnapshot;
  subscribe(cb: () => void): () => void;
  start(mode: VoiceMode): Promise<void>;
  stop(): Promise<void>;
  cancel(): Promise<void>;
  /** Empty the heard/done log. */
  clearHistory(): void;
  /** Record from this microphone from now on (null: the system default) —
   * kept in the plugin's settings, so it survives restarts. */
  chooseMicrophone(pick: MicPick | null): Promise<void>;
  /** Cancel what is in flight and drop the controller's subscriptions — it
   * is not used again. */
  dispose(): Promise<void>;
}

export function createVoiceController(
  ctx: PluginContext,
  now: () => number = Date.now,
  currentModels: () => Promise<readonly VoiceModelInfo[]> = async () => [],
): VoiceController {
  let phase: VoicePhase = "idle";
  let mode: VoiceMode | null = null;
  let level = 0;
  let device: string | null = null;
  let reading: SpeechLevel | null = null;
  let readingAt = 0;
  let lastHold: SpeechTranscript | null = null;
  let micPick: MicPick | null = null;
  let capture: SpeechCapture | null = null;
  let starting: Promise<SpeechCapture> | null = null;
  // Starts whose capture someone has already undertaken to cancel. Whoever
  // marks a start first — the start itself or `cancel()` — owns its single
  // cancel; the other sees the mark and leaves it alone.
  const cancelledStarts = new WeakSet<Promise<SpeechCapture>>();
  function claimCancel(pending: Promise<SpeechCapture>): boolean {
    if (cancelledStarts.has(pending)) return false;
    cancelledStarts.add(pending);
    return true;
  }
  let transcribingCapture: SpeechCapture | null = null;
  let operationVersion = 0;
  let history: HistoryEntry[] = [];
  const listeners = new Set<() => void>();
  // The snapshot is rebuilt only on change — useSyncExternalStore needs a
  // stable reference between notifications.
  const build = (): VoiceSnapshot => ({
    phase,
    mode,
    level,
    device,
    reading,
    readingAt,
    lastHold,
    micPick,
    history,
  });
  let snap: VoiceSnapshot = build();
  const alerts = createVoiceAlerts(ctx.notify);
  // The microphone pick (declared with the state above) is kept current
  // from the settings, so a press opens the device at once instead of
  // reading settings first.
  const takePick = (values: Record<string, unknown>) => {
    micPick = readMicPick(values);
    notify();
  };
  // The first read answers late; a change that arrived meanwhile is newer
  // and must not be overwritten by it.
  let changed = false;
  void ctx.settings
    .read()
    .then((values) => {
      if (!changed) takePick(values);
    })
    .catch(() => {});
  const settingsFeed = ctx.settings.onChange((values) => {
    changed = true;
    takePick(values);
  });

  function notify(): void {
    snap = build();
    for (const cb of [...listeners]) cb();
  }

  function push(tone: HistoryEntry["tone"], text: string): void {
    // Newest first (see the module note) — so the cap keeps the HEAD and the
    // oldest entries fall off the tail.
    history = [{ at: now(), tone, text }, ...history].slice(0, HISTORY_CAP);
  }

  /** One step's problems: announced (once) and written to the history. */
  function report(
    scope: readonly VoiceProblem[],
    problems: readonly VoiceProblem[],
    facts: Parameters<typeof problemWords>[1] = {},
  ): void {
    const present = new Map<VoiceProblem, ProblemWords>(
      problems.map((p) => [p, problemWords(p, facts)]),
    );
    alerts.update(scope, present);
    for (const words of present.values()) {
      push(words.severity === "error" ? "error" : "info", problemLine(words));
    }
  }

  /** What a finished hold amounts to, beyond its text. */
  function reportHold(t: SpeechTranscript): void {
    lastHold = t;
    report(HOLD_PROBLEMS, holdProblems(t), { device: t.device, seconds: t.seconds });
  }

  /** A failed speech call: the history line, and the alert when it is one
   * the user can act on. */
  function reportFailure(e: unknown): void {
    push("error", errorMessage(e));
    const problem = problemOfError(e);
    if (!problem) return;
    const message = e instanceof Error ? e.message : undefined;
    alerts.update([problem], new Map([[problem, problemWords(problem, { message })]]));
  }

  async function projects(): Promise<ProjectRow[]> {
    const result = await ctx.commands.execute("project.list", {});
    if (!result.ok) throw new Error(result.error.message);
    const rows = result.value;
    if (!Array.isArray(rows) || !rows.every(isProjectRow)) {
      throw new Error("project.list answered in a shape voice does not read");
    }
    return rows;
  }

  /** Ask the application owner for the pane the person has selected. Throws
   * in the host's words when there is none. */
  async function selectedTarget(): Promise<PaneTarget> {
    const result = await ctx.commands.execute("pane.target", {});
    if (!result.ok) throw new Error(result.error.message);
    const value = result.value;
    if (!isJsonRecord(value) || typeof value.projectId !== "string" || typeof value.paneId !== "string") {
      throw new Error("pane.target answered in a shape voice does not read");
    }
    return { projectId: value.projectId, paneId: value.paneId };
  }

  /** Vocabulary bias for whisper: the names it should spell correctly plus
   * the command words of every grammar pack (read from the packs, never
   * copied). */
  function buildPrompt(rows: ProjectRow[]): string {
    const names = rows.flatMap((w) => [
      w.name,
      ...w.folders.map((f) => folderName(f.path)),
      ...w.panes.map((p) => p.title),
    ]);
    return [...new Set([...names, ...commandVocabulary()])].join(", ");
  }

  async function execute(id: string, args: CommandArgs): Promise<void> {
    const result = await ctx.commands.execute(id, args);
    if (result.ok) {
      push("done", describeDone(id, args));
    } else {
      push("error", result.error.message);
    }
  }

  /** Spoken references to "the newest one" — resolved positionally, not by
   * name ("close the latest agent", «закрой последнего агента»). */
  const LATEST_REF =
    /^(?:the )?(?:latest|last|newest)(?: open(?:ed)?)?(?: agent| one)?$|^послед(?:ний|него)(?: открыт(?:ый|ого))?(?: агент(?:а)?)?$/;

  /** A pane by spoken reference: positional ("latest") or fuzzy by title —
   * refusing, never guessing, on unknowns. */
  function resolvePane(
    active: ProjectRow,
    spoken: string,
  ): { id: string } | null {
    if (LATEST_REF.test(normalize(spoken))) {
      return active.panes[active.panes.length - 1] ?? null;
    }
    const title = bestMatch(active.panes.map((p) => p.title), spoken);
    return active.panes.find((p) => p.title === title) ?? null;
  }

  /** Turn a parsed intent into a deck command, resolving spoken names
   * against the live deck — refusing, never guessing, on unknowns. */
  /** `stillWanted` is re-asked after every await: a hold cancelled (Escape)
   * while the deck is being read must not go on to run its command. */
  async function runIntent(intent: Intent, stillWanted: () => boolean): Promise<void> {
    const rows = await projects();
    if (!stillWanted()) return;
    const projectNames = rows.map((w) => w.name);
    const resolveProject = (spoken: string): ProjectRow | null => {
      const name = bestMatch(projectNames, spoken);
      return rows.find((w) => w.name === name) ?? null;
    };
    const activeProject = () => rows.find((w) => w.active) ?? null;
    // "project" may be the noun before a name or the first word of one. An
    // exact name decides, with the word first; failing that, a name the whole
    // phrase says or begins keeps the word.
    const nameSaid = (name: string, withNoun?: string): string => {
      if (!withNoun) return name;
      if (projectNames.some((known) => isName(known, withNoun))) return withNoun;
      if (projectNames.some((known) => isName(known, name))) return name;
      const ofName = (known: string) =>
        saysNameAlone(known, withNoun) || normalize(known).startsWith(`${withNoun} `);
      return projectNames.some(ofName) ? withNoun : name;
    };

    switch (intent.kind) {
      case "switch": {
        const said = nameSaid(intent.project, intent.withNoun);
        const project = resolveProject(said);
        if (!project) return push("error", `no project sounds like "${said}"`);
        return execute("project.switch", { project: project.id });
      }
      case "spawn": {
        if (!intent.role || !intent.agentType || !intent.folder) return push("error", SPAWN_HINT);
        const said = intent.project && nameSaid(intent.project, intent.withNoun);
        const named = said ? resolveProject(said) : activeProject();
        // The grammar reads task words it does not know as part of the
        // project's name, and any folder named among them as the folder: a
        // name with words trailing it starts nothing. Checked after the match,
        // so a name two projects answer to stays refused.
        const project = named && said && !saysNameAlone(named.name, said) ? null : named;
        if (!project)
          return push(
            "error",
            said ? `no project sounds like "${said}"` : "no active project",
          );
        const [folder, ...namesakes] = foldersCalled(project, intent.folder);
        if (!folder) {
          return push("error", `no folder in ${project.name} is called "${intent.folder}"`);
        }
        if (namesakes.length > 0) {
          return push(
            "error",
            `several folders in ${project.name} are called "${intent.folder}" — use + Team to pick one`,
          );
        }
        // A new team with the agent as its first, in the folder named.
        return execute("team.create", {
          project: project.id,
          directory: folder.path,
          // The ROLE, not an address: which address it takes, and whether
          // the team it lands on can take it at all, are the host's.
          role: intent.role,
          agentType: intent.agentType,
          ...(intent.task ? { task: intent.task } : {}),
        });
      }
      case "focus": {
        const active = activeProject();
        if (!active) return push("error", "no active project");
        const pane = resolvePane(active, intent.agent);
        if (!pane) return push("error", `no agent sounds like "${intent.agent}"`);
        return execute("agent.focus", { agent: pane.id });
      }
      case "close": {
        // Named by nobody, it is the one the person has selected.
        if (!intent.agent) {
          const target = await selectedTarget();
          if (!stillWanted()) return;
          return execute("agent.close", { project: target.projectId, agent: target.paneId });
        }
        const active = activeProject();
        if (!active) return push("error", "no active project");
        const pane = resolvePane(active, intent.agent);
        if (!pane) return push("error", `no agent sounds like "${intent.agent}"`);
        return execute("agent.close", { agent: pane.id });
      }
    }
  }

  return {
    snapshot: () => snap,
    subscribe(cb) {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },

    async start(m) {
      if (phase !== "idle") return;
      operationVersion += 1;
      const operation = operationVersion;
      phase = "listening";
      mode = m;
      level = 0;
      reading = null;
      // Until this capture opens, the device it records from is unknown —
      // the last capture's must not be shown as this one's.
      device = null;
      readingAt = 0;
      notify();
      const pending = ctx.services.speech.startCapture((rms, next) => {
        // A late level from an earlier capture must not paint this one.
        if (operation !== operationVersion || phase !== "listening") return;
        level = rms;
        reading = next ?? null;
        readingAt = now();
        notify();
      }, startOptionsFor(micPick));
      starting = pending;
      try {
        const started = await pending;
        // Superseded while opening (released, then pressed again), or
        // released before the mic opened: nobody else holds this capture, so
        // it is closed here or the mic leaks.
        if (starting !== pending || phase !== "listening") {
          if (claimCancel(pending)) await started.cancel().catch(() => {});
          return;
        }
        capture = started;
        device = started.device;
        // The pick is kept either way; the user hears once that it is gone.
        report(START_PROBLEMS, started.deviceMissing ? ["mic-missing"] : []);
        notify();
      } catch (e) {
        if (starting !== pending || phase !== "listening") return;
        phase = "idle";
        mode = null;
        reportFailure(e);
        notify();
      } finally {
        if (starting === pending) starting = null;
      }
    },

    async stop() {
      if (phase !== "listening") return;
      const operation = operationVersion;
      const finished = mode;
      const activeCapture = capture;
      capture = null;
      if (!activeCapture) {
        // Released before the mic opened: nothing was recorded — say so
        // rather than drop the press without a word.
        push("info", tooShortLine());
        phase = "idle";
        mode = null;
        level = 0;
        notify();
        return;
      }
      transcribingCapture = activeCapture;
      phase = "transcribing";
      notify();
      try {
        const [target, rows, values, models] = await Promise.all([
          finished === "dictation" ? selectedTarget().catch(() => null) : Promise.resolve(null),
          projects().catch(() => [] as ProjectRow[]),
          ctx.settings.read(),
          currentModels(),
        ]);
        if (operation !== operationVersion) return;
        const selected = activeModel(models, readModelPick(values));
        if (!selected) {
          throw Object.assign(new Error("no speech model is installed"), { code: "model-missing" });
        }

        // No language pin: whisper's auto-detect handles per-utterance
        // language switching better than any setting the user must remember.
        const transcript = await activeCapture.stop({
          engine: selected.engine,
          modelPath: selected.target.path,
          prompt: buildPrompt(rows),
        });
        if (operation !== operationVersion) return;

        const spoken = !transcript.silence && transcript.text !== "";
        if (spoken) push("heard", transcript.text);
        reportHold(transcript);
        if (!spoken) {
          // A device-side reason was already reported; otherwise nobody spoke.
          if (holdProblems(transcript).length === 0) {
            push("info", didNotCatchLine(transcript.seconds));
          }
        } else if (finished === "dictation") {
          if (!target) {
            push("error", "no agent was selected when dictation stopped");
            return;
          }
          // Dictation fills the input as RAW keystrokes (mode: "type") so the
          // transcript lands inline and editable — a paste would collapse into
          // a non-editable [Pasted …] placeholder in most agent TUIs. The user
          // reviews and sends it themselves; no `submit`, or the transcript
          // fires off to the agent the instant push-to-talk is released.
          // No await since the transcript's own check, so an Escape that
          // landed before now has already returned above; once sent, the
          // keystrokes are the host's.
          await execute("pane.write", {
            project: target.projectId,
            agent: target.paneId,
            text: transcript.text,
            mode: "type",
            focusInput: true,
          });
        } else {
          const parsed = parseCommand(transcript.text);
          if (!parsed) {
            push("info", "not a known command — try “create a lead using <agent id> from folder <folder>”");
          } else {
            await runIntent(parsed.intent, () => operation === operationVersion);
          }
        }
      } catch (e) {
        await activeCapture.cancel().catch(() => {});
        if (operation !== operationVersion) return;
        reportFailure(e);
      } finally {
        if (transcribingCapture === activeCapture) transcribingCapture = null;
        if (operation === operationVersion) {
          phase = "idle";
          mode = null;
          level = 0;
          notify();
        }
      }
    },

    clearHistory() {
      history = [];
      notify();
    },

    async chooseMicrophone(pick) {
      try {
        await ctx.settings.write(MIC_KEY, pick);
      } catch (e) {
        push("error", `couldn't save the microphone: ${errorMessage(e)}`);
        notify();
      }
    },

    async dispose() {
      settingsFeed.dispose();
      await this.cancel();
    },

    async cancel() {
      const activeCapture = capture;
      const pending = starting;
      const activeTranscription = transcribingCapture;
      if (!activeCapture && !pending && !activeTranscription) return;
      operationVersion += 1;
      capture = null;
      starting = null;
      transcribingCapture = null;
      phase = "idle";
      mode = null;
      level = 0;
      notify();
      if (activeTranscription) {
        await activeTranscription.cancel().catch(() => {});
      } else if (activeCapture) {
        await activeCapture.cancel().catch(() => {});
      } else if (pending && claimCancel(pending)) {
        await pending.then((started) => started.cancel()).catch(() => {});
      }
    },
  };
}

function describeDone(id: string, args: CommandArgs): string {
  switch (id) {
    case "project.switch":
      return "switched project";
    case "team.create":
      return args.task ? `agent spawned, task queued` : "agent spawned";
    case "agent.focus":
      return "agent focused";
    case "agent.close":
      return "close dialog opened";
    case "pane.write":
      return "typed into the input";
    default:
      return `${id} done`;
  }
}
