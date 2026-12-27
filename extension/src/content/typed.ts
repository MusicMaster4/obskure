/**
 * Which field values came from the person or from us. A page script can set
 * any value it likes; only what was typed, pasted or filled by us is ever
 * offered for saving.
 */

const values = new WeakMap<HTMLInputElement, string>();

/** Input events cross open shadow roots, so one listener on the window sees them all. */
export function watchTyping(): void {
  window.addEventListener(
    "input",
    (e) => {
      if (!e.isTrusted) return;
      const el = e.composedPath()[0];
      if (el instanceof HTMLInputElement) values.set(el, el.value);
    },
    true,
  );
}

export function noteFilled(el: HTMLInputElement, value: string): void {
  values.set(el, value);
}

/** The person typed in it, or we filled it, at some point. */
export function touched(el: HTMLInputElement): boolean {
  return values.has(el);
}

/** The value now is the one the person typed or we filled. */
export function typedByPerson(el: HTMLInputElement): boolean {
  return values.get(el) === el.value;
}

/**
 * A username may also be what the site put there itself, or what it made of
 * what was typed (trimmed, lowercased). Only the password has to be exact.
 */
export function usernameOk(el: HTMLInputElement): boolean {
  return values.has(el) || el.value === el.defaultValue;
}
