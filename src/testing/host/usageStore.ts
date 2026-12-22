// The app's usage store as something outside the app meets it: a scenario
// keeps it from being written, or reads what the page is never told. The
// store is the scenario's own, in the home of its host.
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Place } from "../../ipc/generated/usage/Place";
import type { TokenCounts } from "../../ipc/generated/usage/TokenCounts";

const open = (home: string) => new DatabaseSync(join(home, "usage.sqlite"), { timeout: 5_000 });

/** Keep the app from writing to its usage store until the answer is called. */
export function holdUsageStore(home: string): () => void {
  const store = open(home);
  store.exec("BEGIN IMMEDIATE");
  return () => {
    store.exec("ROLLBACK");
    store.close();
  };
}

/** Leave the store as a build that recorded no teams left it: no usage in it
 * names one, and none was ever taken over. With the app down. */
export function forgetTeams(home: string): void {
  const store = open(home);
  try {
    store.exec("UPDATE bucket SET place = json_remove(place, '$.team'); DELETE FROM meta WHERE key = 'teams.filled'");
  } finally {
    store.close();
  }
}

function one(what: string, { changes }: { changes: number | bigint }): void {
  if (Number(changes) !== 1) throw new Error(`${changes} ${what} instead of one`);
}

/** Have `sessionId` seen since `at` already, and running totals kept since
 * then. With the app down. */
export function seeEarlier(home: string, sessionId: string, at: number): void {
  const store = open(home);
  try {
    one("sessions", store.prepare("UPDATE session SET first_seen = ? WHERE session_id = ?").run(at, sessionId));
    one("instants", store.prepare("UPDATE meta SET value = ? WHERE key = 'tallies_since'").run(String(at)));
  } finally {
    store.close();
  }
}

/** Count `output` tokens of `sessionId` once more in the quarter hour from
 * `start`, as an older build did. With the app down. */
export function countTwice(home: string, sessionId: string, start: number, output: number): void {
  const store = open(home);
  try {
    const changed = store
      .prepare(
        `UPDATE bucket SET tokens = json_set(tokens, '$.output', json_extract(tokens, '$.output') + :more, '$.total', json_extract(tokens, '$.total') + :more)
         WHERE start = :start AND session = (SELECT id FROM session WHERE session_id = :session)`,
      )
      .run({ more: output, start, session: sessionId });
    one("buckets", changed);
  } finally {
    store.close();
  }
}

/** What is booked of a session in one quarter hour on one model. */
export interface Booked {
  calls: number;
  tokens: TokenCounts;
  place: Place;
}

/** All that is booked of `sessionId`, whichever agent's it is, in the order it
 * happened. */
export function bookedOf(home: string, sessionId: string): Booked[] {
  const store = open(home);
  try {
    const rows = store
      .prepare("SELECT calls, tokens, place FROM bucket JOIN session ON session.id = bucket.session WHERE session_id = ? ORDER BY last_at")
      .all(sessionId);
    return rows.map(({ calls, tokens, place }) => ({ calls: Number(calls), tokens: JSON.parse(String(tokens)), place: JSON.parse(String(place)) }));
  } finally {
    store.close();
  }
}

/** When the newest call that is booked was made, unix ms; 0 without any. */
export function latestBooked(home: string): number {
  const store = open(home);
  try {
    return Number(store.prepare("SELECT max(last_at) AS at FROM bucket").get()?.at ?? 0);
  } finally {
    store.close();
  }
}

/** Whether the store holds when `sessionId` was first seen. */
export function keptSight(home: string, sessionId: string): boolean {
  const store = open(home);
  try {
    return store.prepare("SELECT 1 FROM session WHERE session_id = ?").get(sessionId) !== undefined;
  } finally {
    store.close();
  }
}
