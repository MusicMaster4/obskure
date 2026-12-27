/**
 * Notices a submitted login, signup or password change and hands the typed
 * values straight to the service worker, which holds them until the submit
 * looks successful. Nothing is kept here.
 */
import type { ContentMessage } from "../shared/messages";
import { PASSWORD_MAX, USERNAME_MAX } from "../shared/messages";
import type { Field, Group } from "./scan";
import { looksVisible } from "./scan";

const BUTTONISH = 'button, input[type="submit"], input[type="button"], input[type="image"], [role="button"], a';
const REPEAT_MS = 1500;
const WATCH_MS = 10_000;

export interface CaptureDeps {
  groups(): Group[];
  send(m: ContentMessage): void;
}

const valueOf = (f: Field | undefined) => (f ? f.el.value : "");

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
    if (g) this.take(g);
  }

  private onClick(e: MouseEvent) {
    if (!e.isTrusted) return;
    const origin = e.composedPath()[0];
    if (!(origin instanceof Element)) return;
    const button = origin.closest(BUTTONISH);
    if (!button) return;
    const g = this.groupFor(button);
    if (!g || isRevealToggle(button, g)) return;
    this.take(g);
  }

  private onKey(e: KeyboardEvent) {
    if (!e.isTrusted || e.key !== "Enter" || e.isComposing) return;
    const target = e.composedPath()[0];
    if (!(target instanceof HTMLInputElement)) return;
    const g = this.deps.groups().find((x) => x.fields.some((f) => f.el === target));
    if (g) queueMicrotask(() => this.take(g));
  }

  private take(g: Group) {
    const now = performance.now();
    if (now - (this.lastAt.get(g.key) ?? -Infinity) < REPEAT_MS) return;
    const role = (r: Field["role"]) => g.fields.find((f) => f.role === r);
    const username = valueOf(role("username")).trim().slice(0, USERNAME_MAX);
    let password = "";
    let watch: HTMLInputElement | undefined;
    let kind: "login" | "signup" | "change" = "login";
    switch (g.kind) {
      case "login":
        password = valueOf(role("current"));
        watch = role("current")?.el;
        break;
      case "signup":
      case "change": {
        kind = g.kind;
        password = valueOf(role("new"));
        const confirm = role("confirm");
        if (confirm && confirm.el.value !== password) return;
        watch = role("new")?.el;
        break;
      }
      case "username":
        break;
      default:
        return;
    }
    // Typed on the site's own keypad: the field holds placeholders, not the password.
    if (watch?.readOnly) return;
    if (!password) {
      // A first step. It must not hold back the password step of the same form right after.
      if (username && (g.kind === "username" || g.kind === "login")) this.deps.send({ t: "username", username });
      return;
    }
    this.lastAt.set(g.key, now);
    if (password.length > PASSWORD_MAX) return;
    this.deps.send({ t: "captured", kind, username, password });
    password = "";
    if (watch) this.watch(watch);
  }

  /** Without a reload, success looks like the password field going away. */
  private watch(field: HTMLInputElement) {
    if (this.watching !== null) clearInterval(this.watching);
    const started = performance.now();
    this.watching = window.setInterval(() => {
      const gone = !field.isConnected || !looksVisible(field);
      if (gone) this.deps.send({ t: "success" });
      if (gone || performance.now() - started > WATCH_MS) {
        clearInterval(this.watching!);
        this.watching = null;
      }
    }, 250);
  }
}
