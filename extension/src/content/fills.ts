/**
 * Putting values into a group's fields. Every fill checks the field can be
 * seen first, and notes the value as ours so it may be saved later.
 */
import type { Role } from "./classify";
import { setDigits, setValue } from "./fill";
import type { Field, Group } from "./scan";
import { noteFilled, typedByPerson } from "./typed";
import { boxVisible, fieldVisible, inSight } from "./visible";

export const roleField = (g: Group, ...roles: Role[]) => g.fields.filter((f) => roles.includes(f.role));

export class Fills {
  constructor(private readonly ui: () => Element) {}

  /** Strict: on screen and uncovered, for fills nobody clicked and for the field a click started from. */
  fillable(el: HTMLInputElement, strict: boolean): boolean {
    if (el.maxLength === 1) return boxVisible(el);
    return strict ? inSight(el, this.ui()) : fieldVisible(el);
  }

  put(el: HTMLInputElement, value: string): void {
    setValue(el, value);
    noteFilled(el, value);
  }

  login(g: Group, c: { username?: string; password?: string }, auto: boolean, anchor: HTMLInputElement | null): boolean {
    const user = roleField(g, "username")[0]?.el;
    // Someone signing in with another account does not want this one's password.
    if (auto && user?.value && typedByPerson(user) && user.value.trim().toLowerCase() !== c.username?.trim().toLowerCase()) return false;
    let filled = false;
    const put = (f: Field | undefined, value: string | undefined) => {
      if (!f || !value) return;
      if (auto && f.el.value) return;
      if (!this.fillable(f.el, auto || f.el === anchor)) return;
      this.put(f.el, value);
      filled = true;
    };
    put(roleField(g, "username")[0], c.username);
    put(roleField(g, "current")[0], c.password);
    return filled;
  }

  /** Every new-password field of the group, confirmation included. */
  password(g: Group, password: string): boolean {
    const targets = roleField(g, "new", "confirm").filter((f) => this.fillable(f.el, false));
    for (const f of targets) this.put(f.el, password);
    return targets.length > 0;
  }

  /** The address into the group's email field and its confirmation, or into `into` alone. Never over what someone typed. */
  address(g: Group, address: string, into: HTMLInputElement | null): boolean {
    const targets = into ? [into, ...g.emails.slice(1)] : g.emails;
    let filled = false;
    for (const el of new Set(targets)) {
      if (el.value || !this.fillable(el, false)) continue;
      this.put(el, address);
      filled = true;
    }
    return filled;
  }

  code(g: Group, code: string): boolean {
    const digits = roleField(g, "otp-digit").map((f) => f.el);
    if (digits.length && digits.every((d) => boxVisible(d))) {
      setDigits(digits, code);
      return true;
    }
    const single = roleField(g, "otp")[0];
    if (!single || !this.fillable(single.el, false)) return false;
    this.put(single.el, code);
    return true;
  }
}
