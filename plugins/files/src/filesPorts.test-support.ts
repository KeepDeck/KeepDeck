import type { PluginFs } from "@keepdeck/plugin-api";
import type { FilesPorts } from "./runtime";

const unfaked = (what: string) => new Error(`${what}: not faked in this test`);

/** An fs that answers nothing: a call a test did not fake rejects loudly,
 * where an absent method would be a bare "is not a function". Spread the
 * methods a test does fake over it. */
export function fsOf(fake: Partial<PluginFs> = {}): PluginFs {
  const read = fake.readFile;
  return {
    readDir: async (): Promise<never> => {
      throw unfaked("fs.readDir");
    },
    readFile: async (): Promise<never> => {
      throw unfaked("fs.readFile");
    },
    watch: (): never => {
      throw unfaked("fs.watch");
    },
    ...(read && {
      async preview(path: string) {
        const file = await read(path);
        return { file, kind: file.isBinary ? "binary" as const : "text" as const, render: async (): Promise<never> => {
          throw unfaked("fs.preview.render");
        } };
      },
    }),
    ...fake,
  };
}

type Overrides = Partial<Omit<FilesPorts, "services">> & { services?: Partial<FilesPorts["services"]> };

/** Override only the ports a test exercises. Unspecified services refuse. */
export function inertPorts({ services, ...over }: Overrides = {}): FilesPorts {
  return {
    ui: {
      registerView: () => ({ dispose: () => {} }),
      registerOverlay: () => ({ dispose: () => {} }),
      setOverlayCovers: () => {},
    },
    settings: {
      registerSection: () => ({ dispose: () => {} }),
      read: async () => ({}),
      onChange: () => ({ dispose: () => {} }),
    },
    openers: { register: () => ({ dispose: () => {} }) },
    services: {
      fs: fsOf(),
      clipboard: {
        writeText: async (): Promise<never> => {
          throw unfaked("clipboard.writeText");
        },
      },
      opener: {
        openUrl: async (): Promise<never> => {
          throw unfaked("opener.openUrl");
        },
        openPath: async (): Promise<never> => {
          throw unfaked("opener.openPath");
        },
      },
      ...services,
    },
    log: { info: () => {}, warn: () => {}, error: () => {} },
    ...over,
  };
}
