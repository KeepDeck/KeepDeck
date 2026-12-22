import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const SRC = fileURLToPath(new URL("../", import.meta.url));
const GENERATED = join(SRC, "ipc/generated");

const sources = (folder: string) =>
  readdirSync(folder, { recursive: true, encoding: "utf8" })
    .filter((name) => /\.tsx?$/.test(name))
    .map((name) => join(folder, name));

/** The generated files a file imports. */
function generatedIn(file: string): string[] {
  const named = [...readFileSync(file, "utf8").matchAll(/from "(\.[^"]+)"/g)].map(([, path = ""]) => `${resolve(dirname(file), path)}.ts`);
  return named.filter((path) => path.startsWith(GENERATED));
}

describe("the types of the usage and of the limits the core generates", () => {
  it("are each read by the page, by itself or in another", () => {
    const readers = sources(SRC).filter((file) => !file.startsWith(GENERATED) && !/\.(test|testSupport)\.tsx?$/.test(file) && !file.startsWith(join(SRC, "testing")));
    const reached = new Set<string>();
    const next = readers.flatMap(generatedIn);
    for (let file = next.pop(); file !== undefined; file = next.pop()) {
      if (reached.has(file)) continue;
      reached.add(file);
      next.push(...generatedIn(file));
    }
    const generated = ["usage", "limits"].flatMap((folder) => sources(join(GENERATED, folder)));
    expect(generated.length).toBeGreaterThan(0);
    expect(generated.filter((file) => !reached.has(file)).map((file) => relative(GENERATED, file))).toEqual([]);
  });
});

/** Where the page kept usage and limits, and made figures of them. */
const LEFT = {
  app: [
    "usageHistoryManager",
    "useUsageHistorySnapshot",
    "usageCallBook",
    "usageSightings",
    "achievementNotifier",
    "keptAchievements",
    "useKeptAchievements",
    "useStreakDays",
    "weeklyDigestNotifier",
    "activityWitness",
    "usageChannelLimits",
    "usagePersistence",
    "windowReportJournal",
    "windowExhaustionNotifier",
    "useWindowReports",
  ],
  ipc: ["usageLedger"],
  "domain/usage": ["stats", "history", "achievements", "time", "money", "streak", "reportJournal", "windowForecast", "windowBurn", "exhaustionAlerts", "providerWindows"],
};

describe("the page's own books and figures", () => {
  it("are gone: the core keeps the one and answers the other", () => {
    const paths = Object.entries(LEFT).flatMap(([folder, names]) => names.flatMap((name) => ["", ".ts", ".tsx"].map((end) => `${folder}/${name}${end}`)));
    expect(paths.filter((path) => existsSync(join(SRC, path)))).toEqual([]);
  });
});
