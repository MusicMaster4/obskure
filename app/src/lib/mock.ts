/**
 * An in-browser backend for `bun run dev` without Tauri, for tests and README
 * screenshots. main.tsx loads it only when import.meta.env.DEV is true, so it
 * never reaches a production bundle.
 *
 * Rules that tests rely on:
 *   - any master password works except one starting with "wrong"
 *   - any six-digit code works except 000000
 *   - a recovery key is 32 Crockford base32 characters
 *
 * URL parameters:
 *   phase=onboarding|locked|code|unlocked   step=welcome|password|authenticator|recovery|browser|import
 *   screen=vault|generator|health|settings|deleted   section=security|browser|backup|updates
 *   item=<id>  edit=1  new=1  q=<search>  empty=1  throttle=<seconds>  recovery=1
 *   code=always|five_minutes|unlock_only  update=available|checking|downloading|installing|error
 *   pairing=1  sealed=tpm|dpapi  latency=<factor, 0 for tests>  pick=cancel  lockin=<seconds>
 *   recent=0 (no recent passwords)  savefail=1  guard=1 (locked by the browser guard)
 *   skipped=1 (import has rows it cannot store)  email=<default email>
 */
import {
  useBackend,
  type ApiError,
  type AppState,
  type Browser,
  type BrowserStatus,
  type Enrollment,
  type ErrorCode,
  type Events,
  type Generated,
  type GeneratedEntry,
  type GeneratorOptions,
  type Health,
  type HistoryEntry,
  type ImportPreview,
  type ItemInput,
  type ItemKind,
  type ItemSummary,
  type Otp,
  type RecoveryKey,
  type Settings,
  type Strength,
  type UpdateStatus,
} from "./api";
import type { Preview, Step } from "./nav";

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const DAY = 24 * 60 * MINUTE;
const YEAR = 365 * DAY;

interface Item {
  id: string;
  kind: ItemKind;
  title: string;
  username: string;
  urls: string[];
  password: string;
  otp: string;
  notes: string;
  favorite: boolean;
  createdAt: number;
  updatedAt: number;
  passwordUpdatedAt: number | null;
  deletedAt: number | null;
  history: HistoryEntry[];
}

interface Kept extends GeneratedEntry {
  password: string;
}

const fail = (code: ErrorCode, extra: Partial<ApiError> = {}): ApiError => ({ code, ...extra });

// Sample data: invented people, real sites.

interface Seed {
  title: string;
  url?: string;
  user?: string;
  pw?: string;
  otp?: boolean;
  notes?: string;
  fav?: boolean;
  /** Age of the item and of its password, in days. */
  age: number;
  pwAge?: number;
  history?: number;
  deleted?: number;
  kind?: ItemKind;
}

const ME = "maren.okafor@gmail.com";
const STUDIO = "maren@okafor.studio";

const SEEDS: Seed[] = [
  { title: "GitHub", url: "https://github.com/login", user: "marenokafor", pw: "tP8#vK2qLm!9xWr4Zs", otp: true, fav: true, age: 1120, pwAge: 96, history: 3, notes: "Recovery codes are in the Passport note's envelope.\nSSH key: ed25519, laptop and desktop." },
  { title: "Google", url: "https://accounts.google.com", user: ME, pw: "orbit-velvet-anchor-quiet-51", otp: true, fav: true, age: 1300, pwAge: 210, history: 2 },
  { title: "Netflix", url: "https://www.netflix.com/login", user: ME, pw: "Rk7$mPq2vNx", age: 900, pwAge: 300, notes: "Shared with Tomas. My profile is the moon." },
  { title: "Spotify", url: "https://accounts.spotify.com", user: ME, pw: "lantern-oyster-gravel-mint-73", age: 1000, pwAge: 160 },
  { title: "Amazon", url: "https://www.amazon.de/ap/signin", user: ME, pw: "Hq3!zW8nTb5rYk", otp: true, age: 1250, pwAge: 120 },
  { title: "Apple Account", url: "https://account.apple.com", user: "maren.okafor@icloud.com", pw: "yV4@cN9pXe2!Lm", fav: true, age: 1100, pwAge: 60, history: 1 },
  { title: "Dropbox", url: "https://www.dropbox.com/login", user: "maren.okafor@proton.me", pw: "Brightwater#42", age: 800, pwAge: 420 },
  { title: "Figma", url: "https://www.figma.com/login", user: STUDIO, pw: "gM6&kR2wQz8!tP", age: 600, pwAge: 80 },
  { title: "Notion", url: "https://www.notion.so/login", user: STUDIO, pw: "fern-cobalt-meadow-raven-19", age: 500, pwAge: 140 },
  { title: "Discord", url: "https://discord.com/login", user: "marenok", pw: "Brightwater#42", otp: true, age: 700, pwAge: 330 },
  { title: "Steam", url: "https://store.steampowered.com/login", user: "marenok_", pw: "Kestrel2019", age: 1400, pwAge: 760 },
  { title: "PayPal", url: "https://www.paypal.com/signin", user: ME, pw: "Zx9!qT4mWv7#Nc", otp: true, age: 1200, pwAge: 45 },
  { title: "Revolut", url: "https://app.revolut.com", user: "+49 151 2386 4410", pw: "cW2#tR7kPm9!Qx", age: 400, pwAge: 30 },
  { title: "Airbnb", url: "https://www.airbnb.com/login", user: ME, pw: "harbor-tulip-signal-onyx-88", age: 650, pwAge: 200 },
  { title: "Booking.com", url: "https://account.booking.com", user: ME, pw: "nB5$wK8qXr2tZm", age: 720, pwAge: 260 },
  { title: "Reddit", url: "https://www.reddit.com/login", user: "quiet_otter", pw: "Brightwater#42", age: 980, pwAge: 500 },
  { title: "Instagram", url: "https://www.instagram.com", user: "maren.draws", pw: "pL3!vR8xKm2#Wq", age: 880, pwAge: 150 },
  { title: "X", url: "https://x.com/login", user: "marenokafor", pw: "jT6@nW1qZr9$Vk", age: 1500, pwAge: 240 },
  { title: "Duolingo", url: "https://www.duolingo.com", user: ME, pw: "sunflower22", age: 300, pwAge: 300 },
  { title: "Proton", url: "https://account.proton.me", user: "maren.okafor@proton.me", pw: "tundra-ember-pilot-lucid-6", otp: true, fav: true, age: 820, pwAge: 90 },
  { title: "Cloudflare", url: "https://dash.cloudflare.com/login", user: STUDIO, pw: "Vq8#mT3kWz6!pR", otp: true, age: 560, pwAge: 70 },
  { title: "DigitalOcean", url: "https://cloud.digitalocean.com/login", user: STUDIO, pw: "Hx4$rN7vQm2@tK", otp: true, age: 540, pwAge: 110 },
  { title: "npm", url: "https://www.npmjs.com/login", user: "marenokafor", pw: "Wd9!kP3xZq7#mV", otp: true, age: 700, pwAge: 180 },
  { title: "Twitch", url: "https://www.twitch.tv", user: "quiet_otter", pw: "sunflower22", age: 610, pwAge: 610 },
  { title: "Strava", url: "https://www.strava.com/login", user: ME, pw: "Okafor1990!", age: 1600, pwAge: 1500 },
  { title: "Home router", url: "http://192.168.1.1", user: "admin", pw: "admin1234", age: 1700, pwAge: 1700, notes: "FRITZ!Box 7590, hallway cupboard." },
  { title: "Wise", url: "https://wise.com/login", user: ME, pw: "qR5#tW8mKz2!vN", age: 330, pwAge: 50 },
  { title: "Wi-Fi at home", kind: "note", notes: "Network: Okafor-5G\nPassword: tidal-moss-91-copper\nGuest: Okafor-Guest / sparrow-harbor", age: 1700 },
  { title: "Passport", kind: "note", notes: "Number: C4F72K918\nIssued: 15 Mar 2021, Berlin\nExpires: 14 Mar 2031", age: 2000 },
  { title: "Myspace", url: "https://myspace.com", user: "maren_1990", pw: "moonlight", age: 4000, pwAge: 4000, deleted: 3 },
  { title: "Old forum", url: "https://forum.example.org", user: "mokafor", pw: "Pa55word!", age: 2100, pwAge: 2100, deleted: 19 },
];

const IMPORTED: Array<[string, string, string]> = [
  ["Etsy", "https://www.etsy.com", ME],
  ["Medium", "https://medium.com", ME],
  ["Duolingo", "https://www.duolingo.com", ME],
  ["Trello", "https://trello.com", STUDIO],
  ["Pinterest", "https://www.pinterest.com", "maren.draws"],
  ["Coursera", "https://www.coursera.org", ME],
  ["Vimeo", "https://vimeo.com", STUDIO],
  ["SoundCloud", "https://soundcloud.com", "quiet_otter"],
  ["Behance", "https://www.behance.net", STUDIO],
  ["Kickstarter", "https://www.kickstarter.com", ME],
  ["Letterboxd", "https://letterboxd.com", "marenok"],
  ["Uber", "https://auth.uber.com", ME],
  ["Strava", "https://www.strava.com", ME],
  ["Goodreads", "https://www.goodreads.com", ME],
];

/** Recent passwords: the site they were made for ("" in the app) and their age in minutes. */
const RECENT: Array<[string, number]> = [
  ["linear.app", 4],
  ["", 95],
  ["kagi.com", 26 * 60],
  ["shop.wildbakery.de", 9 * 24 * 60],
];

const SKIPPED = ["Row 12", "Sparkasse", "Row 31"];

const STRICT: Record<Settings["codeForSecrets"], number> = { always: 2, five_minutes: 1, unlock_only: 0 };

const WORDS =
  "acorn amber anchor aspen atlas autumn badge basil beacon birch bison blossom bramble breeze brook cabin cactus candle canyon cedar chalk cherry cinder clover cobalt comet copper coral cotton crane crater crystal cypress dawn delta desert dune ember falcon fern fjord flint forest fossil galaxy garnet geyser glacier granite gravel harbor hazel heron hollow horizon island ivory jasper juniper kelp kestrel lagoon lantern larch lava lichen linen lotus lucid lunar maple marble meadow meteor mint mist moss nebula nectar nickel north oasis ocean olive onyx opal orbit orchid otter oyster pebble pepper pilot pine planet plum polar prairie quartz quiet raven reef ridge river robin saffron sage salt sapphire shadow shore signal silver slate solar sparrow spruce stone storm summit swan thistle thunder tidal timber topaz tulip tundra valley velvet violet walnut willow winter zephyr".split(
    " ",
  );

const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const BASE32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

function randomInt(n: number): number {
  const a = new Uint32Array(1);
  crypto.getRandomValues(a);
  return a[0]! % n;
}

const pick = <T,>(list: readonly T[]): T => list[randomInt(list.length)]!;

function hash(text: string): number {
  let h = 2166136261;
  for (let i = 0; i < text.length; i += 1) h = Math.imul(h ^ text.charCodeAt(i), 16777619);
  return h >>> 0;
}

function groups(alphabet: string, count: number): string[] {
  return Array.from({ length: count }, () => Array.from({ length: 4 }, () => pick([...alphabet])).join(""));
}

/** Looks like a QR code: finder, timing and alignment patterns around random data. Not scannable. */
function fakeQr(seed: string): string[] {
  const n = 29;
  const grid: number[][] = Array.from({ length: n }, () => Array<number>(n).fill(-1));
  const finder = (r: number, c: number) => {
    for (let y = -1; y <= 7; y += 1)
      for (let x = -1; x <= 7; x += 1) {
        const rr = r + y;
        const cc = c + x;
        if (rr < 0 || cc < 0 || rr >= n || cc >= n) continue;
        const ring = Math.max(Math.abs(y - 3), Math.abs(x - 3));
        grid[rr]![cc] = ring === 4 ? 0 : ring === 2 ? 0 : 1;
      }
  };
  finder(0, 0);
  finder(0, n - 7);
  finder(n - 7, 0);
  for (let i = 8; i < n - 8; i += 1) {
    grid[6]![i] = i % 2 === 0 ? 1 : 0;
    grid[i]![6] = i % 2 === 0 ? 1 : 0;
  }
  for (let y = -2; y <= 2; y += 1)
    for (let x = -2; x <= 2; x += 1) grid[n - 7 + y]![n - 7 + x] = Math.max(Math.abs(x), Math.abs(y)) === 1 ? 0 : 1;
  let h = hash(seed);
  return grid.map((row) =>
    row
      .map((v) => {
        if (v >= 0) return String(v);
        h = Math.imul(h ^ (h >>> 13), 1274126177) >>> 0;
        return h % 100 < 47 ? "1" : "0";
      })
      .join(""),
  );
}

function enrollment(): Enrollment {
  const secret = groups(BASE32, 8).join(" ");
  return { secret, qr: fakeQr(secret) };
}

// Strength and generator, close enough to the real ones to look right.

function crackTime(bits: number): string {
  const seconds = 2 ** bits / 2 / 1e10;
  if (seconds < 1) return "instantly";
  const units: Array<[number, string]> = [
    [60, "second"],
    [60, "minute"],
    [24, "hour"],
    [30, "day"],
    [12, "month"],
    [100, "year"],
  ];
  let v = seconds;
  for (const [size, name] of units) {
    if (v < size) {
      const n = Math.max(1, Math.round(v));
      return `${n} ${name}${n === 1 ? "" : "s"}`;
    }
    v /= size;
  }
  return "centuries";
}

function estimate(pw: string): Strength & { bits: number } {
  if (!pw) return { score: 0, crackTime: "instantly", hint: null, bits: 0 };
  let pool = 0;
  if (/[a-z]/.test(pw)) pool += 26;
  if (/[A-Z]/.test(pw)) pool += 26;
  if (/\d/.test(pw)) pool += 10;
  if (/[^A-Za-z0-9]/.test(pw)) pool += 33;
  let bits = [...pw].length * Math.log2(Math.max(pool, 2));
  const words = pw.split(/[-_ .]+/).filter((w) => /^[a-z]{3,}$/i.test(w));
  if (words.length >= 2 && words.join("").length >= pw.length * 0.6) bits = Math.min(bits, words.length * 15.5 + (/\d/.test(pw) ? 6.6 : 0));
  if (/^[A-Za-z][a-z]+\d{0,4}[^A-Za-z0-9]?$/.test(pw)) bits = Math.min(bits, 22 + pw.length);
  if (/(.)\1{2,}/.test(pw) || /^(admin|password|qwerty|12345)/i.test(pw)) bits = Math.min(bits, 14);
  const score = (bits < 28 ? 0 : bits < 40 ? 1 : bits < 56 ? 2 : bits < 72 ? 3 : 4) as Strength["score"];
  const hint = score >= 3 ? null : words.length >= 2 ? "Add another word." : /\d{4}$/.test(pw) ? "Years are easy to guess." : "Longer is stronger. Try a few words.";
  return { score, crackTime: crackTime(bits), hint, bits: Math.round(bits) };
}

function generate(o: GeneratorOptions): Generated {
  let value: string;
  let bits: number;
  if (o.mode === "words") {
    const list = Array.from({ length: o.words }, () => {
      const w = pick(WORDS);
      return o.upper ? w[0]!.toUpperCase() + w.slice(1) : w;
    });
    // Like the real generator: the digit, then the symbol, at the end where they never blur a word.
    value = list.join(o.separator) + (o.digits ? String(randomInt(10)) : "") + (o.symbols ? pick([..."!#$%&*+-=?@^_~"]) : "");
    // The real list has 7776 words; the sample here is shorter but reports the same.
    bits = o.words * Math.log2(7776) + (o.digits ? Math.log2(10) : 0) + (o.symbols ? Math.log2(14) : 0);
  } else {
    const ambiguous = /[0Ol1I]/g;
    const sets = [
      "abcdefghijklmnopqrstuvwxyz",
      o.upper ? "ABCDEFGHIJKLMNOPQRSTUVWXYZ" : "",
      o.digits ? "0123456789" : "",
      o.symbols ? "!#$%&*+-=?@^_~" : "",
    ]
      .map((s) => (o.readable ? s.replace(ambiguous, "") : s))
      .filter(Boolean);
    const all = sets.join("");
    const chars = sets.map((s) => pick([...s]));
    while (chars.length < o.length) chars.push(pick([...all]));
    for (let i = chars.length - 1; i > 0; i -= 1) {
      const j = randomInt(i + 1);
      [chars[i], chars[j]] = [chars[j]!, chars[i]!];
    }
    value = chars.slice(0, o.length).join("");
    bits = o.length * Math.log2(all.length);
  }
  const s = estimate(value);
  const score = (bits < 28 ? 0 : bits < 40 ? 1 : bits < 56 ? 2 : bits < 72 ? 3 : 4) as Strength["score"];
  // Exact and unrounded, as the backend reports it.
  return { value, bits, strength: { score, crackTime: crackTime(bits), hint: score >= 3 ? null : s.hint } };
}

function totp(secret: string, step: number): string {
  return String(hash(`${secret}:${step}`) % 1_000_000).padStart(6, "0");
}

const host = (url: string) => {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return "";
  }
};

function validOtp(value: string): boolean {
  const v = value.trim();
  if (v.startsWith("otpauth://")) return /[?&]secret=[A-Z2-7]+/i.test(v);
  return /^[A-Z2-7]{16,}=*$/i.test(v.replace(/\s/g, ""));
}

// The backend.

/** Every argument key used by a command in api.ts. */
interface Args {
  remember?: boolean;
  password: string;
  code: string;
  id: string;
  field: "password" | "notes" | "otp" | "username";
  answers: [string, string];
  path: string | null;
  recoveryKey: string;
  options: GeneratorOptions;
  item: ItemInput;
  patch: Partial<Settings>;
  allow: boolean;
  deleteFile: boolean;
  current: string;
  next: string;
  value: string;
  groups: string[];
}

class MockBackend {
  private listeners = new Map<string, Set<(payload: unknown) => void>>();
  private items: Item[] = [];
  private phase: AppState["phase"] = "locked";
  private retryAt: number | null = null;
  private failedPasswords = 0;
  private wrongCodes = 0;
  private codePhaseEnds = 0;
  private lockAt: number | null = null;
  private lastStateSent = 0;
  private lastCodeAt = 0;
  private grant = false;
  private needsRecovery = false;
  private sealedBy: AppState["sealedBy"] = "tpm";
  private pendingEnrollment: Enrollment | null = null;
  private pendingRecovery: RecoveryKey | null = null;
  private recoveryGroups = groups(CROCKFORD, 8);
  private importPreview: ImportPreview | null = null;
  private clipboardTimer = 0;
  private timers: number[] = [];
  private latency = 1;
  private pickCancels = false;
  private skippedRows = false;
  private saveFailed = false;
  private lockedByGuard = false;
  private phoneLinked = false;
  private trustedUntil: number | null = null;
  private generated: Kept[] = [];
  private settings: Settings = {
    autoLockMinutes: 10,
    codeForSecrets: "five_minutes",
    clipboardSeconds: 30,
    autofill: true,
    autoSave: true,
    defaultEmail: "",
    launchAtLogin: false,
    autoUpdate: true,
  };
  private browser: BrowserStatus = {
    browsers: [],
    extensionPath: "C:\\Program Files\\Obskure\\extension",
    extensionVersion: "0.1.0",
    pending: null,
  };
  private update: UpdateStatus = { state: "current", checkedAt: Date.now() - 2 * 60 * MINUTE };

  constructor(params: URLSearchParams) {
    const now = Date.now();
    this.latency = params.has("latency") ? Number(params.get("latency")) || 0 : 1;
    this.pickCancels = params.get("pick") === "cancel";
    this.skippedRows = params.get("skipped") === "1";
    this.saveFailed = params.get("savefail") === "1";
    this.lockedByGuard = params.get("guard") === "1";
    this.settings.defaultEmail = params.get("email") ?? "";
    if (params.get("empty") !== "1") {
      this.items = SEEDS.map((s, i) => this.fromSeed(s, i, now));
      if (params.get("recent") !== "0") for (const [h, minutes] of [...RECENT].reverse()) this.keep(h, now - minutes * MINUTE);
    }
    const phase = params.get("phase");
    this.phase = phase === "onboarding" || phase === "code" || phase === "unlocked" ? phase : "locked";
    if (this.phase === "code") this.codePhaseEnds = now + 2 * MINUTE;
    if (this.phase === "unlocked") this.touch(true);
    const lockIn = Number(params.get("lockin"));
    if (this.phase === "unlocked" && lockIn > 0) this.lockAt = now + lockIn * SECOND;
    const throttle = Number(params.get("throttle"));
    if (throttle > 0) {
      this.retryAt = now + throttle * SECOND;
      this.failedPasswords = 6;
    }
    this.needsRecovery = params.get("recovery") === "1";
    if (params.get("sealed") === "dpapi") this.sealedBy = "dpapi";
    const code = params.get("code");
    if (code === "always" || code === "five_minutes" || code === "unlock_only") this.settings.codeForSecrets = code;
    if (this.phase !== "onboarding") {
      this.browser.browsers = [
        { id: "chrome-1", name: "Chrome", connected: true, lastSeen: now - 4 * MINUTE },
        { id: "edge-1", name: "Edge", connected: false, lastSeen: now - 9 * DAY },
      ];
    }
    if (params.get("pairing") === "1") this.browser.pending = { browser: "Chrome", code: "482913", expiresAt: now + 2 * MINUTE };
    const update = params.get("update");
    if (update === "available") this.update = { state: "available", version: "0.2.0", notes: "Faster unlock on older TPMs.\nThe generator remembers your last choice." };
    else if (update === "checking") this.update = { state: "checking", checkedAt: now - 6 * 60 * MINUTE };
    else if (update === "downloading" || update === "installing") this.update = { state: update, version: "0.2.0" };
    else if (update === "error") this.update = { state: "error", code: "offline" };
    this.lastCodeAt = this.phase === "unlocked" ? now : 0;
    window.setInterval(() => this.tick(), SECOND);
  }

  private fromSeed(s: Seed, i: number, now: number): Item {
    const created = now - s.age * DAY - i * 37 * MINUTE;
    const pwAt = s.pw ? now - (s.pwAge ?? s.age) * DAY - i * 11 * MINUTE : null;
    const history = Array.from({ length: s.history ?? 0 }, (_, k) => ({
      password: generate({ mode: "random", length: 16, upper: true, digits: true, symbols: k % 2 === 0, readable: false, words: 4, separator: "-" }).value,
      replacedAt: (pwAt ?? now) - (k + 1) * 140 * DAY,
    }));
    return {
      id: `${s.title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "")}`,
      kind: s.kind ?? "login",
      title: s.title,
      username: s.user ?? "",
      urls: s.url ? [s.url] : [],
      password: s.pw ?? "",
      otp: s.otp ? groups(BASE32, 8).join("") : "",
      notes: s.notes ?? "",
      favorite: s.fav ?? false,
      createdAt: created,
      updatedAt: Math.max(created, pwAt ?? created),
      passwordUpdatedAt: pwAt,
      deletedAt: s.deleted ? now - s.deleted * DAY : null,
      history,
    };
  }

  /** Builds the starting point a URL asks for. */
  preview(params: URLSearchParams): Preview {
    const p: Preview = {};
    const screen = params.get("screen");
    if (screen === "vault" || screen === "generator" || screen === "health" || screen === "settings" || screen === "deleted") p.screen = screen;
    const section = params.get("section");
    if (section === "security" || section === "browser" || section === "backup" || section === "updates") p.section = section;
    const item = params.get("item");
    if (item) p.item = item;
    if (params.get("edit") === "1") p.edit = true;
    if (params.get("new") === "1") p.create = true;
    const q = params.get("q");
    if (q) p.query = q;
    const step = params.get("step") as Step | null;
    if (this.phase === "onboarding" && step) {
      p.step = step;
      if (step === "authenticator") p.enrollment = this.pendingEnrollment = enrollment();
      if (step === "recovery") {
        this.pendingEnrollment = enrollment();
        p.recovery = this.pendingRecovery = this.recoveryKey();
      }
      if (step === "browser" || step === "import") {
        this.phase = "unlocked";
        this.touch(true);
      }
    }
    return p;
  }

  listen(event: string, handler: (payload: unknown) => void): () => void {
    let set = this.listeners.get(event);
    if (!set) this.listeners.set(event, (set = new Set()));
    set.add(handler);
    return () => set.delete(handler);
  }

  private emit<K extends keyof Events>(event: K, payload: Events[K]): void {
    for (const h of this.listeners.get(event) ?? []) h(structuredClone(payload));
  }

  private later(ms: number, fn: () => void): void {
    this.timers.push(window.setTimeout(fn, ms));
  }

  private wait(ms: number): Promise<void> {
    return new Promise((r) => setTimeout(r, ms * this.latency));
  }

  private state(): AppState {
    return {
      phase: this.phase,
      version: "0.1.0",
      channel: "testing",
      sealedBy: this.sealedBy,
      lockAt: this.phase === "unlocked" ? this.lockAt : null,
      lockSeconds: this.trustedUntil ? 30 * 86400 : this.settings.autoLockMinutes * 60,
      trustedUntil: this.trustedUntil,
      phoneLinked: this.phoneLinked,
      phoneLockPending: false,
      retryAt: this.retryAt && this.retryAt > Date.now() ? this.retryAt : null,
      needsRecovery: this.needsRecovery,
      saveFailed: this.saveFailed,
      lockedByGuard: this.lockedByGuard,
    };
  }

  /** Like the vault: 50 at most, 30 days, newest first. */
  private keep(host: string, createdAt = Date.now(), password?: string): void {
    const value = password ?? generate({ mode: "random", length: 20, upper: true, digits: true, symbols: true, readable: true, words: 4, separator: "-" }).value;
    const entry: Kept = { id: `g${hash(`${host}:${createdAt}:${value}`).toString(36)}`, host, createdAt, password: value };
    this.generated = [entry, ...this.generated.filter((g) => g.password !== value)].filter((g) => Date.now() - g.createdAt < 30 * DAY).slice(0, 50);
  }

  private kept(id: string): Kept {
    const g = this.generated.find((x) => x.id === id);
    if (!g) throw fail("not_found");
    return g;
  }

  private setPhase(phase: AppState["phase"]): void {
    this.phase = phase;
    if (phase === "unlocked") this.touch(true);
    if (phase !== "unlocked") {
      this.lockAt = null;
      this.trustedUntil = null;
      this.grant = false;
    }
    if (phase === "code") {
      this.codePhaseEnds = Date.now() + 2 * MINUTE;
      this.wrongCodes = 0;
    }
    this.emit("state", this.state());
  }

  /** Any use counts as input, like the real idle timer. */
  private touch(silent = false): void {
    if (this.phase !== "unlocked") return;
    this.lockAt = this.trustedUntil ?? Date.now() + this.settings.autoLockMinutes * MINUTE;
    if (!silent && Date.now() - this.lastStateSent > 5 * SECOND) {
      this.lastStateSent = Date.now();
      this.emit("state", this.state());
    }
  }

  private tick(): void {
    const now = Date.now();
    if (this.phase === "unlocked" && this.lockAt && now >= this.lockAt) this.setPhase("locked");
    if (this.phase === "code" && now >= this.codePhaseEnds) this.setPhase("locked");
    if (this.retryAt && now >= this.retryAt) {
      this.retryAt = null;
      this.emit("state", this.state());
    }
    if (this.browser.pending && now >= this.browser.pending.expiresAt) {
      this.browser.pending = null;
      this.emit("browser", structuredClone(this.browser));
    }
  }

  private requireUnlocked(): void {
    if (this.phase !== "unlocked") throw fail("locked");
  }

  private requireCode(): void {
    const s = this.settings.codeForSecrets;
    if (s === "unlock_only") return;
    if (s === "five_minutes" && Date.now() - this.lastCodeAt < 5 * MINUTE) return;
    if (this.grant) {
      if (s === "always") this.grant = false;
      return;
    }
    throw fail("code_required");
  }

  private item(id: string): Item {
    const it = this.items.find((i) => i.id === id);
    if (!it) throw fail("not_found");
    return it;
  }

  private checkCode(code: string): void {
    if (!/^\d{6}$/.test(code) || code === "000000") throw fail("wrong_code");
  }

  private recoveryKey(): RecoveryKey {
    this.recoveryGroups = groups(CROCKFORD, 8);
    const a = randomInt(8);
    let b = randomInt(7);
    if (b >= a) b += 1;
    return { groups: [...this.recoveryGroups], ask: [Math.min(a, b), Math.max(a, b)] };
  }

  private summary(it: Item): ItemSummary {
    const reused = !!it.password && this.items.some((o) => o !== it && !o.deletedAt && o.password === it.password);
    return {
      id: it.id,
      kind: it.kind,
      title: it.title,
      username: it.username,
      urls: [...it.urls],
      host: it.urls[0] ? host(it.urls[0]) : "",
      favorite: it.favorite,
      hasPassword: !!it.password,
      hasOtp: !!it.otp,
      hasNotes: !!it.notes,
      historyCount: it.history.length,
      strength: it.password ? estimate(it.password).score : null,
      reused,
      createdAt: it.createdAt,
      updatedAt: it.updatedAt,
      passwordUpdatedAt: it.passwordUpdatedAt,
      deletedAt: it.deletedAt,
    };
  }

  private health(): Health {
    const live = this.items.filter((i) => !i.deletedAt && i.password);
    if (!live.length) return { score: 100, weak: [], reused: [], old: [], insecure: [] };
    const weak = live.filter((i) => estimate(i.password).score <= 2).map((i) => i.id);
    const byPw = new Map<string, string[]>();
    for (const i of live) byPw.set(i.password, [...(byPw.get(i.password) ?? []), i.id]);
    const reused = [...byPw.values()].filter((g) => g.length > 1);
    const old = live.filter((i) => i.passwordUpdatedAt && Date.now() - i.passwordUpdatedAt > YEAR).map((i) => i.id);
    const insecure = live.filter((i) => i.urls.some((u) => u.startsWith("http://"))).map((i) => i.id);
    const reusedIds = new Set(reused.flat());
    const total = live.reduce((sum, i) => {
      let s = 1;
      if (weak.includes(i.id)) s -= 0.5;
      if (reusedIds.has(i.id)) s -= 0.35;
      if (old.includes(i.id)) s -= 0.15;
      if (insecure.includes(i.id)) s -= 0.2;
      return sum + Math.max(0, s);
    }, 0);
    return { score: Math.round((100 * total) / live.length), weak, reused, old, insecure };
  }

  private copied(): void {
    const seconds = this.settings.clipboardSeconds;
    window.clearTimeout(this.clipboardTimer);
    if (!seconds) return;
    this.emit("clipboard", { clearsAt: Date.now() + seconds * SECOND, seconds });
    this.clipboardTimer = window.setTimeout(() => this.emit("clipboard", null), seconds * SECOND);
  }

  private save(input: ItemInput): ItemSummary {
    const now = Date.now();
    const title = input.title.trim();
    if (!title) throw fail("invalid");
    if (input.otp && !validOtp(input.otp)) throw fail("invalid");
    const urls = input.urls.map((u) => u.trim()).filter(Boolean).map((u) => (/^[a-z]+:\/\//i.test(u) ? u : `https://${u}`));
    let it = input.id ? this.item(input.id) : null;
    if (!it) {
      const base = title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "item";
      let id = base;
      for (let n = 2; this.items.some((i) => i.id === id); n += 1) id = `${base}-${n}`;
      it = { id, kind: input.kind, title, username: "", urls: [], password: "", otp: "", notes: "", favorite: false, createdAt: now, updatedAt: now, passwordUpdatedAt: null, deletedAt: null, history: [] };
      this.items.push(it);
    }
    it.kind = input.kind;
    it.title = title;
    it.username = input.username.trim();
    it.urls = urls;
    it.favorite = input.favorite;
    if (input.password !== undefined) {
      const next = input.password ?? "";
      if (next !== it.password) {
        if (it.password) it.history = [{ password: it.password, replacedAt: now }, ...it.history].slice(0, 10);
        it.password = next;
        it.passwordUpdatedAt = next ? now : null;
      }
    }
    if (input.otp !== undefined) it.otp = (input.otp ?? "").replace(/\s/g, "");
    if (input.notes !== undefined) it.notes = input.notes ?? "";
    it.updatedAt = now;
    this.emit("items", null);
    return this.summary(it);
  }

  async invoke(command: string, args: Record<string, unknown> = {}): Promise<unknown> {
    const a = args as unknown as Args;
    this.touch();
    switch (command) {
      case "get_state":
        return this.state();

      case "strength":
        return (({ bits: _bits, ...s }) => s)(estimate(a.password));

      case "setup_begin": {
        await this.wait(700);
        if (estimate(a.password).score < 3) throw fail("weak_password");
        this.pendingEnrollment = enrollment();
        return this.pendingEnrollment;
      }
      case "setup_confirm": {
        await this.wait(300);
        if (!this.pendingEnrollment) throw fail("expired");
        this.checkCode(a.code);
        this.pendingRecovery = this.recoveryKey();
        return this.pendingRecovery;
      }
      case "setup_finish": {
        await this.wait(900);
        const r = this.pendingRecovery;
        if (!r) throw fail("expired");
        const norm = (s: string) => s.toUpperCase().replace(/[^0-9A-Z]/g, "").replace(/[IL]/g, "1").replace(/O/g, "0");
        const [x, y] = a.answers;
        if (norm(x) !== r.groups[r.ask[0]] || norm(y) !== r.groups[r.ask[1]]) throw fail("wrong_answer");
        this.items = [];
        this.pendingEnrollment = null;
        this.pendingRecovery = null;
        this.setPhase("unlocked");
        return;
      }
      case "setup_cancel":
        this.pendingEnrollment = null;
        this.pendingRecovery = null;
        return;

      case "pick_vault":
        await this.wait(400);
        return this.pickCancels ? null : "D:\\Backup\\Obskure\\vault.obsk";
      case "recover_begin": {
        await this.wait(1100);
        if (String(a.password).startsWith("wrong")) throw fail("wrong_password");
        const key = String(a.recoveryKey).toUpperCase().replace(/[^0-9A-Z]/g, "");
        if (key.length !== 32 || [...key].some((c) => !CROCKFORD.includes(c))) throw fail("wrong_recovery_key");
        this.pendingEnrollment = enrollment();
        return this.pendingEnrollment;
      }
      case "recover_confirm": {
        await this.wait(400);
        if (!this.pendingEnrollment) throw fail("expired");
        this.checkCode(a.code);
        this.pendingEnrollment = null;
        this.needsRecovery = false;
        if (!this.items.length) this.items = SEEDS.map((s, i) => this.fromSeed(s, i, Date.now()));
        this.setPhase("unlocked");
        this.lastCodeAt = Date.now();
        return;
      }

      case "unlock": {
        if (this.retryAt && this.retryAt > Date.now()) throw fail("throttled", { retryAt: this.retryAt });
        if (this.needsRecovery) throw fail("wrong_password");
        await this.wait(1100);
        if (String(a.password).startsWith("wrong")) {
          this.failedPasswords += 1;
          const waits = [5, 15, 60, 300];
          if (this.failedPasswords >= 5) {
            const w = waits[Math.min(this.failedPasswords - 5, waits.length - 1)]!;
            this.retryAt = Date.now() + w * SECOND;
            this.emit("state", this.state());
            throw fail("throttled", { retryAt: this.retryAt });
          }
          throw fail("wrong_password", { left: 5 - this.failedPasswords });
        }
        this.setPhase("code");
        return;
      }
      case "verify_code": {
        await this.wait(350);
        if (this.phase !== "code") throw fail("expired");
        try {
          this.checkCode(a.code);
        } catch (e) {
          // Wrong codes and wrong passwords share one count.
          this.wrongCodes += 1;
          this.failedPasswords += 1;
          const left = 5 - this.wrongCodes;
          if (left <= 0) {
            this.setPhase("locked");
            throw fail("wrong_code", { left: 0 });
          }
          throw fail("wrong_code", { left });
        }
        this.lastCodeAt = Date.now();
        this.failedPasswords = 0;
        this.lockedByGuard = false;
        this.trustedUntil = a.remember ? Date.now() + 30 * 86400000 : null;
        this.setPhase("unlocked");
        return;
      }
      case "lock":
        this.setPhase("locked");
        return;
      case "confirm_code": {
        await this.wait(300);
        this.requireUnlocked();
        this.checkCode(a.code);
        this.grant = true;
        this.lastCodeAt = Date.now();
        return;
      }

      case "list_items":
        this.requireUnlocked();
        await this.wait(120);
        return this.items.map((i) => this.summary(i));
      case "reveal": {
        this.requireUnlocked();
        const it = this.item(a.id);
        this.requireCode();
        await this.wait(80);
        return a.field === "password" ? it.password : a.field === "notes" ? it.notes : it.otp;
      }
      case "reveal_history": {
        this.requireUnlocked();
        const it = this.item(a.id);
        this.requireCode();
        await this.wait(80);
        return structuredClone(it.history);
      }
      case "otp": {
        this.requireUnlocked();
        const it = this.item(a.id);
        if (!it.otp) throw fail("not_found");
        const step = Math.floor(Date.now() / 30_000);
        const result: Otp = { code: totp(it.otp, step), period: 30, expiresAt: (step + 1) * 30_000 };
        return result;
      }
      case "copy": {
        this.requireUnlocked();
        const it = this.item(a.id);
        if (a.field !== "username") this.requireCode();
        const has = a.field === "username" ? it.username : a.field === "password" ? it.password : a.field === "otp" ? it.otp : it.notes;
        if (!has) throw fail("not_found");
        await this.wait(60);
        this.copied();
        return;
      }
      case "copy_text":
        if (this.phase !== "unlocked" && this.phase !== "onboarding") throw fail("locked");
        if (!a.value || a.value.length > 4096) throw fail("invalid");
        await this.wait(40);
        if (this.phase === "unlocked") this.keep("", Date.now(), a.value);
        this.copied();
        return;
      case "list_generated":
        this.requireUnlocked();
        await this.wait(60);
        this.generated = this.generated.filter((g) => Date.now() - g.createdAt < 30 * DAY);
        return this.generated.map(({ id, host, createdAt }) => ({ id, host, createdAt }));
      case "reveal_generated": {
        this.requireUnlocked();
        const g = this.kept(a.id);
        this.requireCode();
        await this.wait(80);
        return g.password;
      }
      case "copy_generated":
        this.requireUnlocked();
        this.kept(a.id);
        this.requireCode();
        await this.wait(60);
        this.copied();
        return;
      case "clear_generated":
        this.requireUnlocked();
        await this.wait(80);
        this.generated = [];
        return;
      case "save_item": {
        this.requireUnlocked();
        await this.wait(250);
        const saved = this.save(a.item);
        if (this.saveFailed) {
          this.saveFailed = false;
          this.emit("state", this.state());
        }
        return saved;
      }
      case "delete_item":
        this.requireUnlocked();
        this.item(a.id).deletedAt = Date.now();
        this.emit("items", null);
        return;
      case "restore_item":
        this.requireUnlocked();
        this.item(a.id).deletedAt = null;
        this.emit("items", null);
        return;
      case "purge_item":
        this.requireUnlocked();
        this.item(a.id);
        this.items = this.items.filter((i) => i.id !== a.id);
        this.emit("items", null);
        return;
      case "open_site":
        this.requireUnlocked();
        this.item(a.id);
        return;

      case "generate":
        return generate(a.options);
      case "health":
        this.requireUnlocked();
        await this.wait(150);
        return this.health();

      case "import_pick": {
        this.requireUnlocked();
        await this.wait(500);
        if (this.pickCancels) return null;
        const existing = new Set(this.items.filter((i) => !i.deletedAt).map((i) => i.title));
        const fresh = IMPORTED.filter(([t]) => !existing.has(t)).length;
        const skipped = this.skippedRows ? [...SKIPPED] : [];
        this.importPreview = {
          file: "C:\\Users\\maren\\Downloads\\Chrome Passwords.csv",
          source: "Chrome",
          total: IMPORTED.length + skipped.length,
          fresh,
          duplicates: IMPORTED.length - fresh,
          skipped,
        };
        return this.importPreview;
      }
      case "import_commit": {
        this.requireUnlocked();
        if (!this.importPreview) throw fail("expired");
        await this.wait(800);
        const existing = new Set(this.items.filter((i) => !i.deletedAt).map((i) => i.title));
        let added = 0;
        for (const [title, url, user] of IMPORTED) {
          if (existing.has(title)) continue;
          const g = generate({ mode: "random", length: 18, upper: true, digits: true, symbols: true, readable: false, words: 4, separator: "-" });
          this.save({ kind: "login", title, username: user, urls: [url], favorite: false, password: g.value });
          added += 1;
        }
        this.importPreview = null;
        return { added };
      }
      case "link_phone":
        this.requireUnlocked();
        this.checkCode(a.code);
        this.phoneLinked = true;
        this.emit("state", this.state());
        return { address: "100.64.0.1", groups: Array(8).fill("TEST") };
      case "unlink_phone":
        this.requireUnlocked();
        this.phoneLinked = false;
        this.emit("state", this.state());
        return;
      case "export_backup":
        this.requireUnlocked();
        await this.wait(700);
        return !this.pickCancels;

      case "get_settings":
        return { ...this.settings };
      case "set_settings": {
        const patch = a.patch;
        if (patch.autoLockMinutes !== undefined && (patch.autoLockMinutes < 1 || patch.autoLockMinutes > 240)) throw fail("invalid");
        if (patch.clipboardSeconds !== undefined && patch.clipboardSeconds !== 0 && (patch.clipboardSeconds < 10 || patch.clipboardSeconds > 120)) throw fail("invalid");
        if (patch.defaultEmail !== undefined) {
          const email = patch.defaultEmail;
          if (typeof email !== "string" || email.length > 254 || (email !== "" && !/^[^\s@]+@[^\s@]+$/.test(email))) throw fail("invalid");
        }
        if (patch.codeForSecrets !== undefined && STRICT[patch.codeForSecrets] < STRICT[this.settings.codeForSecrets]) {
          // Asking less often needs a code typed just now.
          if (!this.grant || Date.now() - this.lastCodeAt > MINUTE) throw fail("code_required");
          this.grant = false;
        }
        this.settings = { ...this.settings, ...patch };
        if (patch.autoLockMinutes !== undefined) {
          this.touch(true);
          this.emit("state", this.state());
        }
        return { ...this.settings };
      }
      case "change_master": {
        this.requireUnlocked();
        await this.wait(1200);
        if (String(a.current).startsWith("wrong")) throw fail("wrong_password");
        if (estimate(a.next).score < 3) throw fail("weak_password");
        this.checkCode(a.code);
        return;
      }
      case "reset_authenticator_begin": {
        this.requireUnlocked();
        await this.wait(1000);
        if (String(a.password).startsWith("wrong")) throw fail("wrong_password");
        this.checkCode(a.code);
        this.pendingEnrollment = enrollment();
        return this.pendingEnrollment;
      }
      case "reset_authenticator_confirm":
        this.requireUnlocked();
        await this.wait(300);
        if (!this.pendingEnrollment) throw fail("expired");
        this.checkCode(a.code);
        this.pendingEnrollment = null;
        return;
      case "new_recovery_key": {
        this.requireUnlocked();
        await this.wait(1100);
        if (String(a.password).startsWith("wrong")) throw fail("wrong_password");
        this.checkCode(a.code);
        return { groups: this.recoveryKey().groups };
      }
      case "print_recovery_key":
        await this.wait(300);
        return;

      case "browser_status":
        return structuredClone(this.browser);
      case "open_extensions_page":
      case "open_extension_folder":
        return;
      case "copy_extension_path":
        if (this.phase === "unlocked") this.copied();
        // The extension appears a little after the path is copied, as if loaded in Chrome.
        if (!this.browser.pending && !this.browser.browsers.some((b) => b.connected)) {
          this.later(2500 * this.latency, () => {
            this.browser.pending = { browser: "Chrome", code: String(100000 + randomInt(900000)), expiresAt: Date.now() + 2 * MINUTE };
            this.emit("browser", structuredClone(this.browser));
          });
        }
        return;
      case "answer_pairing": {
        const pending = this.browser.pending;
        if (!pending) throw fail("expired");
        this.browser.pending = null;
        if (a.allow) {
          const b: Browser = { id: `${pending.browser.toLowerCase()}-${Date.now()}`, name: pending.browser, connected: false, lastSeen: null };
          this.browser.browsers = [...this.browser.browsers.filter((x) => x.name !== b.name), b];
          // Like the real app: connected once the extension says hello again with its new key.
          this.later(300 * this.latency, () => {
            b.connected = true;
            b.lastSeen = Date.now();
            this.emit("browser", structuredClone(this.browser));
          });
        }
        this.emit("browser", structuredClone(this.browser));
        return;
      }
      case "forget_browser":
        this.browser.browsers = this.browser.browsers.filter((b) => b.id !== a.id);
        this.emit("browser", structuredClone(this.browser));
        return;

      case "update_status":
        return structuredClone(this.update);
      case "update_check": {
        this.update = { state: "checking", checkedAt: Date.now() };
        this.emit("update", this.update);
        await this.wait(1400);
        this.update = { state: "available", version: "0.2.0", notes: "Faster unlock on older TPMs.\nThe generator remembers your last choice." };
        this.emit("update", this.update);
        return structuredClone(this.update);
      }
      case "update_install": {
        if (this.update.state !== "available") throw fail("invalid");
        const version = this.update.version;
        this.update = { state: "downloading", version };
        this.emit("update", this.update);
        this.later(2200 * this.latency, () => {
          this.update = { state: "installing", version };
          this.emit("update", this.update);
        });
        return;
      }
    }
    throw fail("invalid");
  }
}

/** Installs the mock and returns where the UI should start. */
export function installMock(params: URLSearchParams): Preview {
  const mock = new MockBackend(params);
  useBackend({
    invoke: async (command, args) => structuredClone(await mock.invoke(command, args)),
    listen: async (event, handler) => mock.listen(event, handler as (p: unknown) => void),
  });
  return mock.preview(params);
}
