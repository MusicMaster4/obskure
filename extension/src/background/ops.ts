/** Session requests and replies from docs/PROTOCOL.md, with checks for every reply. */
import { isBool, isId, isInt, isObj, isStr, type Obj } from "../shared/check";

export type AppError = "locked" | "not_found" | "mismatch" | "insecure" | "invalid" | "busy";
/** App errors plus what can go wrong on this side. */
export type ClientErrorCode = AppError | "offline" | "missing" | "unpaired" | "timeout" | "closed";

export const APP_ERRORS: readonly AppError[] = ["locked", "not_found", "mismatch", "insecure", "invalid", "busy"];

export class ClientError extends Error {
  constructor(readonly code: ClientErrorCode) {
    super(code);
    this.name = "ClientError";
  }
}

export interface MatchItem {
  id: string;
  title: string;
  username: string;
  otp: boolean;
  exact: boolean;
}

export interface SearchItem {
  id: string;
  title: string;
  username: string;
  host: string;
  otp: boolean;
}

export interface StatusReply {
  version: string;
  ext: string;
  count: number;
  autofill: boolean;
}

export interface Credentials {
  username: string;
  password: string;
  otp?: string;
}

export interface CheckReply {
  action: "none" | "save" | "update";
  id?: string;
  title: string;
}

export interface Ops {
  status: { in: Obj; out: StatusReply };
  match: { in: { url: string }; out: { items: MatchItem[] } };
  fill: { in: { id: string; url: string }; out: Credentials };
  otp: { in: { id: string; url: string }; out: { code: string; remaining: number } };
  check: { in: { url: string; username: string; password: string }; out: CheckReply };
  save: { in: { url: string; title: string; username: string; password: string; id?: string }; out: { id: string } };
  generate: { in: { length?: number; symbols?: boolean }; out: { password: string } };
  search: { in: { q: string }; out: { items: SearchItem[] } };
  copy: { in: { id: string; field: "username" | "password" | "otp" }; out: { seconds: number } };
  open: { in: { id?: string }; out: Obj };
  lock: { in: Obj; out: Obj };
}

export type Op = keyof Ops;

const TEXT = 1024;
const SECRET = 4096;

const matchItem = (v: unknown): v is MatchItem =>
  isObj(v) && isId(v.id) && isStr(v.title, TEXT) && isStr(v.username, TEXT) && isBool(v.otp) && isBool(v.exact);

const searchItem = (v: unknown): v is SearchItem =>
  isObj(v) && isId(v.id) && isStr(v.title, TEXT) && isStr(v.username, TEXT) && isStr(v.host, 253) && isBool(v.otp);

const list = <T>(v: unknown, item: (x: unknown) => x is T, max: number): v is T[] =>
  Array.isArray(v) && v.length <= max && v.every(item);

/** Checks a successful reply and returns only the fields we use. */
export function parseReply<K extends Op>(op: K, r: Obj): Ops[K]["out"] {
  const fail = () => {
    throw new ClientError("invalid");
  };
  switch (op) {
    case "status":
      if (!isStr(r.version, 64) || !isStr(r.ext, 64) || !isInt(r.count, 0, 1e7) || !isBool(r.autofill)) fail();
      return { version: r.version, ext: r.ext, count: r.count, autofill: r.autofill } as Ops[K]["out"];
    case "match":
      if (!list(r.items, matchItem, 500)) fail();
      return { items: (r.items as MatchItem[]).map(({ id, title, username, otp, exact }) => ({ id, title, username, otp, exact })) } as Ops[K]["out"];
    case "fill": {
      if (!isStr(r.username, TEXT) || !isStr(r.password, SECRET)) fail();
      if (r.otp !== undefined && r.otp !== null && !isStr(r.otp, 16)) fail();
      const out: Credentials = { username: r.username as string, password: r.password as string };
      if (typeof r.otp === "string" && r.otp) out.otp = r.otp;
      return out as Ops[K]["out"];
    }
    case "otp":
      if (!isStr(r.code, 16, 4) || !isInt(r.remaining, 0, 600)) fail();
      return { code: r.code, remaining: r.remaining } as Ops[K]["out"];
    case "check": {
      if (r.action !== "none" && r.action !== "save" && r.action !== "update") fail();
      if (!isStr(r.title ?? "", TEXT)) fail();
      if (r.action === "update" && !isId(r.id)) fail();
      const out: CheckReply = { action: r.action as CheckReply["action"], title: (r.title as string | undefined) ?? "" };
      if (isId(r.id)) out.id = r.id;
      return out as Ops[K]["out"];
    }
    case "save":
      if (!isId(r.id)) fail();
      return { id: r.id } as Ops[K]["out"];
    case "generate":
      if (!isStr(r.password, 1024, 1)) fail();
      return { password: r.password } as Ops[K]["out"];
    case "search":
      if (!list(r.items, searchItem, 50)) fail();
      return { items: (r.items as SearchItem[]).map(({ id, title, username, host, otp }) => ({ id, title, username, host, otp })) } as Ops[K]["out"];
    case "copy":
      if (!isInt(r.seconds, 0, 600)) fail();
      return { seconds: r.seconds } as Ops[K]["out"];
    case "open":
    case "lock":
      return {} as Ops[K]["out"];
  }
  return fail() as never;
}

/** How long a reply may take. Some ops wait for the user in the app. */
export function timeoutFor(op: Op): number {
  return op === "fill" || op === "otp" || op === "copy" || op === "save" || op === "open" ? 90_000 : 15_000;
}
