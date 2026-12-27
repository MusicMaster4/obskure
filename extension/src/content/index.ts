/**
 * Content script. Runs in the isolated world of every http and https frame
 * and never puts code into the page's own world. The page is treated as
 * hostile: it can see that our UI exists, never what it shows, and nothing
 * it does on its own can make us fill.
 */
import { isObj, isStr } from "../shared/check";
import {
  parseWorkerMessage,
  type ConnState,
  type ContentMessage,
  type FillPart,
  type MenuItem,
  type MenuKind,
  type MenuReply,
  type WorkerMessage,
} from "../shared/messages";
import { Capture } from "./capture";
import type { Role } from "./classify";
import { setDigits, setValue } from "./fill";
import { scan, shadowRoots, type Field, type Group } from "./scan";
import { Bar } from "./ui/bar";
import { Host } from "./ui/host";
import { Menu } from "./ui/menu";
import { Moons, type MoonTarget } from "./ui/moons";
import { boxVisible, fieldVisible, inSight } from "./visible";

const SCAN_MS = 250;
const FULL_WALK_MS = 2000;
const TICK_MS = 1000;

const isTop = window === window.top;

function kindFor(role: Role, group: Group): MenuKind | null {
  if (role === "otp" || role === "otp-digit") return "otp";
  if (role === "new" || role === "confirm") return "new";
  if (role === "current") return "login";
  if (role === "username") return group.kind === "signup" ? null : "login";
  return null;
}

function partFor(group: Group): FillPart {
  if (group.kind === "username") return "username";
  if (group.kind === "change") return "password";
  const user = group.fields.some((f) => f.role === "username");
  const pass = group.fields.some((f) => f.role === "current");
  return user && pass ? "all" : pass ? "password" : "username";
}

const roleField = (g: Group, ...roles: Role[]) => g.fields.filter((f) => roles.includes(f.role));

function menuReply(r: unknown): MenuReply | null {
  if (!isObj(r) || !isStr(r.state, 16) || !isStr(r.host, 253) || !Array.isArray(r.items)) return null;
  const items = r.items.filter(
    (x): x is MenuItem => isObj(x) && isStr(x.id, 64, 1) && isStr(x.title, 1024) && isStr(x.username, 1024) && typeof x.otp === "boolean",
  );
  return { state: r.state as ConnState, host: r.host, items };
}

function start() {
  const host = new Host();
  let alive = true;
  let state: ConnState = "idle";
  let groups: Group[] = [];
  let roots: ShadowRoot[] = [];
  let lastWalk = 0;
  let reported = "";
  let lastFocus: HTMLInputElement | null = null;
  let scanTimer = 0;
  const observed = new WeakSet<ShadowRoot>();

  const send = async (m: ContentMessage): Promise<unknown> => {
    if (!alive) return null;
    try {
      return await chrome.runtime.sendMessage(m);
    } catch {
      if (!chrome.runtime?.id) teardown();
      return null;
    }
  };

  const groupOf = (el: HTMLInputElement) => groups.find((g) => g.fields.some((f) => f.el === el));
  const roleOf = (el: HTMLInputElement) => groupOf(el)?.fields.find((f) => f.el === el)?.role ?? null;

  /** Check for a field we are about to fill. Strict: on screen and uncovered, for fills nobody clicked and the field a click started from. */
  const fillable = (el: HTMLInputElement, strict: boolean) => {
    if (el.maxLength === 1) return boxVisible(el);
    return strict ? inSight(el, host.el) : fieldVisible(el);
  };

  function setState(next: ConnState) {
    if (next === state) return;
    state = next;
    moons.setPhase(state === "ready");
    if (menu.isOpen) menu.close(false);
  }

  function fillLogin(g: Group, c: { username?: string; password?: string }, auto: boolean, anchor: HTMLInputElement | null): boolean {
    let filled = false;
    const put = (f: Field | undefined, value: string | undefined) => {
      if (!f || !value) return;
      if (auto && f.el.value) return;
      if (!fillable(f.el, auto || f.el === anchor)) return;
      setValue(f.el, value);
      filled = true;
    };
    put(roleField(g, "username")[0], c.username);
    put(roleField(g, "current")[0], c.password);
    return filled;
  }

  function fillNew(g: Group, password: string): boolean {
    const targets = roleField(g, "new", "confirm").filter((f) => fillable(f.el, false));
    for (const f of targets) setValue(f.el, password);
    return targets.length > 0;
  }

  /** A password from the popup's generator: the new-password fields of the focused form, else the focused password field, else any new-password form. */
  function fillGenerated(password: string): boolean {
    const focused = lastFocus && lastFocus.isConnected ? lastFocus : null;
    const g = focused ? groupOf(focused) : undefined;
    if (g && (g.kind === "signup" || g.kind === "change") && fillNew(g, password)) return true;
    if (focused && focused.type === "password" && fillable(focused, false)) {
      setValue(focused, password);
      return true;
    }
    const other = targetGroup(["signup", "change"]);
    return !!other && fillNew(other, password);
  }

  function fillCode(g: Group, code: string): boolean {
    const digits = roleField(g, "otp-digit").map((f) => f.el);
    if (digits.length && digits.every((d) => boxVisible(d))) {
      setDigits(digits, code);
      return true;
    }
    const single = roleField(g, "otp")[0];
    if (!single || !fillable(single.el, false)) return false;
    setValue(single.el, code);
    return true;
  }

  /** For fills that did not start in our menu: the focused group, else the best visible one. */
  function targetGroup(kinds: Group["kind"][]): Group | null {
    const focused = lastFocus && lastFocus.isConnected ? groupOf(lastFocus) : undefined;
    if (focused && kinds.includes(focused.kind)) return focused;
    const visible = groups.filter((g) => kinds.includes(g.kind) && g.fields.some((f) => fillable(f.el, false)));
    return visible.find((g) => g.fields.some((f) => f.role === "current")) ?? visible[0] ?? null;
  }

  const menu = new Menu(host, {
    load: async (kind) => menuReply(await send({ t: "menu", kind })),
    pick: (item, kind) => void pick(item, kind),
    generate: () => void generate(),
    openApp: () => {
      menu.close(false);
      void send({ t: "open" });
    },
  });

  async function pick(item: MenuItem, kind: MenuKind) {
    const anchor = menu.field;
    const g = anchor && groupOf(anchor);
    if (!anchor || !g || !fillable(anchor, true)) return menu.close(false);
    menu.close(false);
    if (kind === "otp") {
      const r = await send({ t: "otp", id: item.id, dpr: devicePixelRatio });
      if (isObj(r) && isStr(r.code, 16, 4)) fillCode(g, r.code);
      return;
    }
    const r = await send({ t: "fill", id: item.id, part: partFor(g), dpr: devicePixelRatio });
    if (!isObj(r) || !fillable(anchor, true)) return;
    fillLogin(g, { username: isStr(r.username, 1024) ? r.username : undefined, password: isStr(r.password, 4096) ? r.password : undefined }, false, anchor);
  }

  async function generate() {
    const anchor = menu.field;
    const g = anchor && groupOf(anchor);
    menu.close(false);
    if (!anchor || !g || !fillable(anchor, true)) return;
    const r = await send({ t: "generate" });
    if (isObj(r) && isStr(r.password, 1024, 1)) fillNew(g, r.password);
  }

  const bar = new Bar(host, {
    save: async () => {
      const r = await send({ t: "bar", choice: "save" });
      return isObj(r) && r.ok === true;
    },
    dismiss: () => void send({ t: "bar", choice: "dismiss" }),
  });

  const moons = new Moons(host, (t: MoonTarget) => {
    // Like clicking the field itself, so typing and Escape work from here.
    if (!t.el.matches(":focus")) t.el.focus({ preventScroll: true });
    openMenu(t.el, t.kind, false);
  });

  function openMenu(el: HTMLInputElement, kind: MenuKind, keyboard: boolean) {
    if (!fieldVisible(el)) return;
    void menu.open(el, kind, keyboard);
  }

  const capture = new Capture({ groups: () => groups, send: (m) => void send(m) });

  function observe(root: ShadowRoot) {
    if (observed.has(root)) return;
    observed.add(root);
    roots.push(root);
    mo.observe(root, { childList: true, subtree: true, attributes: true, attributeFilter: ["type", "autocomplete", "hidden"] });
    capture.watchRoot(root);
  }

  /** Finds open shadow roots we do not watch yet. True when there were new ones. */
  function walkRoots(): boolean {
    lastWalk = performance.now();
    let found = false;
    for (const r of shadowRoots(document)) {
      if (observed.has(r)) continue;
      observe(r);
      found = true;
    }
    return found;
  }

  function rescan() {
    scanTimer = 0;
    if (!alive) return;
    if (performance.now() - lastWalk > FULL_WALK_MS) walkRoots();
    roots = roots.filter((r) => r.host.isConnected);
    groups = scan(roots);
    const targets: MoonTarget[] = [];
    for (const g of groups) {
      let digitDone = false;
      for (const f of g.fields) {
        if (f.role === "confirm") continue;
        if (f.role === "otp-digit") {
          const boxes = roleField(g, "otp-digit");
          if (!digitDone) targets.push({ el: boxes[boxes.length - 1]!.el, kind: "otp", outside: true });
          digitDone = true;
          continue;
        }
        const kind = kindFor(f.role, g);
        if (kind) targets.push({ el: f.el, kind });
      }
    }
    moons.set(targets);
    if (menu.isOpen && menu.field && !groupOf(menu.field)) menu.close(false);
    report();
  }

  function scheduleScan() {
    if (!scanTimer) scanTimer = window.setTimeout(rescan, SCAN_MS);
  }

  function report() {
    const fields = groups.length > 0;
    // Strict, so filling on load never even fetches a password for a field nobody can see.
    const visible = groups.some((g) => (g.kind === "login" || g.kind === "username") && g.fields.some((f) => fillable(f.el, true)));
    const loginShown = groups.some((g) => g.kind === "login" && g.fields.some((f) => f.role === "current" && fieldVisible(f.el)));
    const key = `${fields}${visible}${loginShown}`;
    if (key === reported) return;
    // Frames below the top only speak up once they have something to fill.
    if (!isTop && !fields && reported === "") return;
    reported = key;
    void send({ t: "frame", fields, visible, loginShown }).then((r) => {
      if (isObj(r) && isStr(r.state, 16)) setState(r.state as ConnState);
    });
  }

  const mo = new MutationObserver((records) => {
    for (const r of records) {
      for (const n of r.addedNodes) if (n instanceof Element) for (const sr of shadowRoots(n)) observe(sr);
    }
    scheduleScan();
  });
  mo.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["type", "autocomplete", "hidden"] });

  const onFocus = (e: FocusEvent) => {
    const t = e.composedPath()[0];
    if (!(t instanceof HTMLInputElement)) return;
    const root = t.getRootNode();
    if (root instanceof ShadowRoot && root.mode === "open" && !observed.has(root)) {
      observe(root);
      scheduleScan();
    }
    if (!roleOf(t)) return;
    if (lastFocus !== t) void send({ t: "focus" });
    lastFocus = t;
  };

  const onKey = (e: KeyboardEvent) => {
    if (!e.isTrusted) return;
    if (e.key === "Escape" && menu.isOpen) {
      // The Escape was meant for our menu, not for a page dialog behind it.
      e.stopPropagation();
      menu.close(document.activeElement === host.el);
      return;
    }
    const t = e.composedPath()[0];
    if (!(t instanceof HTMLInputElement)) return;
    const g = groupOf(t);
    const role = roleOf(t);
    if (!g || !role) return;
    if (e.key !== "ArrowDown" || e.ctrlKey || e.metaKey || e.shiftKey) return;
    // Leave the page's own suggestion lists alone unless Alt is held.
    const owned = t.getAttribute("aria-expanded") === "true" || t.getAttribute("role") === "combobox" || t.list !== null;
    if (owned && !e.altKey) return;
    const kind = kindFor(role, g);
    if (!kind) return;
    e.preventDefault();
    e.stopPropagation();
    openMenu(t, kind, true);
  };

  const onPointer = (e: PointerEvent) => {
    if (!menu.isOpen) return;
    const path = e.composedPath();
    if (path.includes(host.el) || (menu.field && path.includes(menu.field))) return;
    menu.close(false);
  };

  const onMessage = (raw: unknown, sender: chrome.runtime.MessageSender, respond: (r: unknown) => void) => {
    if (sender.id !== chrome.runtime.id || sender.tab) return false;
    const m = parseWorkerMessage(raw);
    if (!m) return false;
    respond(handle(m));
    return false;
  };

  function handle(m: WorkerMessage): { filled?: boolean; dpr?: number } {
    switch (m.t) {
      case "zoom":
        return { dpr: devicePixelRatio };
      case "state":
        setState(m.state);
        return {};
      case "bar":
        if (isTop) bar.show({ action: m.action, host: m.host, username: m.username, title: m.title });
        return {};
      case "bar-close":
        bar.hide();
        return {};
      case "fill": {
        if (m.auto && (!isTop || location.protocol !== "https:")) return { filled: false };
        if (m.mode === "new") return { filled: !!m.password && fillGenerated(m.password) };
        if (m.mode === "otp") {
          const g = targetGroup(["otp"]);
          return { filled: !!g && !!m.code && fillCode(g, m.code) };
        }
        const g = targetGroup(["login", "username", "change"]);
        return { filled: !!g && fillLogin(g, { username: m.username, password: m.password }, m.auto, null) };
      }
    }
  }

  const tick = window.setInterval(() => {
    if (!alive || document.hidden) return;
    // A shadow root attached to an element already in the page, say by a
    // component defined late, causes no mutation we could see.
    if (performance.now() - lastWalk > FULL_WALK_MS && walkRoots()) scheduleScan();
    if (groups.length === 0) return;
    report();
    moons.schedule();
  }, TICK_MS);

  /** The worker ignores pages in the back-forward cache or still prerendering, so speak up again once shown. */
  const onShown = () => {
    reported = "";
    report();
  };
  const onPageShow = (e: PageTransitionEvent) => {
    if (e.persisted) onShown();
  };

  window.addEventListener("focusin", onFocus, true);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("pointerdown", onPointer, true);
  window.addEventListener("pageshow", onPageShow);
  document.addEventListener("prerenderingchange", onShown);
  chrome.runtime.onMessage.addListener(onMessage);

  /** After the extension reloads, this copy is orphaned: take our UI out of the page. */
  function teardown() {
    if (!alive) return;
    alive = false;
    mo.disconnect();
    clearInterval(tick);
    clearTimeout(scanTimer);
    window.removeEventListener("focusin", onFocus, true);
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("pointerdown", onPointer, true);
    window.removeEventListener("pageshow", onPageShow);
    document.removeEventListener("prerenderingchange", onShown);
    menu.close(false);
    bar.hide();
    host.el.remove();
  }

  rescan();
}

// A sandboxed document has an opaque origin and may hold anyone's markup at
// the site's own address. Stay out; the worker refuses its messages anyway.
if (window.origin === location.origin) start();
