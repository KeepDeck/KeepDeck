import { describe, expect, it } from "vitest";
import { stageShows } from "./stageShows";

describe("stageShows", () => {
  it("shows no stage before the deck is ready, whatever frames the deck before it has", () => {
    expect(stageShows(false, false, true)).toBe(false);
    expect(stageShows(false, false, false)).toBe(false);
  });

  it("shows no stage on a ready deck until its frames are in, and shows it once they are", () => {
    expect(stageShows(false, true, false)).toBe(false);
    expect(stageShows(false, true, true)).toBe(true);
  });

  it("keeps a stage shown, its frames in or not", () => {
    expect(stageShows(true, true, false)).toBe(true);
    expect(stageShows(true, true, true)).toBe(true);
  });
});
