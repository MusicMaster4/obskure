/**
 * Notices a submitted login, signup or password change and hands the typed
 * values straight to the service worker, which holds them until the submit
 * looks successful. Nothing is kept here.
 *
 * Only real submits count, and only values the person typed or we filled: a
 * page script can neither submit for the person nor slip in a password.
 */
import type { ContentMessage, FormKind } from "../shared/messages";
import { PASSWORD_MAX, USERNAME_MAX } from "../shared/messages";
import { errorCount, formAgain } from "./outcome";
import type { Field, Group } from "./scan";
import { looksLikeSubmit, looksVisible } from "./scan";
import { typedByPerson, usernameOk } from "./typed";
import { has, normalize, NOT_SUBMIT } from "./words";

const BUTTONISH = 'button, input[type="submit"], input[type="button"], input[type="image"], [role="button"], a';
const REPEAT_MS = 1500;
const WATCH_MS = 10_000;
const TICK_MS = 250;
/** After the password field goes, the time the page gets to draw what replaces it. */
const REDRAW_MS = 500;

export interface CaptureDeps {
  groups(): Group[];
  send(m: ContentMessage): void;
}

/**
 * A show-password or clear button drawn on a field's own row is not a submit.
 * Judged by where it is: a step container may hold both a field and its Next button.
 */
function isRevealToggle(button: Element, g: Group): boolean {
  const b = button.getBoundingClientRect();
  if (b.width > 80) return false;
  return g.fields.some((f) => {
    const r = f.el.getBoundingClientRect();
    return b.top < r.bottom && b.bottom > r.top && b.left < r.right + 8 && b.right > r.left;
  });
}

const labelOf = (b: Element) => normalize(`${b.textContent ?? ""} ${b.getAttribute("aria-label") ?? ""} ${(b as HTMLInputElement).value ?? ""}`);

function isSubmitButton(b: Element): boolean {
  if (b instanceof HTMLButtonElement) return b.type === "submit" && b.form !== null;
  return b instanceof HTMLInputElement && (b.type === "submit" || b.type === "image");
}

export class Capture {
  private lastAt = new WeakMap<Group["key"], number>();
  private watching: number | null = null;

  constructor(private readonly deps: CaptureDeps) {
    document.addEventListener("submit", (e) => this.onSubmit(e), true);
    window.addEventListener("click", (e) => this.onClick(e), true);
    window.addEventListener("keydown", (e) => this.onKey(e), true);
  }

  /** Submit events do not leave shadow roots, so each open root gets its own listener. */
  watchRoot(root: ShadowRoot): void {
    root.addEventListener("submit", (e) => this.onSubmit(e), true);
  }

  private groupFor(node: Node): Group | undefined {
    const groups = this.deps.groups();
    return (
      groups.find((g) => g.key instanceof Element && g.key.contains(node)) ??
      groups.find((g) => !(g.key instanceof Element) && node.getRootNode() === g.key)
    );
  }

  private onSubmit(e: Event) {
    // Script-made submit events are ignored; real clicks and Enter are caught on their own.
    if (!e.isTrusted) return;
    const form = e.composedPath()[0];
    if (!(form instanceof HTMLFormElement)) return;
    const g = this.deps.groups().find((x) => x.key === form);
    if (g) this.take(g, true);
  }

  private onClick(e: MouseEvent) {
    if (!e.isTrusted) return;
    const origin = e.composedPath()[0];
    if (!(origin instanceof Element)) return;
    const button = origin.closest(BUTTONISH);
    if (!button) return;
    const g = this.groupFor(button);
    if (!g || isRevealToggle(button, g) || has(NOT_SUBMIT, labelOf(button))) return;
    const looks = isSubmitButton(button) || looksLikeSubmit(button);
    // A link is a submit only when it says so.
    if (button instanceof HTMLAnchorElement && !looks) return;
    this.take(g, looks);
  }

  private onKey(e: KeyboardEvent) {
    if (!e.isTrusted || e.key !== "Enter" || e.isComposing) return;
    const target = e.composedPath()[0];
    if (!(target instanceof HTMLInputElement)) return;
    const g = this.deps.groups().find((x) => x.fields.some((f) => f.el === target));
    if (g) queueMicrotask(() => this.take(g, true));
  }

  private take(g: Group, sure: boolean) {
    const now = performance.now();
    if (now - (this.lastAt.get(g.key) ?? -Infinity) < REPEAT_MS) return;
    const role = (r: Field["role"]) => g.fields.find((f) => f.role === r);
    const user = role("username")?.el;
    const username = user && usernameOk(user) ? user.value.trim().slice(0, USERNAME_MAX) : "";
    let watch: HTMLInputElement | undefined;
    let kind: FormKind = "login";
    switch (g.kind) {
      case "login":
        watch = role("current")?.el;
        break;
      case "signup":
      case "change": {
        kind = g.kind;
        watch = role("new")?.el;
        const confirm = role("confirm");
        if (watch && confirm && confirm.el.value !== watch.value) return;
        break;
      }
      case "username":
        break;
      default:
        return;
    }
    // Typed on the site's own keypad: the field holds placeholders, not the password.
    if (watch?.readOnly) return;
    let password = watch?.value ?? "";
    if (!password) {
      // A first step. It must not hold back the password step of the same form right after.
      if (username && g.kind !== "change") this.deps.send({ t: "username", username });
      return;
    }
    // Set by a page script: not the person's password.
    if (!watch || !typedByPerson(watch)) return;
    this.lastAt.set(g.key, now);
    if (password.length > PASSWORD_MAX) return;
    this.deps.send({ t: "captured", kind, username, password, sure });
    password = "";
    this.watch(g, watch, kind);
  }

  /** Without a reload, success looks like the password field going away with no error and no form like it in its place. */
  private watch(g: Group, field: HTMLInputElement, kind: FormKind) {
    if (this.watching !== null) clearInterval(this.watching);
    const before = errorCount(g.key);
    const started = performance.now();
    let goneAt = 0;
    const stop = () => {
      clearInterval(this.watching!);
      this.watching = null;
    };
    this.watching = window.setInterval(() => {
      const now = performance.now();
      if (errorCount(g.key) > before) {
        this.deps.send({ t: "failed" });
        return stop();
      }
      if (!field.isConnected || !looksVisible(field)) {
        goneAt ||= now;
        if (now - goneAt < REDRAW_MS) return;
        this.deps.send({ t: formAgain(this.deps.groups(), kind) ? "failed" : "success" });
        return stop();
      }
      goneAt = 0;
      if (now - started > WATCH_MS) stop();
    }, TICK_MS);
  }
}
