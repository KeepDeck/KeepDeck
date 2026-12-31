import { expect, it } from "vitest";
import { chooseSync, defaultSync, readSyncSettings } from "./syncModel";

it("replaces a saved address only for the chosen direction and rejects secrets from stored settings", () => {
  const option = { remote: "origin", address: "https://example.test/a", access: "systemCredentials",
    intentId: "grant", reason: "chooseAccess", primary: false, reference: null } as const;
  const fetch = chooseSync(defaultSync, { kind: "fetch", option });
  const both = chooseSync(fetch, { kind: "push", option });
  const changed = chooseSync(both, { kind: "push", option: { ...option, address: "git@example.test:a", access: "sshAgent" } });
  const secrets = ["https://user:secret@example.test/a", "ssh://key:secret@example.test/a", "https://example.test/a?token=secret"];
  const stored = readSyncSettings([["root", { ...changed, access: [
    ...(changed.access ?? []), ...secrets.map(address => ({ ...option, direction: "fetch", address })),
  ] }]]);
  expect(stored.get("root")?.access).toEqual([
    { direction: "fetch", remote: "origin", address: option.address, access: "systemCredentials" },
    { direction: "push", remote: "origin", address: "git@example.test:a", access: "sshAgent" },
  ]);
});
