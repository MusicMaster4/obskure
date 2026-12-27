import { isApiError, type ApiError, type ErrorCode } from "./api";

const MESSAGES: Record<ErrorCode, string> = {
  wrong_password: "Wrong password.",
  wrong_code: "Wrong code.",
  wrong_recovery_key: "Wrong recovery key.",
  wrong_answer: "Those groups don't match.",
  throttled: "Too many tries. Wait a moment.",
  code_required: "Enter your authenticator code.",
  locked: "The vault is locked.",
  expired: "That took too long. Start again.",
  weak_password: "Too weak. Add another word or two.",
  not_found: "Not found.",
  invalid: "That doesn't look right.",
  corrupt: "This file is damaged and can't be opened.",
  no_gh: "Updates need GitHub CLI or curl.",
  offline: "No connection. Try again later.",
  bad_signature: "The update failed its signature check. Nothing was installed.",
  io: "Couldn't read or write the file.",
};

/** Thrown when someone closes the code prompt instead of answering it. */
export class Cancelled extends Error {
  constructor() {
    super("cancelled");
  }
}

export function errorText(e: unknown): string {
  if (isApiError(e)) {
    const base = MESSAGES[e.code] ?? "Something went wrong.";
    if ((e.code === "wrong_code" || e.code === "wrong_password") && typeof e.left === "number" && e.left > 0) {
      return `${base} ${e.left} ${e.left === 1 ? "try" : "tries"} left.`;
    }
    return base;
  }
  return "Something went wrong.";
}

export function isCode(e: unknown, ...codes: ErrorCode[]): e is ApiError {
  return isApiError(e) && codes.includes(e.code);
}
