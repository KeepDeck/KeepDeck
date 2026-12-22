import { describe, expect, it } from "vitest";
import { usageEvent } from "../../domain/usage/history/event.testSupport";
import { inZone } from "../../domain/usage/time.testSupport";
import { weeklyDigestView } from "./weeklyDigestView";

const at = (iso: string) => new Date(iso).getTime();
const NOW = at("2026-11-11T21:00:00+02:00"); // Wednesday
const MONDAY = at("2026-11-09T10:00:00+02:00");
const LAST_MONDAY = at("2026-11-02T10:00:00+02:00");

describe("the weekly digest", () => {
  it("tells last week's report, and opens on that week", () => {
    inZone("Asia/Nicosia", () => {
      const rows = [
        usageEvent({ occurredAt: LAST_MONDAY, model: "a/m", modelName: "Model M", costUsd: 80 }),
        usageEvent({ occurredAt: at("2026-10-27T10:00:00+02:00"), costUsd: 100 }),
      ];
      expect(weeklyDigestView(rows, NOW)).toEqual({
        week: Date.UTC(2026, 10, 2) / 86_400_000,
        title: "Your week in KeepDeck · Nov 2 – Nov 8",
        body: "≈$80.00 spent (↓ 20% vs the week before). Model M ran 100% of the spend; output was 0 tokens, reasoning included.",
      });
    });
  });

  it("has nothing to tell for a week with no usage", () => {
    inZone("Asia/Nicosia", () => {
      expect(weeklyDigestView([usageEvent({ occurredAt: MONDAY, costUsd: 1 })], NOW)).toBeNull();
    });
  });
});

describe("the digest's money", () => {
  it("says in words what the dialog marks with a \"+\"", () => {
    inZone("Asia/Nicosia", () => {
      const rows = [
        usageEvent({ occurredAt: LAST_MONDAY, costUsd: 80 }),
        usageEvent({ occurredAt: LAST_MONDAY, tokens: { input: 50 } }),
      ];
      expect(weeklyDigestView(rows, NOW)?.body).toMatch(/^≈\$80\.00 spent, plus usage on models without a known price\. /);
      expect(weeklyDigestView([usageEvent({ occurredAt: LAST_MONDAY, tokens: { input: 50 } })], NOW)?.body).toMatch(
        /^Usage on models without a known price only\. /,
      );
    });
  });
});
