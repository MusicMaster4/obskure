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
  /** A visible textarea in the form, as comment and profile forms have and login forms never do. */
  textarea?: boolean;
  /** Labels of the group's submit buttons and its own headings, without the page around it. */
  own?: string;
  /** Page title, path and main heading. */
  page?: string;
  /** Labels of the group's checkboxes. */
  checks?: string;
  /** Text of the group's links. */
  links?: string;
  /** Inside a footer, nav or aside, where newsletter boxes live. */
  aside?: boolean;
  /** Holds the page's main heading, or sits in a dialog: what the page is about, not a box beside it. */
  main?: boolean;
}

export type Role = "username" | "current" | "new" | "confirm" | "otp" | "otp-digit";
export type GroupKind = "login" | "username" | "signup" | "change" | "otp";

export interface Classified {
  kind: GroupKind | null;
  roles: Array<Role | null>;
  /** A signup sure enough to offer an address and a password by itself. */
  sure: boolean;
  /** Fields that take an email address: the main one first, then confirmations. */
  emails: number[];
}

const TEXTLIKE = new Set(["", "text", "email", "tel", "number", "url"]);
const PERSONAL = /^(name|given-name|family-name|additional-name|nickname|organization|street-address|address-line\d|postal-code|country|bday|cc-.*|tel-.*|sex|url|photo)$/;
/** What a checkout asks for and a signup does not. */
const SHIPPING = /^(street-address|address-line\d|address-level\d|postal-code|country|country-name|cc-.*)$/;

const tokens = (f: FieldInfo) => f.autocomplete.split(/\s+/);
const hint = (f: FieldInfo) => w.normalize(f.hints);
const isCardField = (f: FieldInfo) => tokens(f).some((t) => t.startsWith("cc-")) || w.has(w.CARD, hint(f));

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
  if (isCardField(f)) return 0;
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
  const found = roleKind(group);
  const emails = emailFields(group.fields);
  return { ...found, emails, sure: found.kind === "signup" && (found.sure || signupSure(group, found.roles)) };
}

function roleKind(group: GroupInfo): Found {
  const { fields } = group;
  const roles: Array<Role | null> = fields.map(() => null);
  const none = { kind: null, roles };
  const text = w.normalize(group.text);
  if (w.has(w.SEARCH, text) && !w.has(w.LOGIN, text) && !fields.some(isPasswordField)) return none;
  // A card form asks for a "security code" that is no one-time code.
  const card = fields.some(isCardField) || w.has(w.CARD, text);

  const passwords = fields.map((f, i) => (isPasswordField(f) ? i : -1)).filter((i) => i >= 0);
  const shown = passwords.filter((i) => fields[i]!.visible);
  // A code step often keeps the earlier steps' fields in the same form, hidden.
  if (shown.length === 0) {
    const code = codeGroup(fields, roles, card);
    if (code) return code;
  }

  if (passwords.length > 0) {
    const used = shown.length > 0 ? shown : passwords;
    let kind = passwordGroup(fields, used, roles, text);
    // Profile and admin forms set a password for someone, often not the person at the keyboard.
    if (kind === "signup" && group.textarea) return { kind: null, roles: roles.map(() => null) };
    // Some login forms mark their password "new-password" to keep browsers from filling it.
    if (kind === "signup" && used.length === 1 && loginSigns(group)) {
      roles[used[0]!] = "current";
      kind = "login";
    }
    const first = used[0]!;
    const user = bestUsername(fields, first, kind);
    if (user >= 0) roles[user] = "username";
    return { kind, roles };
  }

  // A lone username, the first step of a two-step login, or a lone address, the first step of a signup.
  if (group.textarea || w.has(w.NEWSLETTER, text)) return none;
  const step = emailStep(group, roles);
  if (step) return step;
  if (w.has(w.SIGNUP, text) && !w.has(w.LOGIN, text)) return none;
  const visibleText = fields.filter((f) => f.visible && isTextField(f));
  if (visibleText.length === 0 || visibleText.length > 2) return none;
  const user = pickBest(fields, (f) => (f.visible ? usernameScore(f) : 0), 3);
  if (user < 0) return none;
  const strong = usernameScore(fields[user]!) >= 4 || w.has(w.LOGIN, text) || w.has(w.NEXT, text);
  if (!strong) return none;
  roles[user] = "username";
  return { kind: "username", roles };
}

/** One-time code boxes or a code field. In a card form only a field marked one-time-code counts. */
type Found = { kind: GroupKind | null; roles: Array<Role | null>; sure?: boolean };

function codeGroup(fields: FieldInfo[], roles: Array<Role | null>, card: boolean): Found | null {
  const digits = card ? [] : digitRun(fields);
  if (digits.length) {
    for (const i of digits) roles[i] = "otp-digit";
    return { kind: "otp", roles };
  }
  const score = (f: FieldInfo) => (!f.visible ? 0 : card ? (tokens(f).includes("one-time-code") ? 5 : 0) : otpScore(f));
  const otp = pickBest(fields, score, 3);
  if (otp < 0) return null;
  roles[otp] = "otp";
  return { kind: "otp", roles };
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

/** A field for an email address. Confirmations ask for it again. */
function isEmailField(f: FieldInfo): boolean {
  if (!isTextField(f) || !f.visible || f.type === "tel" || f.type === "number") return false;
  const h = hint(f);
  if (w.has(w.SEARCH, h) || w.has(w.NEWSLETTER, h)) return false;
  return f.type === "email" || tokens(f).includes("email") || w.has(w.EMAIL, h);
}

export function emailFields(fields: FieldInfo[]): number[] {
  const all = fields.map((f, i) => (isEmailField(f) ? i : -1)).filter((i) => i >= 0);
  const again = (i: number) => w.has(w.CONFIRM, hint(fields[i]!));
  return [...all.filter((i) => !again(i)).slice(0, 1), ...all.filter(again)];
}

/** Things only login forms have: a forgotten password link, "remember me", a "Sign in" button. */
function loginSigns(g: GroupInfo): boolean {
  const own = w.normalize(g.own ?? "");
  if (w.has(w.LOGIN, own) && !w.has(w.SIGNUP, own)) return true;
  return w.has(w.FORGOT, w.normalize(g.links ?? "")) || w.has(w.REMEMBER, w.normalize(g.checks ?? ""));
}

const isCheckout = (fields: FieldInfo[]) => fields.filter((f) => f.visible && tokens(f).some((t) => SHIPPING.test(t))).length >= 2;

/**
 * Whether a signup form is clear enough to offer an address and a password
 * without being asked. A new password typed into a login form locks people
 * out, so the evidence has to add up and anything login-like vetoes it.
 */
function signupSure(g: GroupInfo, roles: Array<Role | null>): boolean {
  if (g.aside || g.textarea || loginSigns(g) || isCheckout(g.fields)) return false;
  const own = w.normalize(g.own ?? "");
  const page = w.normalize(g.page ?? "");
  const fresh = g.fields.filter((_, i) => roles[i] === "new" || roles[i] === "confirm");
  let score = 0;
  if (roles.includes("confirm")) score += 2;
  if (w.has(w.SIGNUP, own)) score += 2;
  if (fresh.some((f) => tokens(f).includes("new-password"))) score += 1;
  if (fresh.some((f) => w.has(w.NEW, hint(f)))) score += 1;
  if (w.has(w.TERMS, w.normalize(g.checks ?? ""))) score += 1;
  if (w.has(w.SIGNUP, page) && !w.has(w.LOGIN, page)) score += 1;
  return score >= 3;
}

/** The first step of a signup that asks for an address alone. Only when nothing about it says login or newsletter. */
function emailStep(g: GroupInfo, roles: Array<Role | null>): Found | null {
  const own = w.normalize(g.own ?? "");
  const page = w.normalize(g.page ?? "");
  if (!g.main || g.aside || loginSigns(g) || isCheckout(g.fields)) return null;
  if (!w.has(w.SIGNUP, own) || w.has(w.LOGIN, own) || w.has(w.LOGIN, page) || w.has(w.NEWSLETTER, own)) return null;
  const shown = g.fields.filter((f) => f.visible && isTextField(f));
  const [email] = emailFields(g.fields);
  if (email === undefined || shown.length > 3) return null;
  roles[email] = "username";
  return { kind: "signup", roles, sure: true };
}
