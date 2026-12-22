/** A keydown that composes: an input method's, or a dead key's. WebKit ends
 * a composition before it sends the key that ended it: that one says it is
 * not composing, and is told by its code, 229. */
export function composes(event: { isComposing?: boolean; keyCode?: number; key: string }): boolean {
  return event.isComposing === true || event.keyCode === 229 || event.key === "Dead";
}
