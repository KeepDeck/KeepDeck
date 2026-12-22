import { errorMessage } from "@keepdeck/plugin-api";
import type { UsageEndRead } from "../ipc/generated/usage/UsageEndRead";
import type { UsageSession } from "../ipc/generated/usage/UsageSession";
import type { UsageSessionFile } from "../ipc/generated/usage/UsageSessionFile";
import { log } from "../ipc/log";
import type { UsageAsk } from "../ipc/usageStatus";
import { NOT_READ, type EndAsk } from "./usageEnd";

export interface UsageReadings {
  /** Read what the core asks for from now on. */
  start(): void;
  dispose(): void;
}

export interface UsageReadingPorts {
  onAsk(listener: (ask: UsageAsk) => void): () => void;
  /** Settles once every agent there is said how its files are read: before
   * that, a session would pass for one without a file. */
  agentsLoaded(): Promise<void>;
  /** All that the files of a session say; none where they cannot be read. */
  files(session: UsageSession): Promise<UsageSessionFile[]>;
  end(ask: EndAsk): Promise<UsageEndRead>;
  doors: {
    /** The page can read files, and answers whenever it is asked for some. */
    pageReads(): Promise<void>;
    filesRead(attempt: number, files: readonly UsageSessionFile[]): Promise<void>;
    endRead(attempt: number, answer: UsageEndRead): Promise<void>;
  };
}

/**
 * The files of the agents' sessions, read as the core asks for them: which,
 * and when, is the core's to say. It asks for one and waits for the answer, so
 * there is one whatever happens, and it never takes what could not be read, or
 * not be handed over, for something that is not there.
 */
export function createUsageReadings({ onAsk, agentsLoaded, files, end, doors }: UsageReadingPorts): UsageReadings {
  let stop: (() => void) | null = null;
  let started = false;
  let disposed = false;
  /** One thing after the other: a file can be hundreds of megabytes. */
  let queue: Promise<void> = Promise.resolve();

  /** Hand over what was found; `nothing` where nothing was, or where it does
   * not get through. */
  async function answer<T>(found: () => Promise<T>, nothing: T, handOver: (found: T) => Promise<void>): Promise<void> {
    let what = nothing;
    try {
      what = await found();
    } catch (error) {
      log.warn("web:usage", `the files of a session cannot be read: ${errorMessage(error)}`);
    }
    if (disposed) return;
    try {
      await handOver(what);
    } catch (error) {
      log.warn("web:usage", `what the files of a session say could not be handed over: ${errorMessage(error)}`);
      await handOver(nothing);
    }
  }

  function read(ask: UsageAsk): Promise<void> {
    switch (ask.kind) {
      case "readFiles":
        return answer<readonly UsageSessionFile[]>(() => files(ask.session), [], (found) => doors.filesRead(ask.attempt, found));
      case "readEnd":
        return answer(() => end(ask), NOT_READ, (found) => doors.endRead(ask.attempt, found));
      // Notices, which are not read for.
      case "won":
      case "weekOver":
        return Promise.resolve();
    }
  }

  async function listen(): Promise<void> {
    await agentsLoaded();
    if (disposed) return;
    stop = onAsk((ask) => {
      queue = queue
        .then(() => (disposed ? undefined : read(ask)))
        .catch((error: unknown) => log.warn("web:usage", `the core has no answer to what it asked to read: ${errorMessage(error)}`));
    });
    await doors.pageReads();
  }

  return {
    start() {
      if (started) return;
      started = true;
      void listen().catch((error: unknown) => log.warn("web:usage", `no session's files can be read: ${errorMessage(error)}`));
    },
    dispose() {
      disposed = true;
      stop?.();
      stop = null;
    },
  };
}
