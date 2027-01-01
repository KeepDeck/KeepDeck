import { errorMessage } from "@keepdeck/plugin-api";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { Entry } from "../ipc/generated/terminal/Entry";
import type { TerminalFact } from "../ipc/generated/terminal/TerminalFact";
import { log } from "../ipc/log";
import type { Claim } from "../ipc/terminal";
import { heard, NO_FACTS, type SurfaceFacts } from "../presentation/terminal/surfaceFacts";

/** What the page life's terminals stand on: the core's doors, and the
 * readers of what the terminals tell it. */
export interface TerminalWindowDeps {
  /** Claim the window's terminals in the page's theme and text, their facts
   * to `onFact` from then on. */
  claim(onFact: (fact: TerminalFact) => void): Promise<Claim>;
  /** How many rows of history every terminal keeps. */
  history(rows: number): Promise<void>;
  /** The person's setting for it: none until the settings are in. */
  scrollback: { current(): number | null; subscribe(listener: () => void): () => void };
  /** The session registry, which hears when a session's program spoke and
   * says whose pane a session is. */
  sessions: { launched(session: SessionId): void; paneOf(session: SessionId): string | null };
  /** The lane that hears what was entered in a pane: a person's key, or
   * anyone's text. */
  entered(paneId: string, entry: Entry): void;
}

/** This page life's claim of the window's terminals and what they tell it. */
export interface TerminalWindow {
  /** Claim the window's terminals — once, at the page life's start; the
   * answer, none when the claim did not go through. A later call answers
   * the first claim's. */
  claim(): Promise<Claim | null>;
  /** The claim's answer once it is in, for whatever must come after it: a
   * Pane session opened before it has no screen, for good. */
  claimed(): Promise<Claim | null>;
  /** What the terminals have told the page so far, as it keeps it. */
  facts(): SurfaceFacts;
  /** Hear every fact the terminals tell from now on, after it is kept. */
  subscribe(listener: (fact: TerminalFact) => void): () => void;
  /** Hear when this session's title changes, including when it is freed. */
  subscribeTitle(session: SessionId, listener: () => void): () => void;
  dispose(): void;
}

/**
 * The page life's terminals, with no DOM: the claim of the window's
 * terminals, the facts they tell kept and handed to every reader — a
 * session's first output to the registry, a person's entry to the lane of
 * the pane it was made in — and the history's limit sent as the person set
 * it, once the claim is in and on every change. A page life that is gone
 * hears nothing more.
 */
export function createTerminalWindow(deps: TerminalWindowDeps): TerminalWindow {
  let facts = NO_FACTS;
  let disposed = false;
  let claiming: Promise<Claim | null> | null = null;
  let answered: (claim: Claim | null) => void = () => {};
  const answer = new Promise<Claim | null>((resolve) => (answered = resolve));
  const listeners = new Set<(fact: TerminalFact) => void>();
  const titleListeners = new Map<SessionId, Set<() => void>>();
  let sentHistory: number | null = null;
  let sendingHistory = false;
  let historyChanged = false;
  let stopHistory: () => void = () => {};

  function hear(fact: TerminalFact): void {
    if (disposed) return;
    const previous = facts;
    facts = heard(facts, fact);
    const titleChanged = previous.titles !== facts.titles;
    if (fact.kind === "launched") deps.sessions.launched(fact.session);
    if (fact.kind === "entered") {
      const paneId = deps.sessions.paneOf(fact.session);
      if (paneId !== null) deps.entered(paneId, fact.entry);
    }
    for (const listener of [...listeners]) listener(fact);
    if (titleChanged && (fact.kind === "title" || fact.kind === "freed")) {
      const group = titleListeners.get(fact.session);
      if (group) for (const listener of [...group]) listener();
    }
  }

  function sendHistory(): void {
    const rows = deps.scrollback.current();
    if (disposed) return;
    if (sendingHistory) {
      historyChanged = true;
      return;
    }
    if (rows === null || rows === sentHistory) return;
    sendingHistory = true;
    historyChanged = false;
    void deps.history(rows).then(
      () => finishHistory(rows),
      (thrown: unknown) => {
        log.warn("web:terminal", `history: ${errorMessage(thrown)}`);
        finishHistory(null);
      },
    );
  }

  function finishHistory(confirmed: number | null): void {
    sentHistory = confirmed;
    sendingHistory = false;
    if (historyChanged) sendHistory();
  }

  async function claimOnce(): Promise<Claim | null> {
    try {
      const claim = await deps.claim(hear);
      if (claim.kind === "refused") log.warn("web:terminal", `unclaimed: ${claim.code}`);
      return claim;
    } catch (thrown) {
      log.warn("web:terminal", `claim: ${errorMessage(thrown)}`);
      return null;
    }
  }

  return {
    claim() {
      claiming ??= claimOnce().then((claim) => {
        answered(claim);
        if (claim?.kind === "claimed" && !disposed) {
          sendHistory();
          stopHistory = deps.scrollback.subscribe(sendHistory);
        }
        return claim;
      });
      return claiming;
    },
    claimed: () => answer,
    facts: () => facts,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    subscribeTitle(session, listener) {
      const group = titleListeners.get(session) ?? new Set<() => void>();
      if (group.size === 0) titleListeners.set(session, group);
      group.add(listener);
      return () => {
        if (group.delete(listener) && group.size === 0) titleListeners.delete(session);
      };
    },
    dispose() {
      disposed = true;
      stopHistory();
      listeners.clear();
      titleListeners.clear();
    },
  };
}
