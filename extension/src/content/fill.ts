/**
 * Sets values the way typing would, so React, Vue and Angular notice.
 *
 * This runs in the isolated world, where `el.value = x` calls the native
 * setter directly and skips React's value tracker on the page's wrapper of
 * the same node. The input event that follows then looks like a change to
 * React, and Vue and Angular read the new value from the event target.
 */

const keyEvent = (type: string) => new KeyboardEvent(type, { bubbles: true, composed: true, cancelable: true, key: "Unidentified" });

export function setValue(el: HTMLInputElement, value: string): void {
  el.focus({ preventScroll: true });
  el.dispatchEvent(keyEvent("keydown"));
  el.dispatchEvent(new InputEvent("beforeinput", { bubbles: true, composed: true, cancelable: true, inputType: "insertReplacementText" }));
  el.value = value;
  el.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, inputType: "insertReplacementText" }));
  el.dispatchEvent(keyEvent("keyup"));
  el.dispatchEvent(new Event("change", { bubbles: true }));
}

/** A code split across one-character boxes. */
export function setDigits(boxes: HTMLInputElement[], code: string): void {
  const chars = [...code];
  boxes.forEach((el, i) => setValue(el, chars[i] ?? ""));
  boxes.at(Math.min(chars.length, boxes.length) - 1)?.focus({ preventScroll: true });
}
