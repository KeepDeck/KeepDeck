import {
  achievementDisplayTitle,
  achievementRequirement,
} from "../domain/usage/achievements/captions";
import {
  achievementCatalog,
  RECALIBRATED_IDS_V2,
  type AchievementCatalogEntry,
} from "../domain/usage/achievements/catalog";
import { createAchievementEngine } from "../domain/usage/achievements/engine";
import { utcDayStart } from "../domain/usage/time";
import type { UsageRow } from "../domain/usage/history/event";
import type { NotifyInput } from "./notificationCenter";
import type { UsageHistorySnapshot } from "./usageHistoryManager";
import { isJsonRecord } from "@keepdeck/plugin-api";

/**
 * Congratulates on newly earned achievements. Earned state is derived from
 * the ledger, so "new" is a DIFF against the persisted congratulated set —
 * which makes awards retroactive by construction: a release that ships
 * ladders the ledger already satisfies congratulates on the first launch
 * after the update, exactly like a live crossing would. Every award gets
 * its OWN notification — no summary batching (user decision).
 *
 * An app-lifetime service owned by the runtime (constructed in
 * `createAppRuntime`, disposed with it) — dependencies are injected, so
 * tests build their own instance with fakes instead of mocking modules.
 * Appends are folded into an incremental [`AchievementEngine`] — the
 * unbounded ledger is never re-sorted per turn; only a wholesale snapshot
 * replacement (a compaction rewrite) refolds from scratch.
 */

/**
 * The version from which the per-day metrics count on the reader's calendar
 * instead of the UTC bucket (user decision, 2026-11-11). The move can make
 * a few day tiers newly earned; the user asked for those to be recorded
 * QUIETLY — no burst of congratulations for a calendar change — and for no
 * award to be taken back (the notifier only ever revokes what a rewrite
 * handed out, see `reconcileCongratulated`).
 */
const LOCAL_DAYS_VERSION = 3;

/**
 * Every id rewrite the persisted file has ever needed, oldest first. The
 * FORMAT's owner keeps the order and the version numbers; the catalog keeps
 * the id pairs, which are catalog knowledge.
 *
 * A later recalibration appends `{ to: 3, ids: … }` here and nothing else
 * changes — see [`migrateFrom`] for why replaying a map twice is destructive.
 */
const NOTIFIED_MIGRATIONS: readonly { to: number; ids: ReadonlyMap<string, string> }[] = [
  { to: 2, ids: RECALIBRATED_IDS_V2 },
  // The per-day metrics moved to the reader's calendar: no id moves, but a
  // file older than this runs the quiet seed below (LOCAL_DAYS_VERSION).
  { to: LOCAL_DAYS_VERSION, ids: new Map() },
].sort((left, right) => left.to - right.to);

/** DERIVED, never hand-kept: the version a file is written at is simply the
 * newest migration it has been through. A constant maintained beside the
 * list is a constant someone forgets to bump, and forgetting means every
 * moved tier congratulates all over again.
 *
 * Sorting above is what makes the tail the newest — and what makes replay
 * order right regardless of where an entry was typed. An out-of-order append
 * would otherwise stamp files below a migration they never ran, replaying it
 * on every launch for good. */
const NOTIFIED_SCHEMA_VERSION =
  NOTIFIED_MIGRATIONS[NOTIFIED_MIGRATIONS.length - 1]?.to ?? 1;

export interface AchievementNotifierDeps {
  loadNotified(): Promise<string | null>;
  saveNotified(json: string): Promise<void>;
  /** Resolves when user settings are loaded. Announcing is gated on it:
   * notify() falls back to DEFAULT prefs while settings are in flight, and
   * a delivery decision here is the one that gets PERSISTED — racing the
   * settings load could banner past a user who disabled notifications and
   * then never announce those awards again. */
  settingsReady(): Promise<void>;
  /** Whether the user was told (see [`notificationCenter.notify`]). */
  notify(input: NotifyInput): Promise<boolean>;
  history: {
    getSnapshot(): UsageHistorySnapshot;
    subscribe(listener: () => void): () => void;
  };
  /** Publishes the awards won so far — the floor it persists, whether or not
   * each was announced — to the surfaces that show earned badges. */
  keep(ids: ReadonlySet<string>): void;
}

export function createAchievementNotifier(deps: AchievementNotifierDeps): {
  dispose(): void;
} {
  const catalog = achievementCatalog();
  let engine = createAchievementEngine();
  let processed = 0;
  /** Identity of the first folded event — the wholesale-replacement guard.
   * Length alone cannot detect a same-or-longer replacement with different
   * content; the array is append-only in production, but correctness must
   * not rest on an invariant nothing here asserts. */
  let firstFolded: UsageRow | undefined;
  /** Null until the persisted baseline loads; checks wait for it. */
  let congratulated: Set<string> | null = null;
  /**
   * Every award ever won — the floor no re-derived metric may sink below
   * (user decision, 2026-11-11: an award is never taken back). Kept apart
   * from `congratulated`, which is only what was ANNOUNCED: a badge won while
   * notifications were off is still won, and still owed its announcement.
   */
  let kept = new Set<string>();
  /** The version the file was READ at, so a write never lowers it. */
  let fileVersion = 0;
  /** The ids the migrations this file missed were able to write — the only
   * ones the sweep below may revoke. Empty for an up-to-date file, which is
   * why a launch that migrates nothing can no longer take an award away. */
  let rewritable: ReadonlySet<string> = new Set();
  /** The ledger sweep below runs once, on the first ready snapshot. */
  let reconciled = false;
  let writes: Promise<void> = Promise.resolve();
  let disposed = false;

  /**
   * A file may only be stamped forward once the repair that belongs with the
   * rewrite has actually run. The two used to be independent, and the gap
   * was permanent in both directions:
   *
   * - stamping WITHOUT sweeping (the snapshot was incomplete, so the sweep
   *   was skipped, but some unrelated award made the write happen) closed
   *   the repair window for good — the next launch reads a v2 file, finds
   *   nothing rewritable, and the unearned id the rewrite handed out lives
   *   there forever;
   * - sweeping without stamping — `persist` fires only when something is
   *   `dirty`, and an established user's launch changes nothing — left the
   *   file at v1 indefinitely, which keeps every migration target revocable
   *   on EVERY later launch. That is how a badge could still evaporate on
   *   a timezone change months after the upgrade, through the narrowed
   *   migration-scoped sweep.
   *
   * So: no write at all while a migration is pending and unrepaired, and a
   * forced write once the repair lands. The cost is that awards delivered
   * during an incomplete-ledger launch go unrecorded and re-announce next
   * time — a duplicate banner, against a permanently spent one.
   */
  const migrationSettled = () =>
    fileVersion >= NOTIFIED_SCHEMA_VERSION || reconciled;

  const persist = (ids: ReadonlySet<string>) => {
    const json = JSON.stringify({
      // NEVER the bare constant. A file written by a newer build carries a
      // higher version, and stamping ours over it tells that build its
      // migrations never ran — so the next upgrade replays them against a set
      // that already went through, walking every award that is both a retired
      // id and a live one another rung up its ladder.
      version: Math.max(fileVersion, NOTIFIED_SCHEMA_VERSION),
      notified: [...ids].sort(),
      kept: [...kept].sort(),
    });
    writes = writes
      .catch(() => {})
      .then(() => deps.saveNotified(json))
      // Best-effort: a failed save means at worst a repeated congratulation.
      .catch(() => {});
  };

  /** Tell of `owed`, each by a notification of its own, and record those the
   * user was told of. One they were not (notifications off, a banner denied)
   * stays unrecorded — the next check announces it instead of losing it. */
  const announce = async (owed: readonly AchievementCatalogEntry[]) => {
    const answers = await Promise.all(
      owed.map((entry) =>
        deps.notify({
          title: `Achievement unlocked: ${achievementDisplayTitle(entry)}`,
          body: achievementRequirement(entry),
          icon: entry.icon,
          // The click destination is the trophy case, not Settings.
          source: { type: "stats", tab: "achievements" },
          tag: `achievement:${entry.id}`,
        }),
      ),
    );
    const told = owed.filter((_, at) => answers[at]);
    // Read after the answers: a check meanwhile may have repaired the set.
    if (disposed || congratulated === null || told.length === 0) return;
    for (const entry of told) congratulated.add(entry.id);
    if (migrationSettled()) persist(congratulated);
  };

  const check = () => {
    if (disposed || congratulated === null) return;
    const snapshot = deps.history.getSnapshot();
    if (!snapshot.ready) return;
    const { events } = snapshot.ledger;
    if (
      events.length < processed ||
      (processed > 0 && events[0] !== firstFolded)
    ) {
      // The array was replaced wholesale — refold from scratch.
      engine = createAchievementEngine();
      processed = 0;
      firstFolded = undefined;
    }
    for (let index = processed; index < events.length; index += 1) {
      engine.ingest(events[index]);
    }
    if (processed === 0 && events.length > 0) {
      firstFolded = events[0];
    }
    processed = events.length;

    const earned = engine.earnedIds();
    let dirty = false;
    /** The floor is published the moment it moves — a write may wait on an
     * unsettled migration, the badges on screen need not. */
    const floorBefore = kept;
    const floorSize = kept.size;
    // Whatever the ledger earns is won, announced or not — even off a partial
    // history, which can only earn less than the whole.
    for (const id of earned) {
      if (kept.has(id)) continue;
      kept.add(id);
      dirty = true;
    }
    // Only against the WHOLE ledger. `ready` means the load finished, not
    // that it could read everything: a failed load publishes a ready, EMPTY
    // snapshot, and a downgrade past a usage-event schema bump publishes a
    // ready one missing every line the newer build wrote. Sweeping either
    // would read "the user has never done this" off a ledger that simply
    // cannot see what they did — and then write that down.
    if (!reconciled && snapshot.complete) {
      reconciled = true;
      const repaired = reconcileCongratulated(congratulated, earned, rewritable);
      if (repaired.size !== congratulated.size) {
        congratulated = repaired;
        dirty = true;
      }
      const floor = reconcileCongratulated(kept, earned, rewritable);
      if (floor.size !== kept.size) {
        kept = floor;
        dirty = true;
      }
      // A file older than the move to the reader's calendar compares the
      // whole ledger under both calendars, once: what the OLD calendar earned
      // joins the floor — announced or not, it was won — and what the move
      // alone newly earns is recorded as announced, not announced again.
      if (fileVersion < LOCAL_DAYS_VERSION) {
        const before = oldCalendarEarned(events);
        for (const id of before) {
          if (kept.has(id)) continue;
          kept.add(id);
          dirty = true;
        }
        for (const id of earned) {
          if (before.has(id) || congratulated.has(id)) continue;
          congratulated.add(id);
          dirty = true;
        }
      }
      // Force the write even when the repair found nothing: the version
      // stamp is what RETIRES `rewritable`, and an established user's launch
      // is exactly the one that changes nothing else. Without this the file
      // sits below the migration for good and every target stays revocable.
      if (fileVersion < NOTIFIED_SCHEMA_VERSION) dirty = true;
    }
    // Until the quiet seed has run, nothing is announced: on a partial
    // history it cannot tell an award the move made from one the user just
    // won, and a calendar change must not read as a burst of wins.
    const mayAnnounce = fileVersion >= LOCAL_DAYS_VERSION || reconciled;
    // Owed: won (the floor, which a re-derived metric cannot sink) and not
    // yet announced — a badge won while notifications were off is still
    // announced once they are back, wherever the reader now is. Catalog
    // order: a ladder announces lowest tier first, so the bell's newest-first
    // list tops out at the most impressive fresh award.
    const recorded = congratulated;
    const owed = mayAnnounce ? catalog.filter(({ id }) => kept.has(id) && !recorded.has(id)) : [];
    if (owed.length > 0) void announce(owed);
    if (kept !== floorBefore || kept.size !== floorSize) deps.keep(kept);
    if (dirty && migrationSettled()) persist(congratulated);
  };

  const unsubscribe = deps.history.subscribe(check);
  // An unreadable baseline congratulates from scratch rather than staying
  // silent forever; a failed settings load proceeds on defaults — at that
  // point defaults ARE the app's real prefs, not a race artifact.
  const baseline = deps.loadNotified().catch(() => null);
  const settings = deps.settingsReady().catch(() => undefined);
  void Promise.all([baseline, settings]).then(([json]) => {
    if (disposed) return;
    const file = decode(json);
    congratulated = file.notified;
    // Every announced award was won; a file from before the floor existed
    // starts its floor from them.
    kept = new Set([...file.kept, ...file.notified]);
    fileVersion = file.version;
    rewritable = rewritableIds(file.version);
    deps.keep(kept);
    check();
  });

  return {
    dispose() {
      disposed = true;
      unsubscribe();
    },
  };
}

/**
 * Read the congratulated set, carrying an older file forward.
 *
 * Each migration is applied ONCE, and only to a file older than it. That is
 * not ceremony: the id carries the threshold, so a recalibration rewrites
 * ids, and a rewrite can land an OLD id on top of a LIVE one — on the spend
 * ladder, which shifted by a whole rung, `spendUsd-10` is both. Re-running
 * such a map walks the award up the ladder, one rung per pass, and the
 * awards it walks past are lost for good.
 *
 * Hence the list rather than a single map plus a hand-kept constant: a
 * later recalibration appends its own entry, every file lands on the newest
 * version by replaying only the steps it missed, and there is no version
 * number for anyone to forget to bump.
 */
export interface NotifiedFile {
  notified: Set<string>;
  /** The awards won, announced or not — empty in a file from before it. */
  kept: Set<string>;
  /** The version on disk, so a later write cannot lower it. */
  version: number;
}

function decode(json: string | null): NotifiedFile {
  if (json === null) return { notified: new Set(), kept: new Set(), version: 0 };
  try {
    const value: unknown = JSON.parse(json);
    if (isJsonRecord(value) && Array.isArray(value.notified)) {
      const ids = value.notified.filter(
        (id): id is string => typeof id === "string",
      );
      // A file with no usable version is a file from before versions — the
      // only writer that ever omitted the field. Treating it as 1 replays
      // every migration, which is the safe direction: replay is now
      // self-correcting (see `reconcileCongratulated`), while skipping is not.
      const stamped = value.version;
      const version =
        typeof stamped === "number" && Number.isFinite(stamped) ? stamped : 1;
      const kept = Array.isArray(value.kept) ? value.kept.filter((id): id is string => typeof id === "string") : [];
      return { notified: migrateFrom(version, ids), kept: migrateFrom(version, kept), version };
    }
  } catch {
    // fall through to the empty baseline
  }
  return { notified: new Set(), kept: new Set(), version: 0 };
}

/** Rewrite a congratulated set through ONE id map. Unknown ids are kept as
 * they are: a set from a NEWER build must survive a downgrade intact, and an
 * id this build cannot place is not evidence it is stale. */
function remap(
  ids: Iterable<string>,
  map: ReadonlyMap<string, string>,
): Set<string> {
  const out = new Set<string>();
  for (const id of ids) out.add(map.get(id) ?? id);
  return out;
}

/** Replay every migration this file has not been through, oldest first. */
export function migrateFrom(version: number, ids: Iterable<string>): Set<string> {
  let carried = new Set(ids);
  for (const step of NOTIFIED_MIGRATIONS) {
    if (version >= step.to) continue;
    carried = remap(carried, step.ids);
  }
  return carried;
}

/**
 * Every id the migrations this file MISSED are able to write. Nothing else
 * can have been handed out by a rewrite, so nothing else is a candidate for
 * repair — see [`reconcileCongratulated`].
 */
export function rewritableIds(version: number): Set<string> {
  const out = new Set<string>();
  for (const step of NOTIFIED_MIGRATIONS) {
    if (version >= step.to) continue;
    for (const to of step.ids.values()) out.add(to);
  }
  return out;
}

/**
 * Drop congratulations a REWRITE handed out without the ledger's support.
 *
 * A rewrite carries an award onto the tier that REPLACED it, and a
 * replacement can sit HIGHER than the tier it replaced — the spend ladder
 * moved by a whole rung. So the rewrite hands some users an award they have
 * not earned: at $60 the old "Coffee Money" ($10) becomes the new one ($100).
 * The set only ever grows, so that id would then be skipped for good on the
 * day the user genuinely crosses $100 — the banner they were owed, spent in
 * advance on a tier they never had.
 *
 * NARROWED to ids a migration could actually have written (`rewritable`).
 * It used to sweep the WHOLE set against the ledger, which quietly made this
 * a general revocation engine: any change to how a metric is COMPUTED — not
 * just to where a threshold sits — would delete an award the user really
 * earned. The live case is the streak, which now folds in the reader's own
 * calendar and therefore moves when the reader does; under the old rule,
 * flying east could erase a badge from disk and then re-announce it on the
 * way back. A metric is allowed to be re-derived; an award is not allowed to
 * evaporate underneath one.
 *
 * What the narrowing gives up is repairing a file damaged by a build that
 * shipped the rewrite WITHOUT this sweep. Those files were repaired by the
 * builds in between — the sweep has run on every launch since it shipped —
 * and a file that never met one is a file still stamped below the migration,
 * so `rewritable` covers it on the next launch anyway.
 *
 * Ids this build's catalog has never heard of cannot appear in `rewritable`,
 * so a newer build's set survives a downgrade untouched, as before.
 */
export function reconcileCongratulated(
  ids: ReadonlySet<string>,
  earned: ReadonlySet<string>,
  rewritable: ReadonlySet<string>,
): Set<string> {
  const kept = new Set<string>();
  for (const id of ids) {
    if (!rewritable.has(id) || earned.has(id)) kept.add(id);
  }
  return kept;
}

/** What the ledger earned under the OLD calendar — per-day metrics on the
 * UTC bucket — for the move to the reader's calendar. */
export function oldCalendarEarned(events: readonly UsageRow[]): Set<string> {
  const before = createAchievementEngine(utcDayStart);
  for (const event of events) before.ingest(event);
  return before.earnedIds();
}
