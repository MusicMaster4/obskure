/**
 * Signing up somewhere: the default email bar, the strong password offered
 * under a typed address, and the address list on an empty email field.
 *
 * All of it gets out of the way the moment the person types. The bar shows
 * only for a signup form there is no doubt about, in the top frame, and the
 * default email reaches the page only through a click on it.
 */
import { isObj, isStr } from "../shared/check";
import { EMAIL_MAX, type Address, type CommandReply, type ConnState, type ContentMessage, type MenuKind, type MenuReply } from "../shared/messages";
import { roleField, type Fills } from "./fills";
import { DEFAULT_LENGTH, limitsOf, type Limits } from "./limits";
import type { Group } from "./scan";
import type { Bar } from "./ui/bar";
import type { Menu } from "./ui/menu";
import { fieldVisible, inSight } from "./visible";

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/;
const EMAIL_PAUSE_MS = 600;
const NAME_PAUSE_MS = 900;
const NAME_MIN = 3;
const CONFIRM_MS = 5000;

export interface SignupDeps {
  isTop: boolean;
  groups(): Group[];
  groupOf(el: HTMLInputElement): Group | undefined;
  /** The group the person is in, else the best visible one. */
  target(): Group | null;
  menu: Menu;
  bar: Bar;
  fills: Fills;
  ui(): Element;
  state(): ConnState;
  load(kind: MenuKind): Promise<MenuReply | null>;
  send(m: ContentMessage): Promise<unknown>;
}

const isEmpty = (el: HTMLInputElement) => el.value === "";
const newFields = (g: Group) => roleField(g, "new", "confirm").map((f) => f.el);

/** Groups where we offer a password by ourselves: a clear signup, or a password change. */
const offersFor = (g: Group) => (g.kind === "signup" && g.sure) || g.kind === "change";

function addressesOf(r: unknown): Address[] {
  if (!isObj(r) || !Array.isArray(r.addresses)) return [];
  return r.addresses
    .filter((a): a is Address => isObj(a) && isStr(a.address, EMAIL_MAX, 3) && typeof a.default === "boolean")
    .slice(0, 4)
    .map((a) => ({ address: a.address, default: a.default }));
}

export class Signup {
  /** This page already asked for the default email bar. */
  private asked = false;
  private barFor: Group["key"] | null = null;
  private barEmail = "";
  private pause = 0;
  /** Typed in this page, for a password field that shows up later. */
  private pending = "";
  /** Typed on the step before, on another page of the site. */
  private flow: string | null = null;
  private flowAsked = false;
  /** New-password fields the offer was waved away from, or already shown for. */
  private declined = new WeakSet<HTMLInputElement>();
  private appeared = new WeakSet<HTMLInputElement>();
  /** An address we just filled, for a confirmation field the page shows only afterwards. */
  private filled: { key: Group["key"]; address: string; until: number } | null = null;

  constructor(private readonly d: SignupDeps) {}

  /** After every scan. */
  onScan(): void {
    if (this.d.bar.kind === "signup" && !this.barGroup()) this.hideBar();
    this.confirmLater();
    if (this.d.state() !== "ready") return;
    if (this.d.isTop && !this.asked && !this.d.bar.isOpen) void this.offerBar();
    // A password field that shows up after the address was typed, on this page or the one before.
    for (const g of this.d.groups()) {
      if (g.kind !== "signup" || !g.sure) continue;
      // An empty address field in the same form: nobody has started on this one.
      const email = g.emails[0];
      if (email && isEmpty(email) && fieldVisible(email)) continue;
      const field = newFields(g).find((el) => isEmpty(el) && fieldVisible(el));
      if (!field || this.appeared.has(field)) continue;
      if (!this.flowAsked) void this.askFlow();
      const address = this.pending || this.flow;
      if (!address || this.d.menu.isOpen || this.typing()) continue;
      this.appeared.add(field);
      void this.offer(field, address, null);
    }
  }

  /** A trusted input event in a page field. Anything of ours gets out of the way. */
  onInput(el: HTMLInputElement): void {
    if (this.d.menu.isOpen && (this.d.menu.isAuto || this.d.menu.openKind === "email")) this.d.menu.close(false);
    // Typing anywhere: the person has their own plan.
    if (this.d.bar.kind === "signup") this.hideBar();
    const g = this.d.groupOf(el);
    clearTimeout(this.pause);
    if (!g || g.kind !== "signup" || !this.isIdentity(g, el)) return;
    const value = el.value.trim();
    const email = EMAIL.test(value);
    if (!email && (value.length < NAME_MIN || value.includes("@"))) return;
    this.pause = window.setTimeout(() => this.paused(g, el, value), email ? EMAIL_PAUSE_MS : NAME_PAUSE_MS);
  }

  /** Any field got the focus. */
  onFocus(el: HTMLInputElement): void {
    const g = this.d.groupOf(el);
    const role = g?.fields.find((f) => f.el === el)?.role;
    if (this.d.bar.kind === "signup" && (el.type === "password" || role === "new" || role === "confirm" || role === "current")) this.hideBar();
    if (!g || (role !== "new" && role !== "confirm") || !isEmpty(el) || this.declined.has(el) || !offersFor(g)) return;
    void this.offer(el, this.addressIn(g) || this.pending || this.flow || "", null);
  }

  /** A trusted click into a field: an empty email field lists addresses. */
  onPointerDown(el: HTMLInputElement): void {
    if (!this.d.isTop || !isEmpty(el) || this.d.state() !== "ready" || !fieldVisible(el)) return;
    const g = this.d.groupOf(el);
    if (!g || g.emails[0] !== el || g.kind === "change" || g.kind === "otp") return;
    void this.listAddresses(g, el);
  }

  /** Esc while the default email bar shows: it goes away. True when it did. */
  onEscape(): boolean {
    if (this.d.bar.kind === "signup") {
      this.hideBar();
      return true;
    }
    return false;
  }

  /** The person waved an offer away: not again for that field. */
  decline(el: HTMLInputElement | null): void {
    if (el) this.declined.add(el);
  }

  /** "Use default email" was clicked. */
  async useBar(): Promise<void> {
    const g = this.barGroup();
    const email = this.barEmail;
    this.hideBar();
    if (!g || !email) return;
    this.fillAddress(g, email, null);
    await this.fillPassword(g);
  }

  closeBar(): void {
    this.barEmail = "";
    this.barFor = null;
    void this.d.send({ t: "signup-close" });
  }

  /** An address picked from the list: the address, and on a clear signup a strong password too. */
  async pickAddress(a: Address, anchor: HTMLInputElement | null): Promise<void> {
    const g = anchor && this.d.groupOf(anchor);
    if (!anchor || !g || !this.d.fills.fillable(anchor, true)) return;
    this.fillAddress(g, a.address, anchor);
    if (g.kind === "signup" && g.sure) await this.fillPassword(g);
  }

  /** A strong password into every new-password field of the group, within the field's limits. */
  async fillPassword(g: Group): Promise<boolean> {
    const fields = newFields(g);
    if (!fields.length) return false;
    const r = await this.d.send({ t: "generate", ...this.limits(g) });
    if (!isObj(r) || !isStr(r.password, 1024, 1)) return false;
    return this.d.fills.password(g, r.password);
  }

  limits(g: Group | null | undefined): Limits {
    const first = g && newFields(g)[0];
    return first ? limitsOf(first) : { length: DEFAULT_LENGTH, symbols: true };
  }

  /** What the shortcut finds here. */
  command(): CommandReply {
    const g = this.d.target();
    const { length, symbols } = this.limits(g);
    const none: CommandReply = { form: "none", sure: false, typed: false, length, symbols };
    if (!g) return none;
    if (g.kind === "otp") return { ...none, form: "otp" };
    if (g.kind !== "signup") return { ...none, form: "login" };
    return { form: "signup", sure: g.sure, typed: this.addressIn(g) !== "", length, symbols };
  }

  /** The shortcut on a signup form: the default email when nothing is typed, and the password. */
  fillFromCommand(username: string | undefined, password: string | undefined): boolean {
    const g = this.d.target();
    if (!g || g.kind !== "signup") return false;
    if (this.d.bar.kind === "signup") this.hideBar();
    const address = username ? this.fillAddress(g, username, null) : false;
    const filled = password ? this.d.fills.password(g, password) : false;
    return address || filled;
  }

  private fillAddress(g: Group, address: string, into: HTMLInputElement | null): boolean {
    // The person chose an address, here or with the shortcut: the bar has done its part.
    if (this.d.bar.kind === "signup") this.hideBar();
    this.pending = address;
    this.filled = { key: g.key, address, until: performance.now() + CONFIRM_MS };
    return this.d.fills.address(g, address, into);
  }

  /** Facebook and others show "Re-enter email" only once an address is in. */
  private confirmLater() {
    const f = this.filled;
    if (!f) return;
    if (performance.now() > f.until) {
      this.filled = null;
      return;
    }
    const g = this.d.groups().find((x) => x.key === f.key);
    const main = g?.emails[0];
    if (!g || !main || main.value !== f.address) return;
    for (const el of g.emails.slice(1)) if (isEmpty(el) && fieldVisible(el)) this.d.fills.put(el, f.address);
  }

  private async offerBar() {
    const g = this.barCandidate();
    if (!g) return;
    this.asked = true;
    const r = await this.d.send({ t: "signup" });
    if (!isObj(r) || !isStr(r.email, EMAIL_MAX, 3)) return;
    // The person may have started already, or the form gone, while we asked. A rescan makes new group objects, so compare forms.
    if (this.d.bar.isOpen || this.barCandidate()?.key !== g.key) return;
    this.barFor = g.key;
    this.barEmail = r.email;
    this.d.bar.signup(r.email, isStr(r.keys, 64) ? r.keys : "");
  }

  /** A clear signup form, on screen and untouched, on a page without a login form in sight. */
  private barCandidate(): Group | null {
    const groups = this.d.groups();
    // A login form in sight makes the page ambiguous: someone here may well mean to sign in.
    const login = groups.some((g) => g.kind === "login" && g.fields.some((f) => f.role === "current" && inSight(f.el, this.d.ui())));
    if (login) return null;
    return (
      groups.find((g) => {
        const email = g.emails[0];
        if (g.kind !== "signup" || !g.sure || !email || !isEmpty(email)) return false;
        return inSight(email, this.d.ui()) && newFields(g).every(isEmpty);
      }) ?? null
    );
  }

  private barGroup(): Group | null {
    const g = this.d.groups().find((x) => x.key === this.barFor);
    const email = g?.emails[0];
    return g && email && fieldVisible(email) ? g : null;
  }

  private hideBar() {
    this.barEmail = "";
    this.barFor = null;
    this.d.bar.hide();
  }

  private isIdentity(g: Group, el: HTMLInputElement) {
    return g.emails[0] === el || g.fields.some((f) => f.el === el && f.role === "username");
  }

  /** The address typed in the group, if it looks finished. */
  private addressIn(g: Group): string {
    const fields = [g.emails[0], ...roleField(g, "username").map((f) => f.el)];
    for (const el of fields) {
      const v = el?.value.trim() ?? "";
      if (EMAIL.test(v) || (v.length >= NAME_MIN && !v.includes("@"))) return v;
    }
    return "";
  }

  /** Someone is typing in a text field right now. */
  private typing(): boolean {
    const a = document.activeElement;
    return a instanceof HTMLInputElement && a.value !== "" && a.type !== "password";
  }

  private paused(g: Group, el: HTMLInputElement, value: string) {
    if (el.value.trim() !== value || !el.matches(":focus")) return;
    this.pending = value;
    const field = newFields(g).find((f) => isEmpty(f) && fieldVisible(f));
    // A two-step signup: offered when the password field shows up.
    if (!field || !g.sure) return;
    void this.offer(field, value, el);
  }

  private async offer(field: HTMLInputElement, address: string, avoid: HTMLInputElement | null) {
    if (this.d.menu.isOpen && !this.d.menu.isAuto) return;
    if (this.d.state() !== "ready" || this.declined.has(field)) return;
    const reply = await this.d.load("new");
    if (reply?.state !== "ready" || !isEmpty(field) || !fieldVisible(field)) return;
    if (this.d.menu.isOpen && !this.d.menu.isAuto) return;
    const g = this.d.groupOf(field);
    const sub = address || `${this.limits(g).length} characters`;
    await this.d.menu.open(field, "new", { auto: true, reply, sub, avoid: avoid ?? this.activeField(field) });
  }

  /** The field being typed in, other than `field`, which the offer must not cover. */
  private activeField(field: HTMLInputElement): HTMLInputElement | null {
    const a = document.activeElement;
    return a instanceof HTMLInputElement && a !== field ? a : null;
  }

  private async askFlow() {
    this.flowAsked = true;
    const r = await this.d.send({ t: "flow" });
    if (!isObj(r) || !isStr(r.address, EMAIL_MAX, 1)) return;
    this.flow = r.address;
    this.onScan();
  }

  private async listAddresses(g: Group, el: HTMLInputElement) {
    const r = await this.d.send({ t: "emails", login: g.kind !== "signup" });
    const addresses = addressesOf(r);
    if (!addresses.length || !isEmpty(el) || document.activeElement !== el) return;
    if (this.d.menu.isOpen && !this.d.menu.isAuto) return;
    await this.d.menu.open(el, "email", { addresses, reply: { state: "ready", host: location.hostname.replace(/^www\./, ""), items: [] } });
  }
}
