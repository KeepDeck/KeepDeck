import { describe, expect, it } from "vitest";
import type { ArgSpec } from "../../domain/commands";
import { unknownArgument } from "../../presentation/commandFailure";
import { validateArgs } from "./args";

const SPECS: ArgSpec[] = [
  { name: "project", type: "string", required: true, description: "target" },
  { name: "task", type: "string", description: "initial prompt" },
  { name: "submit", type: "boolean", description: "press enter" },
  { name: "count", type: "number", description: "how many" },
];

describe("validateArgs", () => {
  it("accepts a valid full and minimal call", () => {
    expect(
      validateArgs(SPECS, {
        project: "web",
        task: "fix header",
        submit: true,
        count: 2,
      }),
    ).toEqual([]);
    expect(validateArgs(SPECS, { project: "web" })).toEqual([]);
  });

  it("reports a missing required argument", () => {
    expect(validateArgs(SPECS, {})).toEqual([
      'missing required argument "project"',
    ]);
  });

  it("rejects unknown keys instead of ignoring them", () => {
    expect(validateArgs(SPECS, { project: "web", tsak: "typo" })).toEqual([
      unknownArgument,
    ]);
  });

  it("checks primitive types", () => {
    expect(validateArgs(SPECS, { project: 5 })).toEqual([
      'argument "project" must be a string',
    ]);
    expect(validateArgs(SPECS, { project: "web", submit: "yes" })).toEqual([
      'argument "submit" must be a boolean',
    ]);
  });

  it("collects several problems in one pass", () => {
    const errors = validateArgs(SPECS, { bogus: 1, submit: "yes" });
    expect(errors).toContain(unknownArgument);
    expect(errors).toContain('missing required argument "project"');
    expect(errors).toContain('argument "submit" must be a boolean');
  });
});
