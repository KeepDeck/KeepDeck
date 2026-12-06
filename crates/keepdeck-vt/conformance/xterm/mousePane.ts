// xterm's real `CoreMouseService` on stubs of the two services it reads: a
// buffer service that gives the size, and a core service that keeps what the
// service sends, data (`triggerDataEvent`) apart from binary
// (`triggerBinaryEvent`, DEFAULT reports, one byte per char code).

import { CoreMouseService } from "common/services/CoreMouseService";
import type { IBufferService, ICoreService } from "common/services/Services";

import { hex, latin1Hex } from "../fixture";

export interface MousePane {
  mouse: CoreMouseService;
  /** What went to the PTY since the last take, as hex. */
  take(): string | null;
  /** Sends data as `triggerDataEvent` does. */
  send(data: string): void;
}

export function mousePane(cols: number, rows: number): MousePane {
  let sent = "";
  let anything = false;
  const bufferService = { cols, rows } as IBufferService;
  const coreService = {
    triggerDataEvent: (data: string) => {
      sent += hex(data);
      anything = true;
    },
    triggerBinaryEvent: (data: string) => {
      sent += latin1Hex(data);
      anything = true;
    },
  } as unknown as ICoreService;
  const mouse = new CoreMouseService(bufferService, coreService);
  return {
    mouse,
    take: () => {
      const taken = anything ? sent : null;
      sent = "";
      anything = false;
      return taken;
    },
    send: (data) => coreService.triggerDataEvent(data, true),
  };
}
