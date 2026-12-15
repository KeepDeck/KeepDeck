/** A pointer event of `type` that bubbles and can be cancelled: the primary
 * pointer 1, its left button, no button held, at (0, 0), no ⌥ — each field
 * as `init` says, if it says. Every test of a pointer drag makes its events
 * here. */
export function pointerEvent(
  type: string,
  init: Partial<Pick<PointerEvent, "altKey" | "button" | "buttons" | "clientX" | "clientY" | "isPrimary" | "pointerId">> = {},
): PointerEvent {
  const event = new PointerEvent(type, { bubbles: true, cancelable: true });
  Object.defineProperties(event, {
    altKey: { value: init.altKey ?? false },
    button: { value: init.button ?? 0 },
    buttons: { value: init.buttons ?? 0 },
    clientX: { value: init.clientX ?? 0 },
    clientY: { value: init.clientY ?? 0 },
    isPrimary: { value: init.isPrimary ?? true },
    pointerId: { value: init.pointerId ?? 1 },
  });
  return event;
}
