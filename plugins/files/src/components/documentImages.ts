import type { PluginFs } from "@keepdeck/plugin-api";

// A preview can contain thousands of tags. Share a read per source and
// bound both the in-flight host work and the retained base64 strings.
const MAX_SOURCES = 24;
const MAX_READS = 3;
const MAX_CHARS = 32 * 1024 * 1024;

type Listener = (data: string) => void;

interface ImageRead {
  listeners: Set<Listener>;
  started: boolean;
  data?: string;
}

export function documentImages(fs: PluginFs, path: string) {
  const reads = new Map<string, ImageRead>();
  let active = 0;
  let remaining = MAX_CHARS;
  let stopped = false;

  async function load(source: string, read: ImageRead) {
    active++;
    read.started = true;
    try {
      const data = await fs.readImage?.(path, source);
      if (!data || !/^data:image\/(?:png|jpeg|gif|webp);base64,/i.test(data)) return;
      // Stop requesting more payloads. A smaller in-flight result may still fit.
      if (data.length >= remaining) stopped = true;
      if (data.length > remaining) return;
      remaining -= data.length;
      read.data = data;
      for (const listener of read.listeners) listener(data);
    } catch {
      // The image is missing or outside the grant. Keep its description.
    } finally {
      active--;
      drain();
    }
  }

  function drain() {
    for (const [source, read] of reads) {
      if (active >= MAX_READS || stopped) break;
      if (!read.started && read.listeners.size) void load(source, read);
    }
  }

  return (source: string, listener: Listener) => {
    let read = reads.get(source);
    if (!read) {
      if (!fs.readImage || reads.size >= MAX_SOURCES) return;
      read = { listeners: new Set(), started: false };
      reads.set(source, read);
    }
    if (read.data) listener(read.data);
    const { listeners } = read;
    listeners.add(listener);
    drain();
    // A queued job with no remaining elements will never start.
    return () => { listeners.delete(listener); };
  };
}
