import { setImmediate } from "node:timers/promises";
import { expect, it, vi } from "vitest";
import { fsOf } from "../filesPorts.test-support";
import { documentImages } from "./documentImages";

it("stops starting reads when the first image exceeds the remaining document budget", async () => {
  // Share one payload. Fifteen fit in 32 Mi characters, the headers put
  // the sixteenth over budget with two other reads already in flight.
  const data = "data:image/png;base64," + "AAAA".repeat(512 * 1024);
  const readImage = vi.fn(async () => data);
  const load = documentImages(fsOf({ readImage }), "/repo/README.md");
  const shown = vi.fn();
  for (let i = 0; i < 24; i++) load(i + ".png", shown);
  await setImmediate(); // Drain the immediately resolved reads and their continuations.
  expect(shown).toHaveBeenCalledTimes(15);
  expect(readImage).toHaveBeenCalledTimes(18);
});
