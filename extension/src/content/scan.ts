/**
 * Finds inputs in the document and in open shadow roots, groups them into
 * forms (a <form>, or the nearest container with a submit-like button) and
 * classifies each group.
 */
import { classify, type FieldInfo, type GroupKind, type Role } from "./classify";
import { normalize, LOGIN, NEXT, SIGNUP, CHANGE, has } from "./words";

export interface Field {
  el: HTMLInputElement;
  role: Role;
}

export interface Group {
  key: Element | Document | ShadowRoot;
  kind: GroupKind;
  fields: Field[];
  /** A signup sure enough to offer an address and a password by itself. */
  sure: boolean;
  /** Fields that take an email address: the main one first, then confirmations. */
  emails: HTMLInputElement[];
}

const SKIP_TYPES = new Set([
  "hidden", "submit", "button", "reset", "image", "checkbox", "radio", "file", "range", "color",
  "date", "datetime-local", "month", "week", "time", "search",
]);

const MAX_INPUTS = 400;
const MAX_DEPTH = 8;
const wasPassword = new WeakSet<HTMLInputElement>();

/** Every open shadow root under `root`, found by walking elements once. */
export function shadowRoots(root: Document | ShadowRoot | Element, out: ShadowRoot[] = []): ShadowRoot[] {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
  for (let n = walker.currentNode as Element | null; n; n = walker.nextNode() as Element | null) {
    const sr = (n as Element).shadowRoot;
    if (sr && sr.mode === "open") {
      out.push(sr);
      shadowRoots(sr, out);
    }
  }
  return out;
}

function inputsIn(roots: Array<Document | ShadowRoot>): HTMLInputElement[] {
  const out: HTMLInputElement[] = [];
  for (const r of roots) {
    for (const el of r.querySelectorAll("input")) {
      if (out.length >= MAX_INPUTS) return out;
      const type = (el.getAttribute("type") ?? "").toLowerCase();
      if (el.type === "password") wasPassword.add(el);
      if (SKIP_TYPES.has(type) || SKIP_TYPES.has(el.type)) continue;
      out.push(el);
    }
  }
  return out;
}

/** The parent in the flat tree, stepping out of shadow roots. */
export function parentOf(el: Element): Element | null {
  if (el.parentElement) return el.parentElement;
  const root = el.getRootNode();
  return root instanceof ShadowRoot ? root.host : null;
}

const BUTTONS = 'button, input[type="submit"], input[type="button"], [role="button"]';

export function looksLikeSubmit(b: Element): boolean {
  if ((b.getAttribute("type") ?? "").toLowerCase() === "submit") return true;
  const label = normalize(`${b.textContent ?? ""} ${b.getAttribute("aria-label") ?? ""} ${(b as HTMLInputElement).value ?? ""}`);
  return has(LOGIN, label) || has(NEXT, label) || has(SIGNUP, label) || has(CHANGE, label) || /\b(submit|save|salvar|guardar|enviar|send|ok|go)\b/.test(label);
}

/** A form, or the closest ancestor that holds a submit-like button, or the whole root. */
function groupKey(el: HTMLInputElement): Element | Document | ShadowRoot {
  if (el.form) return el.form;
  let n: Element | null = parentOf(el);
  for (let depth = 0; n && depth < MAX_DEPTH; depth += 1, n = parentOf(n)) {
    if (n === document.body || n === document.documentElement) break;
    for (const b of n.querySelectorAll(BUTTONS)) if (looksLikeSubmit(b)) return n;
  }
  return el.getRootNode() as Document | ShadowRoot;
}

function textOf(root: ParentNode, id: string | null): string {
  if (!id) return "";
  const parts = id.split(/\s+/).map((x) => {
    const holder = root as Document | ShadowRoot;
    return typeof holder.getElementById === "function" ? (holder.getElementById(x)?.textContent ?? "") : "";
  });
  return parts.join(" ");
}

/** Cheap visibility for classification. Fills use the strict check in visible.ts. */
export function looksVisible(el: HTMLElement): boolean {
  if (!el.isConnected || el.getClientRects().length === 0) return false;
  if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true })) return false;
  const r = el.getBoundingClientRect();
  return r.width >= 8 && r.height >= 8;
}

function describe(el: HTMLInputElement): FieldInfo {
  const root = el.getRootNode() as Document | ShadowRoot;
  const labels = el.labels ? [...el.labels].map((l) => l.textContent ?? "").join(" ") : "";
  const hints = [
    el.name,
    el.id,
    el.placeholder,
    labels,
    el.getAttribute("aria-label") ?? "",
    textOf(root, el.getAttribute("aria-labelledby")),
    el.title,
  ].join(" ");
  return {
    type: el.type.toLowerCase(),
    autocomplete: (el.getAttribute("autocomplete") ?? "").toLowerCase(),
    hints: hints.slice(0, 600),
    inputmode: (el.getAttribute("inputmode") ?? "").toLowerCase(),
    maxLength: el.maxLength,
    wasPassword: wasPassword.has(el),
    visible: looksVisible(el),
  };
}

function groupText(key: Element | Document | ShadowRoot): string {
  const parts: string[] = [document.title, location.pathname];
  const scope = key instanceof Document ? key.body : key;
  if (!scope) return parts.join(" ");
  if (key instanceof Element) {
    parts.push(key.id, key.getAttribute("name") ?? "", key.getAttribute("action") ?? "", key.getAttribute("aria-label") ?? "", String(key.className));
  }
  for (const b of scope.querySelectorAll(`${BUTTONS}, h1, h2, h3, legend`)) {
    parts.push((b.textContent ?? "").slice(0, 80), b.getAttribute("aria-label") ?? "", (b as HTMLInputElement).value ?? "");
    if (parts.length > 60) break;
  }
  return parts.join(" ").slice(0, 3000);
}

const labelOf = (b: Element) => `${b.textContent ?? ""} ${b.getAttribute("aria-label") ?? ""} ${(b as HTMLInputElement).value ?? ""}`.slice(0, 120);

const isSubmitType = (b: Element) =>
  b instanceof HTMLButtonElement ? b.type === "submit" : b instanceof HTMLInputElement && (b.type === "submit" || b.type === "image");

/**
 * What the group says about itself: its headings and its main button, its
 * checkboxes and links. A "Log in" toggle beside a signup form is not its main button.
 */
function ownText(key: Element | Document | ShadowRoot, heading: Element | null) {
  const scope = key instanceof Document ? key.body : key;
  const out = { own: "", checks: "", links: "", aside: false, main: false };
  if (!scope) return out;
  const own = [...scope.querySelectorAll("h1, h2, h3, legend")].slice(0, 6).map(labelOf);
  const buttons = [...scope.querySelectorAll(BUTTONS)].slice(0, 30);
  const main = buttons.find(isSubmitType) ?? buttons.find(looksLikeSubmit);
  if (main) own.push(labelOf(main));
  const checks: string[] = [];
  for (const c of scope.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')) {
    checks.push([...(c.labels ?? [])].map((l) => l.textContent ?? "").join(" "), c.getAttribute("aria-label") ?? "", c.name);
    if (checks.length > 12) break;
  }
  const links = [...scope.querySelectorAll("a")].slice(0, 20).map(labelOf);
  out.own = own.join(" ").slice(0, 1500);
  out.checks = checks.join(" ").slice(0, 1500);
  out.links = links.join(" ").slice(0, 1500);
  out.aside = key instanceof Element && key.closest("footer, nav, aside, [role=contentinfo], [role=navigation]") !== null;
  out.main = key instanceof Element && (key.closest("dialog, [role=dialog], [aria-modal=true]") !== null || (heading !== null && key.contains(heading)));
  return out;
}

function pageText(): string {
  return `${document.title} ${location.pathname} ${document.querySelector("h1")?.textContent ?? ""}`.slice(0, 600);
}

/**
 * Which inputs can be seen, as a string. A modal shown by a class or a style
 * change causes no mutation we watch, so the tick compares this instead.
 */
export function shownInputs(roots: ShadowRoot[]): string {
  let out = "";
  for (const el of inputsIn([document, ...roots.filter((r) => r.host.isConnected)])) out += el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) ? "1" : "0";
  return out;
}

/** `roots` are the open shadow roots to look in besides the document. */
export function scan(roots: ShadowRoot[]): Group[] {
  const inputs = inputsIn([document, ...roots.filter((r) => r.host.isConnected)]);
  const byKey = new Map<Element | Document | ShadowRoot, HTMLInputElement[]>();
  for (const el of inputs) {
    const key = groupKey(el);
    const list = byKey.get(key);
    if (list) list.push(el);
    else byKey.set(key, [el]);
  }
  const groups: Group[] = [];
  const page = pageText();
  const heading = document.querySelector("h1");
  for (const [key, els] of byKey) {
    const textarea = key instanceof Element && [...key.querySelectorAll("textarea")].some(looksVisible);
    const { kind, roles, sure, emails } = classify({ fields: els.map(describe), text: groupText(key), textarea, page, ...ownText(key, heading) });
    if (!kind) continue;
    const fields = els.flatMap((el, i) => (roles[i] ? [{ el, role: roles[i]! }] : []));
    if (fields.length) groups.push({ key, kind, fields, sure, emails: emails.map((i) => els[i]!) });
  }
  return groups;
}
