/**
 * How long a generated password may be and whether it may hold symbols, from
 * what the field declares: minlength, maxlength, passwordrules, pattern, and
 * rules written next to it when they are easy to read.
 */
import { GEN_MAX, GEN_MIN } from "../shared/messages";
import { NO_SYMBOLS, normalize, has } from "./words";

export interface Limits {
  length: number;
  symbols: boolean;
}

export interface Declared {
  /** -1 when not set, as the DOM reports it. */
  minLength: number;
  maxLength: number;
  /** The passwordrules attribute. */
  rules: string;
  pattern: string;
  /** Text around the field. */
  text: string;
}

export const DEFAULT_LENGTH = 20;
const SYMBOLS = "!#$%&*-_@";

const clamp = (n: number) => Math.min(GEN_MAX, Math.max(GEN_MIN, n));

interface Range {
  min?: number;
  max?: number;
  symbols?: boolean;
}

/** passwordrules: "minlength: 8; maxlength: 16; required: lower; allowed: [-_]" */
export function parseRules(rules: string): Range {
  const out: Range = {};
  const classes: string[] = [];
  for (const part of rules.split(";")) {
    const i = part.indexOf(":");
    if (i < 0) continue;
    const name = part.slice(0, i).trim().toLowerCase();
    const value = part.slice(i + 1).trim().toLowerCase();
    const n = Number.parseInt(value, 10);
    if (name === "minlength" && n > 0) out.min = n;
    else if (name === "maxlength" && n > 0) out.max = n;
    else if (name === "required" || name === "allowed") classes.push(...value.split(","));
  }
  if (classes.length) {
    out.symbols = classes.some((c) => {
      const t = c.trim();
      if (t === "special" || t === "ascii-printable" || t === "unicode") return true;
      return t.startsWith("[") && /[^a-z0-9[\]]/i.test(t);
    });
  }
  return out;
}

const NUMBER_WORDS = "(?:characters?|chars?|caracteres?|zeichen|caract\\w*)";

/** Rules written for people: "8 to 16 characters", "at most 12 characters", "no symbols". */
export function parseText(raw: string): Range {
  const text = normalize(raw);
  const out: Range = {};
  const span = new RegExp(`(?:^| )(\\d{1,3}) (?:to |a |and |e |y |bis |et |)(\\d{1,3}) ${NUMBER_WORDS}`).exec(text);
  if (span) {
    out.min = Number(span[1]);
    out.max = Number(span[2]);
  }
  const most = new RegExp(`(?:up to|at most|maximum(?: of)?|max|no more than|ate|hasta|maximo(?: de)?|hochstens|maximal) (\\d{1,3}) ${NUMBER_WORDS}`).exec(text);
  if (most) out.max = Number(most[1]);
  const least = new RegExp(`(?:at least|minimum(?: of)?|min|pelo menos|no minimo|minimo(?: de)?|al menos|mindestens|au moins) (\\d{1,3}) ${NUMBER_WORDS}`).exec(text);
  if (least) out.min = Number(least[1]);
  if (has(NO_SYMBOLS, text)) out.symbols = false;
  return out;
}

function compile(pattern: string): RegExp | null {
  for (const flags of ["v", "u"]) {
    try {
      return new RegExp(`^(?:${pattern})$`, flags);
    } catch {
      // Try the older flag, then give up on the pattern.
    }
  }
  return null;
}

function sample(length: number, symbols: boolean): string {
  const base = "aB3cD4eF5gH6jK7mN8pQ9rS2tU";
  let s = "";
  while (s.length < length) s += base;
  s = s.slice(0, length);
  if (!symbols) return s;
  const chars = [...s];
  for (let i = 0; i < SYMBOLS.length && i * 3 + 1 < chars.length; i += 1) chars[i * 3 + 1] = SYMBOLS[i]!;
  return chars.join("");
}

/** The nearest length the pattern accepts, and whether it takes symbols there. Null when it takes nothing we can make. */
export function fitPattern(pattern: string, want: number, symbols: boolean): Limits | null {
  const re = compile(pattern);
  if (!re) return null;
  const order = [want];
  for (let d = 1; d <= GEN_MAX; d += 1) order.push(want - d, want + d);
  for (const n of order) {
    if (n < GEN_MIN || n > GEN_MAX) continue;
    if (symbols && re.test(sample(n, true))) return { length: n, symbols: true };
    if (re.test(sample(n, false))) return { length: n, symbols: false };
    if (!symbols && re.test(sample(n, true))) return { length: n, symbols: true };
  }
  return null;
}

export function limitsFrom(d: Declared): Limits {
  const rules = parseRules(d.rules);
  const text = parseText(d.text);
  let min = Math.max(d.minLength > 0 ? d.minLength : 0, rules.min ?? 0, text.min && text.min > DEFAULT_LENGTH ? text.min : 0);
  const maxes = [d.maxLength > 0 ? d.maxLength : GEN_MAX, rules.max ?? GEN_MAX, text.max ?? GEN_MAX];
  const max = Math.min(...maxes);
  if (min > max) min = max;
  const length = clamp(Math.min(max, Math.max(min, DEFAULT_LENGTH)));
  const symbols = rules.symbols ?? text.symbols ?? true;
  if (!d.pattern) return { length, symbols };
  return fitPattern(d.pattern, length, symbols) ?? { length, symbols };
}

const MAX_TEXT = 1500;

/** The words around a field: what aria-describedby points to, then its nearest containers. */
function textNear(el: HTMLInputElement): string {
  const root = el.getRootNode() as Document | ShadowRoot;
  const parts: string[] = [];
  for (const id of (el.getAttribute("aria-describedby") ?? "").split(/\s+/).filter(Boolean)) {
    parts.push(root.getElementById?.(id)?.textContent ?? "");
  }
  let n: Element | null = el.parentElement;
  for (let i = 0; n && i < 2; i += 1, n = n.parentElement) {
    const t = n.textContent ?? "";
    if (t.length > MAX_TEXT) break;
    parts.push(t);
  }
  return parts.join(" ").slice(0, MAX_TEXT * 2);
}

export function limitsOf(el: HTMLInputElement): Limits {
  return limitsFrom({
    minLength: el.minLength,
    maxLength: el.maxLength,
    rules: el.getAttribute("passwordrules") ?? "",
    pattern: el.getAttribute("pattern") ?? "",
    text: textNear(el),
  });
}
