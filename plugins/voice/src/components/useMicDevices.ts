import { useCallback, useEffect, useRef, useState } from "react";
import type { PluginContext, SpeechDevice } from "@keepdeck/plugin-api";
import { errorMessage } from "@keepdeck/plugin-api";

/** The connected microphones, read when the picker mounts and on `refresh`
 * (decision №1: on request — nothing watches in the background). */
export function useMicDevices(ctx: PluginContext): {
  devices: SpeechDevice[];
  error: string | null;
  refresh(): void;
} {
  const [devices, setDevices] = useState<SpeechDevice[]>([]);
  const [error, setError] = useState<string | null>(null);
  const request = useRef<object | null>(null);
  const refresh = useCallback(() => {
    const current = {};
    request.current = current;
    ctx.services.speech
      .devices()
      .then((list) => {
        if (request.current !== current) return;
        setDevices(list);
        setError(null);
      })
      .catch((e: unknown) => {
        if (request.current === current) setError(errorMessage(e));
      });
  }, [ctx]);
  useEffect(() => {
    refresh();
    return () => { request.current = null; };
  }, [refresh]);
  return { devices, error, refresh };
}
