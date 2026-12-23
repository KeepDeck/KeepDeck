import { useState } from "react";
import { createOneSend } from "./oneSend";

/** One send at a time (`createOneSend`), for as long as what it is sent from
 * is up; `sending` shows the control busy. */
export function useOneSend() {
  const [sending, setSending] = useState(false);
  const [one] = useState(() => createOneSend(setSending));
  return { sending, send: one.send };
}
