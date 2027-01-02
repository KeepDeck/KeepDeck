import { afterEach, describe, expect, it, vi } from "vitest";
import { mintTeamId, mintProjectId } from "./ids";
import { present } from "@keepdeck/plugin-api/testing";

describe("mintProjectId", () => {
  afterEach(() => vi.restoreAllMocks());

  it("mints project- and a random token, a fresh one each time — never a counted ws-N", () => {
    const a = mintProjectId(new Set(["ws-1", "ws-2"]));
    expect(a).toMatch(/^project-[0-9a-f]{8}$/);
    expect(mintProjectId(new Set(["ws-1", "ws-2"]))).not.toBe(a);
  });

  it("draws again on a clash with an id the deck holds — never hands a taken one out", () => {
    const draws: `${string}-${string}-${string}-${string}-${string}`[] = ["aaaaaaaa-0000-4000-8000-000000000000", "bbbbbbbb-0000-4000-8000-000000000000"];
    vi.spyOn(crypto, "randomUUID").mockImplementation(() => present(draws.shift(), "a generated UUID"));
    expect(mintProjectId(new Set(["project-aaaaaaaa"]))).toBe("project-bbbbbbbb");
  });
});

describe("mintTeamId", () => {
  afterEach(() => vi.restoreAllMocks());

  it("mints team- and a random token, a fresh one each time", () => {
    const a = mintTeamId(new Set());
    expect(a).toMatch(/^team-[0-9a-f]{8}$/);
    expect(mintTeamId(new Set())).not.toBe(a);
  });

  it("draws again on a clash with an id the deck holds — never hands a taken one out", () => {
    const draws: `${string}-${string}-${string}-${string}-${string}`[] = ["aaaaaaaa-0000-4000-8000-000000000000", "bbbbbbbb-0000-4000-8000-000000000000"];
    vi.spyOn(crypto, "randomUUID").mockImplementation(() => present(draws.shift(), "a generated UUID"));
    expect(mintTeamId(new Set(["team-aaaaaaaa"]))).toBe("team-bbbbbbbb");
  });
});
