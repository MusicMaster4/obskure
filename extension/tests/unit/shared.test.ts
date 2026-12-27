import { describe, expect, test } from "bun:test";
import { fromBase64, toBase64 } from "../../src/shared/bytes";
import { parseCommandReply, parseContentMessage, parsePopupRequest, parseWorkerMessage } from "../../src/shared/messages";
import { barMayShow, FOLLOW_MS, pageAddress, siteKey } from "../../src/shared/url";
import { isReleaseVersion, manifestVersion } from "../../src/shared/version";
import { parseReply } from "../../src/background/ops";

describe("manifest version", () => {
  test("stable and testing", () => {
    expect(manifestVersion("1.2.3")).toEqual({ version: "1.2.3", versionName: "1.2.3" });
    expect(manifestVersion("1.2.3-testing.4")).toEqual({ version: "1.2.3.4", versionName: "1.2.3-testing.4" });
    expect(manifestVersion("0.1.0")).toEqual({ version: "0.1.0", versionName: "0.1.0" });
  });

  test("rejects what Chrome would", () => {
    for (const bad of ["1.2", "1.2.3-beta.1", "1.02.3", "1.2.70000", "v1.2.3", "1.2.3-testing.", "1.2.3-testing.01"]) {
      expect(() => manifestVersion(bad)).toThrow();
    }
  });

  test("versions from the app", () => {
    expect(isReleaseVersion("0.3.0-testing.2")).toBe(true);
    expect(isReleaseVersion("<b>")).toBe(false);
    expect(isReleaseVersion(3)).toBe(false);
  });
});

describe("base64", () => {
  test("round trip, padding optional, junk rejected", () => {
    const bytes = new Uint8Array([0, 1, 2, 250, 255]);
    expect(fromBase64(toBase64(bytes))).toEqual(bytes);
    expect(fromBase64("AAECA/o")).toEqual(new Uint8Array([0, 1, 2, 3, 250]));
    expect(() => fromBase64("AA-_")).toThrow();
    expect(() => fromBase64("A")).toThrow();
    expect(() => fromBase64("AA AA")).toThrow();
  });
});

describe("page address", () => {
  test("keeps scheme, host, port and path; drops query and fragment", () => {
    expect(pageAddress("https://www.github.com/login?return_to=x&token=abc#top")).toEqual({
      url: "https://www.github.com/login",
      origin: "https://www.github.com",
      host: "github.com",
      https: true,
    });
    expect(pageAddress("http://localhost:8080/a")?.url).toBe("http://localhost:8080/a");
  });

  test("refuses other schemes and credentials in the address", () => {
    for (const bad of ["chrome-extension://x/popup.html", "file:///c:/a.html", "javascript:alert(1)", "https://u:p@a.example/", "about:blank", "", 5]) {
      expect(pageAddress(bad)).toBeNull();
    }
  });

  test("site key for the save bar", () => {
    expect(siteKey("login.example.com")).toBe("example.com");
    expect(siteKey("www.itau.com.br")).toBe("itau.com.br");
    expect(siteKey("a.b.co.uk")).toBe("b.co.uk");
    expect(siteKey("127.0.0.1")).toBe("127.0.0.1");
    expect(siteKey("localhost")).toBe("localhost");
  });
});

describe("the save bar follows a login only a little way", () => {
  const capture = { origin: "https://victim.github.io", host: "victim.github.io", at: 1_000 };
  test("on the page that took the password, for as long as the offer lasts", () => {
    expect(barMayShow(capture, { origin: "https://victim.github.io", host: "victim.github.io" }, 100_000)).toBe(true);
  });
  test("to another host of the same site only right after the submit", () => {
    const other = { origin: "https://accounts.victim.github.io", host: "accounts.victim.github.io" };
    expect(barMayShow(capture, other, capture.at + 2_000)).toBe(true);
    expect(barMayShow(capture, other, capture.at + FOLLOW_MS)).toBe(false);
  });
  test("a neighbour on shared hosting, browsed to later, never sees it", () => {
    // github.io is one site to the rough key, but two owners.
    expect(barMayShow(capture, { origin: "https://evil.github.io", host: "evil.github.io" }, capture.at + 60_000)).toBe(false);
  });
  test("never on another site", () => {
    expect(barMayShow(capture, { origin: "https://evil.example", host: "evil.example" }, capture.at + 10)).toBe(false);
  });
});

describe("content messages are checked like page input", () => {
  test("valid ones pass through without extra keys", () => {
    expect(parseContentMessage({ t: "fill", id: "a1", part: "all", dpr: 1.25 })).toEqual({ t: "fill", id: "a1", part: "all", dpr: 1.25 });
    expect(parseContentMessage({ t: "frame", fields: true, visible: false, forms: ["login"] })).toEqual({ t: "frame", fields: true, visible: false, forms: ["login"] });
    expect(parseContentMessage({ t: "captured", kind: "signup", username: "me", password: "pw", sure: true })).toEqual({ t: "captured", kind: "signup", username: "me", password: "pw", sure: true });
  });

  test("anything off is dropped", () => {
    const bad: unknown[] = [
      null,
      "fill",
      { t: "fill", id: "a1", part: "all", dpr: 1, url: "https://evil.example/" },
      { t: "fill", id: "../x", part: "all", dpr: 1 },
      { t: "fill", id: "a1", part: "everything", dpr: 1 },
      { t: "fill", id: "a1", part: "all" },
      { t: "fill", id: "a1", part: "all", dpr: 0 },
      { t: "fill", id: "a1", part: "all", dpr: Number.NaN },
      { t: "otp", id: "a1", dpr: "1" },
      { t: "menu", kind: "login", url: "https://evil.example/" },
      { t: "captured", kind: "login", username: "me", password: "" },
      { t: "captured", kind: "login", username: "me", password: "x".repeat(5000) },
      { t: "frame", fields: "yes", visible: true, loginShown: false },
      { t: "pair" },
      { t: "save", url: "https://evil.example/" },
    ];
    for (const m of bad) expect(parseContentMessage(m)).toBeNull();
  });

  test("worker and popup messages", () => {
    expect(parseWorkerMessage({ t: "fill", auto: true, mode: "login", username: "u", password: "p" })).not.toBeNull();
    expect(parseWorkerMessage({ t: "fill", auto: "yes", mode: "login" })).toBeNull();
    expect(parsePopupRequest({ i: 1, t: "site", tabId: 4 })).toEqual({ i: 1, t: "site", tabId: 4 });
    expect(parsePopupRequest({ i: 1, t: "site" })).toBeNull();
    expect(parsePopupRequest({ i: 0, t: "lock" })).toBeNull();
    expect(parsePopupRequest({ i: 2, t: "generate", length: 4, symbols: true })).toBeNull();
  });
});

describe("app replies", () => {
  test("only known fields come through", () => {
    expect(parseReply("match", { i: 1, ok: true, items: [{ id: "a", title: "T", username: "u", otp: false, exact: true, password: "leak" }] })).toEqual({
      items: [{ id: "a", title: "T", username: "u", otp: false, exact: true }],
    });
    expect(parseReply("fill", { username: "u", password: "p", otp: null })).toEqual({ username: "u", password: "p" });
    expect(parseReply("check", { action: "update", id: "a", title: "GitHub" })).toEqual({ action: "update", id: "a", title: "GitHub", auto: false });
  });

  test("wrong shapes throw", () => {
    expect(() => parseReply("match", { items: [{ id: "<img>", title: "", username: "", otp: false, exact: true }] })).toThrow();
    expect(() => parseReply("check", { action: "update", title: "x" })).toThrow();
    expect(() => parseReply("status", { version: "1", ext: "1", count: -1, autofill: true })).toThrow();
    expect(() => parseReply("generate", { password: "" })).toThrow();
  });
});

describe("signup and automatic saving messages", () => {
  test("from content scripts", () => {
    for (const m of [
      { t: "bar", choice: "undo" },
      { t: "generate", length: 16, symbols: false },
      { t: "emails", login: true },
      { t: "signup" },
      { t: "signup-close" },
      { t: "flow" },
      { t: "failed" },
      { t: "menu", kind: "new", click: false },
    ]) {
      expect(parseContentMessage(m)).toEqual(m as never);
    }
    const bad: unknown[] = [
      { t: "generate", length: 4, symbols: true },
      { t: "generate", length: 500, symbols: true },
      { t: "generate", length: 20, symbols: true, url: "https://evil.example/" },
      { t: "bar", choice: "steal" },
      { t: "emails", login: "yes" },
      { t: "signup", email: "me@evil.example" },
      { t: "menu", kind: "new" },
      { t: "captured", kind: "signup", username: "me", password: "pw" },
    ];
    for (const m of bad) expect(parseContentMessage(m)).toBeNull();
  });

  test("from the worker", () => {
    const saved = { t: "bar", action: "saved", host: "a.example", username: "me", title: "A", ms: 8000 };
    expect(parseWorkerMessage(saved)).toEqual(saved as never);
    expect(parseWorkerMessage({ ...saved, ms: 99_999 })).toBeNull();
    expect(parseWorkerMessage({ t: "command" })).toEqual({ t: "command" });
    expect(parseWorkerMessage({ t: "open-menu" })).toEqual({ t: "open-menu" });
    expect(parseWorkerMessage({ t: "fill", auto: false, mode: "signup", username: "me@a.example", password: "p" })).not.toBeNull();
    expect(parseWorkerMessage({ t: "fill", auto: false, mode: "everything" })).toBeNull();
  });

  test("what the shortcut finds", () => {
    const r = { form: "signup", sure: true, typed: false, length: 20, symbols: true };
    expect(parseCommandReply(r)).toEqual(r as never);
    expect(parseCommandReply({ ...r, form: "bank" })).toBeNull();
    expect(parseCommandReply({ ...r, length: 3 })).toBeNull();
    expect(parseCommandReply({ ...r, sure: "yes" })).toBeNull();
    expect(parseCommandReply(null)).toBeNull();
  });

  test("app replies for the new ops", () => {
    expect(parseReply("check", { action: "save", title: "A", auto: true })).toEqual({ action: "save", title: "A", auto: true });
    expect(() => parseReply("check", { action: "save", title: "A", auto: "yes" })).toThrow();
    expect(parseReply("emails", { default: "me@a.example", emails: ["me@a.example", "w@a.example", "w@a.example"] })).toEqual({ default: "me@a.example", emails: ["w@a.example"] });
    expect(parseReply("emails", { default: null, emails: [] })).toEqual({ default: null, emails: [] });
    expect(() => parseReply("emails", { default: "not an address", emails: [] })).toThrow();
    expect(() => parseReply("emails", { default: null, emails: ["a@b", "c@d", "e@f", "g@h", "i@j"] })).toThrow();
    expect(() => parseReply("emails", { emails: [] })).toThrow();
    expect(parseReply("undo", { anything: 1 })).toEqual({});
  });
});
