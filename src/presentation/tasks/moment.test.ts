import { expect, it } from "vitest";
import { momentOf } from "./moment";

it("says how long ago, the exact date, and both to a screen reader", () => {
  const at = new Date(2026, 11, 4, 16, 12).getTime();
  const later = (hours: number) => momentOf(at, at + hours * 3_600_000);
  expect(later(2)).toEqual({ age: "2h ago", date: "Dec 4, 16:12", said: "2h ago, Dec 4, 16:12" });
  // The date does not depend on now: not the time alone on the same day.
  expect(later(0)).toEqual({ age: "now", date: "Dec 4, 16:12", said: "now, Dec 4, 16:12" });
  expect(later(24 * 40)).toEqual({ age: "40d ago", date: "Dec 4, 16:12", said: "40d ago, Dec 4, 16:12" });
});
