/**
 * Decides what a group of fields is, from plain descriptions of them. No DOM
 * here, so it runs in unit tests.
 */
import * as w from "./words";

export interface FieldInfo {
  /** Input type, lowercased; "" counts as text. */
  type: string;
  /** autocomplete tokens, lowercased. */
  autocomplete: string;
  /** name, id, placeholder, label and aria text, joined. */
  hints: string;
  inputmode: string;
  /** -1 when not set. */
  maxLength: number;
  /** Has been a password field at some point; reveal toggles turn them into text. */
  wasPassword: boolean;
  visible: boolean;
}

export interface GroupInfo {
  fields: FieldInfo[];
  /** Button labels, headings, form name and action, page title and path. */
  text: string;
}

export type Role = "username" | "current" | "new" | "confirm" | "otp" | "otp-digit";
export type GroupKind = "login" | "username" | "signup" | "change" | "otp";

export interface Classified {
  kind: GroupKind | null;
  roles: Array<Role | null>;
}

const TEXTLIKE = new Set(["", "text", "email", "tel", "number", "url"]);
const PERSONAL = /^(name|given-name|family-name|additional-name|nickname|organization|street-address|address-line\d|postal-code|country|bday|cc-.*|tel-.*|sex|url|photo)$/;

const tokens = (f: FieldInfo) => f.autocomplete.split(/\s+/);
const hint = (f: FieldInfo) => w.normalize(f.hints);

export function isPasswordField(f: FieldInfo): boolean {
  return f.type === "password" || f.wasPassword;
}

export function isTextField(f: FieldInfo): boolean {
  return TEXTLIKE.has(f.type) && !f.wasPassword;
}

/** How much a text field looks like a username. 0 means not at all. */
export function usernameScore(f: FieldInfo): number {
  if (!isTextField(f)) return 0;
  const ac = tokens(f);
  const h = hint(f);
  if (ac.includes("one-time-code") || w.has(w.SEARCH, h) || w.has(w.NEWSLETTER, h)) return 0;
  if (ac.includes("username")) return 5;
  if (ac.some((t) => PERSONAL.test(t))) return 0;
  if (ac.includes("email")) return 4;
  if (f.type === "email") return 4;
  if (w.has(w.EMAIL, h)) return 3;
  if (w.has(w.NOT_USERNAME, h) && !w.has(w.USERNAME, h)) return 0;
  if (w.has(w.USERNAME, h) && !w.has(w.OTP, h)) return f.type === "tel" ? 1 : 3;
  if (f.type === "tel" || f.type === "number") return 0;
  return 0.5;
}

export function otpScore(f: FieldInfo): number {
  if (!isTextField(f)) return 0;
  const ac = tokens(f);
  const h = hint(f);
  if (ac.includes("one-time-code")) return 5;
  if (w.has(w.NOT_OTP, h) || w.has(w.SEARCH, h)) return 0;
  const short = f.maxLength >= 4 && f.maxLength <= 10;
  const numeric = f.inputmode === "numeric" || f.inputmode === "decimal" || f.type === "tel" || f.type === "number";
  if (w.has(w.OTP, h) && !w.has(w.USERNAME, h)) return short || numeric ? 4 : 3;
  return 0;
}

function passwordRole(f: FieldInfo): Role | null {
  const ac = tokens(f);
  if (ac.includes("new-password")) {
    return w.has(w.CONFIRM, hint(f)) ? "confirm" : "new";
  }
  if (ac.includes("current-password")) return "current";
  const h = hint(f);
  if (w.has(w.CONFIRM, h)) return "confirm";
  if (w.has(w.CURRENT, h)) return "current";
  if (w.has(w.NEW, h)) return "new";
  return null;
}

/** Four or more single-character boxes in a row: a code split across fields. */
function digitRun(fields: FieldInfo[]): number[] {
  let run: number[] = [];
  let best: number[] = [];
  fields.forEach((f, i) => {
    if (isTextField(f) && f.visible && f.maxLength === 1) {
      run.push(i);
      if (run.length > best.length) best = [...run];
    } else {
      run = [];
    }
  });
  return best.length >= 4 && best.length <= 8 ? best : [];
}

export function classify(group: GroupInfo): Classified {
  const { fields } = group;
  const roles: Array<Role | null> = fields.map(() => null);
  const text = w.normalize(group.text);
  if (w.has(w.SEARCH, text) && !w.has(w.LOGIN, text) && !fields.some(isPasswordField)) return { kind: null, roles };

  const passwords = fields.map((f, i) => (isPasswordField(f) ? i : -1)).filter((i) => i >= 0);
  const shown = passwords.filter((i) => fields[i]!.visible);
  const used = shown.length > 0 ? shown : passwords;

  if (used.length > 0) {
    const kind = passwordGroup(fields, used, roles, text);
    const first = used[0]!;
    const user = bestUsername(fields, first, kind);
    if (user >= 0) roles[user] = "username";
    return { kind, roles };
  }

  const digits = digitRun(fields);
  if (digits.length) {
    for (const i of digits) roles[i] = "otp-digit";
    return { kind: "otp", roles };
  }

  const otp = pickBest(fields, (f) => (f.visible ? otpScore(f) : 0), 3);
  if (otp >= 0) {
    roles[otp] = "otp";
    return { kind: "otp", roles };
  }

  // A lone username, the first step of a two-step login.
  if (w.has(w.NEWSLETTER, text) || w.has(w.SIGNUP, text)) return { kind: null, roles };
  const visibleText = fields.filter((f) => f.visible && isTextField(f));
  if (visibleText.length === 0 || visibleText.length > 2) return { kind: null, roles };
  const user = pickBest(fields, (f) => (f.visible ? usernameScore(f) : 0), 3);
  if (user < 0) return { kind: null, roles };
  const strong = usernameScore(fields[user]!) >= 4 || w.has(w.LOGIN, text) || w.has(w.NEXT, text);
  if (!strong) return { kind: null, roles };
  roles[user] = "username";
  return { kind: "username", roles };
}

function passwordGroup(fields: FieldInfo[], used: number[], roles: Array<Role | null>, text: string): GroupKind {
  for (const i of used) roles[i] = passwordRole(fields[i]!);
  const unresolved = used.filter((i) => roles[i] === null);
  const signupText = w.has(w.SIGNUP, text) && !w.has(w.LOGIN, text);
  const changeText = w.has(w.CHANGE, text);

  if (used.length === 1) {
    if (unresolved.length) roles[used[0]!] = signupText || changeText ? "new" : "current";
  } else if (used.length === 2) {
    const [a, b] = used as [number, number];
    if (roles[a] === null && roles[b] === null) {
      roles[a] = changeText ? "current" : "new";
      roles[b] = changeText ? "new" : "confirm";
    } else if (roles[a] === null) {
      roles[a] = roles[b] === "current" ? "new" : roles[b] === "confirm" ? "new" : "current";
    } else if (roles[b] === null) {
      roles[b] = roles[a] === "current" ? "new" : "confirm";
    }
  } else {
    used.forEach((i, n) => {
      if (roles[i] === null) roles[i] = n === 0 ? "current" : n === 1 ? "new" : "confirm";
    });
  }

  const hasCurrent = used.some((i) => roles[i] === "current");
  const hasNew = used.some((i) => roles[i] === "new" || roles[i] === "confirm");
  if (hasCurrent && hasNew) return "change";
  if (hasNew) return changeText ? "change" : "signup";
  return "login";
}

/** The username belongs before the password; for signups it may be any visible email or username field. */
function bestUsername(fields: FieldInfo[], firstPassword: number, kind: GroupKind): number {
  let best = -1;
  let score = 0;
  fields.forEach((f, i) => {
    if (!isTextField(f)) return;
    if (!f.visible && !(kind === "change" && tokens(f).includes("username"))) return;
    let s = usernameScore(f);
    if (s <= 0) return;
    if (i < firstPassword) s += 0.5 + i / 1000;
    else if (kind === "login") s -= 2;
    if (s > score) {
      score = s;
      best = i;
    }
  });
  return score >= 0.5 ? best : -1;
}

function pickBest(fields: FieldInfo[], score: (f: FieldInfo) => number, min: number): number {
  let best = -1;
  let top = 0;
  fields.forEach((f, i) => {
    const s = score(f);
    if (s > top) {
      top = s;
      best = i;
    }
  });
  return top >= min ? best : -1;
}
