/**
 * Whether a submit failed, as far as the page shows it: an error near the
 * form, a field marked invalid, or the same kind of form back in its place.
 * When in doubt the worker asks instead of saving.
 */
import { looksVisible } from "./scan";
import type { Group } from "./scan";

const ERRORS = '[role="alert"], [aria-live="assertive"], [class*="error" i], [id*="error" i], [class*="invalid" i], [class*="danger" i]';
const MAX = 60;

const hasText = (el: Element) => (el.textContent ?? "").trim().length > 1;

/** Errors and invalid fields shown in or right around `scope`, and alerts anywhere. */
export function errorCount(scope: Element | Document | ShadowRoot): number {
  const near = scope instanceof Element ? (scope.parentElement ?? scope) : scope;
  let n = 0;
  let seen = 0;
  for (const el of near.querySelectorAll<HTMLElement>(ERRORS)) {
    if (++seen > MAX) break;
    if (hasText(el) && looksVisible(el)) n += 1;
  }
  for (const el of near.querySelectorAll<HTMLInputElement>('input[aria-invalid="true"]')) if (looksVisible(el)) n += 1;
  if (near !== document) {
    for (const el of document.querySelectorAll<HTMLElement>('[role="alert"]')) if (!near.contains(el) && hasText(el) && looksVisible(el)) n += 1;
  }
  return n;
}

/** A form of the same kind with a visible password field: the page asks again. */
export function formAgain(groups: Group[], kind: Group["kind"]): boolean {
  return groups.some(
    (g) => g.kind === kind && g.fields.some((f) => (f.role === "current" || f.role === "new") && f.el.isConnected && looksVisible(f.el)),
  );
}
