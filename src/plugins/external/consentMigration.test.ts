import type { Capability } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import { describe, expect, it } from "vitest";
import { hydrateSettings, serializeSettings } from "../../domain/settings";
import { NO_PERMISSIONS } from "../capabilities/permissions";
import { capabilityFingerprint } from "./consent";

/** Consent given before projects, read against the gate's own fingerprint of
 * the updated manifest. */

const fingerprint = (capabilities: Capability[]) =>
  capabilityFingerprint(
    { id: "dev.sample", name: "Sample", version: "1.0.0", minApiVersion: 114, category: "deck", capabilities, contributes: {} },
    NO_PERMISSIONS,
  );

const stored = (consented: Record<string, string>) =>
  JSON.stringify({ version: 32, minVersion: 1, plugins: { consented } });

const receipts = (json: string) => hydrateSettings(json)?.doc.settings.plugins.consented;

describe("consent receipts from before projects", () => {
  it("consent to the same access under the project names, on every open", () => {
    const json = stored({
      "dev.sample": JSON.stringify([
        "category:deck",
        "commands:team.add,workspace.list",
        "exec:workspace,workspace.list",
        "fs:workspace",
        "fsWrite:~/workspace",
        "git:workspace",
      ]),
    });
    const updated = fingerprint([
      { kind: "commands", execute: ["team.add", "project.list"] },
      { kind: "exec", commands: ["workspace.list", "workspace"] },
      { kind: "fs", scope: "project" },
      { kind: "fsWrite", paths: ["~/workspace"] },
      { kind: "git", scope: "project" },
    ]);

    expect(receipts(json)).toEqual({ "dev.sample": updated });
    const saved = serializeSettings(present(hydrateSettings(json), "settings read").doc);
    expect(receipts(saved)).toEqual({ "dev.sample": updated });
  });

  it("are dropped where they already named a project command", () => {
    // Before projects that was a plugin's own namespace, not the host's.
    const json = stored({ "dev.sample": JSON.stringify(["category:deck", "commands:project.*"]) });
    expect(receipts(json)).toEqual({});
  });
});
