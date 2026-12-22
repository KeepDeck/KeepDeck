import type { UsageAward } from "../../ipc/generated/usage/UsageAward";
import type { UsageMetric } from "../../ipc/generated/usage/UsageMetric";
import { achievementDisplayTitle } from "./achievementCaptions";

/** What an award is called, and its icon. */
type Name = readonly [title: string, icon: string];

/**
 * Every award's name, by what its ladder counts and the threshold: the two
 * its id is made of. A title must survive its threshold being read aloud
 * beside it, for the notice says both together.
 */
export const AWARD_NAMES: Record<UsageMetric, Readonly<Record<number, Name>>> = {
  tokens: {
    1_000_000: ["First Million", "🌱"],
    25_000_000: ["Picking Up Steam", "⚡"],
    150_000_000: ["Heavy Rotation", "🔥"],
    500_000_000: ["Half a Billion", "💎"],
    2_000_000_000: ["Token Tycoon", "🏆"],
    20_000_000_000: ["Token Tycoon", "🏆"],
    200_000_000_000: ["Token Tycoon", "🏆"],
  },
  outputTokens: {
    100_000: ["Prolific", "✍️"],
    3_000_000: ["Author", "📝"],
    15_000_000: ["Novelist", "📚"],
    60_000_000: ["Printing Press", "🖨️"],
    200_000_000: ["Library", "📖"],
    2_000_000_000: ["Library", "📖"],
  },
  cacheTokens: {
    100_000_000: ["Warm Cache", "💾"],
    1_000_000_000: ["Total Recall", "🧠"],
    5_000_000_000: ["Cache Money", "🏛️"],
    15_000_000_000: ["Deep Storage", "🗄️"],
    60_000_000_000: ["Perfect Memory", "🔮"],
    600_000_000_000: ["Perfect Memory", "🔮"],
  },
  sessions: {
    1: ["Hello, Agent", "🤝"],
    5: ["First Steps", "🎯"],
    25: ["Regular", "🏅"],
    80: ["Workhorse", "⚙️"],
    250: ["Legend", "🎖️"],
    2_500: ["Legend", "🎖️"],
  },
  spendUsd: {
    10: ["First Tenner", "🪙"],
    100: ["Coffee Money", "☕"],
    500: ["Serious Business", "💼"],
    1_500: ["Deep Pockets", "💰"],
    5_000: ["High Roller", "🎰"],
    50_000: ["High Roller", "🎰"],
  },
  dayTokens: {
    1_000_000: ["Warm Afternoon", "☀️"],
    10_000_000: ["Full Throttle", "🏎️"],
    100_000_000: ["Marathon", "🏃"],
    1_000_000_000: ["Supernova", "💥"],
  },
  daySessions: { 5: ["Juggler", "🤹"], 15: ["Ringmaster", "🎪"], 40: ["Hive Mind", "🐝"] },
  dayProviders: { 4: ["Full House", "🎴"] },
  sessionTokens: { 10_000_000: ["Deep Dive", "🤿"], 100_000_000: ["Leviathan", "🐋"], 1_000_000_000: ["White Whale", "🦭"] },
  sessionTurns: { 100: ["The Grind", "🪨"] },
  sessionHours: { 8: ["Marathon Session", "🌙"] },
  sessionSpendUsd: { 100: ["All In", "🃏"] },
  streakDays: {
    1: ["Day One", "🌅"],
    3: ["Hat-Trick", "🎩"],
    14: ["Fortnight", "🌗"],
    45: ["Iron Streak", "🛡️"],
    90: ["Perpetual Motion", "🔄"],
  },
  providers: { 2: ["Two-Timer", "🎭"], 3: ["Polyglot", "🌐"], 4: ["Collector", "🧩"] },
  models: { 3: ["Curious", "🔍"], 10: ["Explorer", "🧭"], 25: ["Cartographer", "🗺️"] },
  workspaces: { 2: ["Side Project", "🗂️"], 5: ["Portfolio", "🏗️"], 10: ["Empire Builder", "🌆"] },
};

export function awardIcon({ metric, threshold }: UsageAward): string {
  return AWARD_NAMES[metric][threshold][1];
}

/** Without which time it is won: where the award stands alone. */
export function awardName({ metric, threshold }: UsageAward): string {
  return AWARD_NAMES[metric][threshold][0];
}

/** Its one name in the gallery, its tip and the notice alike. */
export function awardTitle(award: UsageAward): string {
  return achievementDisplayTitle({ title: awardName(award), repeat: award.repeat });
}
