import { describe, expect, it, vi } from "vitest";
import {
  COMPANION_DESCRIPTOR,
  MCP_DESCRIPTOR,
  SETUP_VERSION,
} from "./companion";
import { combineInstallations, createKimiCompanionFleet } from "./fleet";
import type {
  KimiCompanionDescriptor,
  KimiCompanionInstallation,
  KimiCompanionManager,
} from "./manager";

const healthy = (version: string): KimiCompanionInstallation => ({
  version,
  enabled: true,
  healthy: true,
  owned: true,
  scriptsCurrent: true,
});

/** A member that answers with whatever it is given, and records what it was
 * asked to install from. */
function member(
  descriptor: KimiCompanionDescriptor,
  installed: KimiCompanionInstallation | null,
) {
  const manager: KimiCompanionManager = {
    inspect: vi.fn(async () => installed),
    configure: vi.fn(async () => installed ?? healthy(descriptor.version)),
    remove: vi.fn(async () => null),
    dispose: vi.fn(async () => {}),
  };
  return { descriptor, manager };
}

describe("combineInstallations", () => {
  it("calls a half-installed setup NOT INSTALLED", () => {
    // Not a lesser version of a working setup — a setup with one capability
    // silently absent. The honest thing to offer for it is "Configure".
    expect(
      combineInstallations([
        { expected: "1.6.0", installation: healthy("1.6.0") },
        { expected: "1.0.0", installation: null },
      ]),
    ).toBeNull();
    expect(combineInstallations([])).toBeNull();
  });

  it("reports the setup as current only when EVERY member is at its own version", () => {
    // The companions version independently, so no single manifest version
    // stands for the setup. Current is the shipped marker; anything else is
    // null, which the controller reads as out of date.
    expect(
      combineInstallations([
        { expected: "1.6.0", installation: healthy("1.6.0") },
        { expected: "1.0.0", installation: healthy("1.0.0") },
      ])?.version,
    ).toBe(SETUP_VERSION);
    expect(
      combineInstallations([
        { expected: "1.6.0", installation: healthy("1.6.0") },
        { expected: "1.0.0", installation: healthy("0.9.0") },
      ])?.version,
    ).toBeNull();
  });

  it("is not current when a member's installed scripts drifted from the shipped bytes", () => {
    // The 1.6.0 lie: Kimi reports the expected version while the installed
    // hooks still speak a protocol the deck no longer reads. Only the
    // scripts verdict tells that setup from a working one, so it alone must
    // be enough to unsettle "current" — and to carry scriptsCurrent=false
    // to the controller's outdated path.
    const drifted: KimiCompanionInstallation = {
      ...healthy("1.6.0"),
      scriptsCurrent: false,
    };
    const combined = combineInstallations([
      { expected: "1.6.0", installation: drifted },
      { expected: "1.0.0", installation: healthy("1.0.0") },
    ]);
    expect(combined?.version).toBeNull();
    expect(combined?.scriptsCurrent).toBe(false);
  });

  it("is only as good as its weakest member", () => {
    // One disabled or broken companion takes its own capability down with
    // it, and a summary that averaged that away would leave the person
    // looking at "configured" while half of it does nothing.
    const combined = combineInstallations([
      { expected: "1.6.0", installation: healthy("1.6.0") },
      { expected: "1.0.0", installation: { ...healthy("1.0.0"), enabled: false } },
    ]);
    expect(combined).toMatchObject({ enabled: false, healthy: true, owned: true });
    const broken = combineInstallations([
      { expected: "1.6.0", installation: { ...healthy("1.6.0"), owned: false } },
      { expected: "1.0.0", installation: healthy("1.0.0") },
    ]);
    expect(broken).toMatchObject({ owned: false });
  });
});

describe("createKimiCompanionFleet", () => {
  it("installs each companion from its own folder under the resources root", () => {
    // The caller names the root that holds them all; having it name one
    // directory is what would force this to be two buttons.
    const reporter = member(COMPANION_DESCRIPTOR, healthy(COMPANION_DESCRIPTOR.version));
    const mcp = member(MCP_DESCRIPTOR, healthy(MCP_DESCRIPTOR.version));
    const fleet = createKimiCompanionFleet([reporter, mcp]);

    return fleet.configure("/app/resources").then((installed) => {
      expect(reporter.manager.configure).toHaveBeenCalledWith(
        `/app/resources/${COMPANION_DESCRIPTOR.resourceDirectoryName}`,
      );
      expect(mcp.manager.configure).toHaveBeenCalledWith(
        `/app/resources/${MCP_DESCRIPTOR.resourceDirectoryName}`,
      );
      expect(installed.version).toBe(SETUP_VERSION);
    });
  });

  it("tolerates a trailing separator on the root rather than doubling it", async () => {
    const mcp = member(MCP_DESCRIPTOR, healthy(MCP_DESCRIPTOR.version));
    await createKimiCompanionFleet([mcp]).configure("/app/resources/");
    expect(mcp.manager.configure).toHaveBeenCalledWith(
      `/app/resources/${MCP_DESCRIPTOR.resourceDirectoryName}`,
    );
  });

  it("disposes ONCE, because every member holds the same setup server", async () => {
    // Disposing per member would tear the server down under the ones still
    // using it.
    const reporter = member(COMPANION_DESCRIPTOR, null);
    const mcp = member(MCP_DESCRIPTOR, null);
    await createKimiCompanionFleet([reporter, mcp]).dispose();
    expect(reporter.manager.dispose).toHaveBeenCalledTimes(1);
    expect(mcp.manager.dispose).not.toHaveBeenCalled();
  });

  describe("with a companion an earlier build installed and this one dropped", () => {
    const current = () => member(COMPANION_DESCRIPTOR, healthy(COMPANION_DESCRIPTOR.version));
    const dropped = (installed: KimiCompanionInstallation | null) => member(MCP_DESCRIPTOR, installed).manager;

    it("is out of date while kimi still holds it, and takes it out when configured", async () => {
      const left = dropped(healthy("1.0.0"));
      const fleet = createKimiCompanionFleet([current()], [left]);
      // Null is what the controller refreshes without asking.
      expect((await fleet.inspect())?.version).toBeNull();
      expect((await fleet.configure("/app/resources")).version).toBe(SETUP_VERSION);
      expect(left.remove).toHaveBeenCalledTimes(1);
    });

    it("takes it out with the rest when the setup is removed", async () => {
      const left = dropped(healthy("1.0.0"));
      await createKimiCompanionFleet([current()], [left]).remove();
      expect(left.remove).toHaveBeenCalledTimes(1);
    });

    it("is current once it is gone, and leaves a stranger's plugin of that id alone", async () => {
      for (const left of [dropped(null), dropped({ ...healthy("9.0.0"), owned: false })]) {
        const fleet = createKimiCompanionFleet([current()], [left]);
        expect((await fleet.inspect())?.version).toBe(SETUP_VERSION);
        await fleet.configure("/app/resources");
        await fleet.remove();
        expect(left.remove).not.toHaveBeenCalled();
      }
    });

    it("stays not configured when nothing else is installed", async () => {
      const fleet = createKimiCompanionFleet([member(COMPANION_DESCRIPTOR, null)], [dropped(healthy("1.0.0"))]);
      expect(await fleet.inspect()).toBeNull();
    });
  });
});
