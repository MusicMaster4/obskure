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
  type FormKind,
  type MenuItem,
  type MenuKind,
  type MenuReply,
  type WorkerMessage,
} from "../shared/messages";
import { Capture } from "./capture";
import type { Role } from "./classify";
import { Fills, roleField } from "./fills";
import { scan, shadowRoots, shownInputs, type Group } from "./scan";
import { Signup } from "./signup";
import { touched, watchTyping } from "./typed";
import { Bar } from "./ui/bar";
import { Host } from "./ui/host";
import { Menu } from "./ui/menu";
import { Moons, type MoonTarget } from "./ui/moons";
import { fieldVisible } from "./visible";

const SCAN_MS = 250;
const FULL_WALK_MS = 2000;
const TICK_MS = 1000;
/** Attributes that add, remove or reveal fields. */
const WATCHED = ["type", "autocomplete", "hidden", "open"];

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

function menuReply(r: unknown): MenuReply | null {
  if (!isObj(r) || !isStr(r.state, 16) || !isStr(r.host, 253) || !Array.isArray(r.items)) return null;
  const items = r.items.filter(
    (x): x is MenuItem => isObj(x) && isStr(x.id, 64, 1) && isStr(x.title, 1024) && isStr(x.username, 1024) && typeof x.otp === "boolean",
  );
  return { state: r.state as ConnState, host: r.host, items };
}

function start() {
  const host = new Host();
  const fills = new Fills(() => host.el);
  let alive = true;
  let state: ConnState = "idle";
  let groups: Group[] = [];
  let roots: ShadowRoot[] = [];
  let lastWalk = 0;
  let reported = "";
  let shown = "";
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

  const groupOf = (el: HTMLInputElement) => groups.find((g) => g.fields.some((f) => f.el === el) || g.emails.includes(el));
  const roleOf = (el: HTMLInputElement) => groupOf(el)?.fields.find((f) => f.el === el)?.role ?? null;
  const focused = () => (lastFocus && lastFocus.isConnected ? lastFocus : null);

  function setState(next: ConnState) {
    if (next === state) return;
    const was = state;
    state = next;
    moons.setPhase(state === "ready");
    // A menu opened before the first answer asks the worker itself; only a real change makes what it shows stale.
    if (menu.isOpen && was !== "idle") {
      if (menu.isAuto || menu.openKind === "email") menu.close(false);
      else void menu.reload();
    }
    if (state !== "ready" && bar.kind === "signup") bar.hide();
  }

  /** A password from the popup's generator: the new-password fields of the focused form, else the focused password field, else any new-password form. */
  function fillGenerated(password: string): boolean {
    const el = focused();
    const g = el ? groupOf(el) : undefined;
    if (g && (g.kind === "signup" || g.kind === "change") && fills.password(g, password)) return true;
    if (el && el.type === "password" && fills.fillable(el, false)) {
      fills.put(el, password);
      return true;
    }
    const other = targetGroup(["signup", "change"]);
    return !!other && fills.password(other, password);
  }

  /** For fills that did not start in our menu: the focused group, else the best visible one. */
  function targetGroup(kinds: Group["kind"][]): Group | null {
    const el = focused();
    const g = el ? groupOf(el) : undefined;
    if (g && kinds.includes(g.kind)) return g;
    const visible = groups.filter((x) => kinds.includes(x.kind) && x.fields.some((f) => fills.fillable(f.el, false)));
    return visible.find((x) => x.fields.some((f) => f.role === "current")) ?? visible[0] ?? null;
  }

  const menu = new Menu(host, {
    load: (kind) => load(kind, true),
    pick: (item, kind) => void pick(item, kind),
    generate: () => void generate(),
    pickAddress: (a) => {
      const anchor = menu.field;
      menu.close(false);
      void signup.pickAddress(a, anchor);
    },
    openApp: () => {
      menu.close(false);
      void send({ t: "open" });
    },
  });

  async function load(kind: MenuKind, click: boolean) {
    return menuReply(await send({ t: "menu", kind, click }));
  }

  async function pick(item: MenuItem, kind: MenuKind) {
    const anchor = menu.field;
    const g = anchor && groupOf(anchor);
    if (!anchor || !g || !fills.fillable(anchor, true)) return menu.close(false);
    menu.close(false);
    if (kind === "otp") {
      const r = await send({ t: "otp", id: item.id, dpr: devicePixelRatio });
      if (isObj(r) && isStr(r.code, 16, 4)) fills.code(g, r.code);
      return;
    }
    const r = await send({ t: "fill", id: item.id, part: partFor(g), dpr: devicePixelRatio });
    if (!isObj(r) || !fills.fillable(anchor, true)) return;
    fills.login(g, { username: isStr(r.username, 1024) ? r.username : undefined, password: isStr(r.password, 4096) ? r.password : undefined }, false, anchor);
  }

  async function generate() {
    const anchor = menu.field;
    const g = anchor && groupOf(anchor);
    menu.close(false);
    if (!anchor || !g || !fills.fillable(anchor, true)) return;
    await signup.fillPassword(g);
  }

  const bar = new Bar(host, {
    save: async () => {
      const r = await send({ t: "bar", choice: "save" });
      return isObj(r) && r.ok === true;
    },
    undo: async () => {
      const r = await send({ t: "bar", choice: "undo" });
      return isObj(r) && r.ok === true;
    },
    dismiss: () => void send({ t: "bar", choice: "dismiss" }),
    use: () => void signup.useBar(),
    close: () => signup.closeBar(),
  });

  const signup = new Signup({
    isTop,
    groups: () => groups,
    groupOf,
    target: () => targetGroup(["login", "username", "signup", "change", "otp"]),
    menu,
    bar,
    fills,
    ui: () => host.el,
    state: () => state,
    load: (kind) => load(kind, false),
    send,
  });

  const moons = new Moons(host, (t: MoonTarget) => {
    // Like clicking the field itself, so typing and Escape work from here.
    if (!t.el.matches(":focus")) t.el.focus({ preventScroll: true });
    openMenu(t.el, t.kind, false);
  });

  function openMenu(el: HTMLInputElement, kind: MenuKind, keyboard: boolean) {
    if (!fieldVisible(el)) return;
    void menu.open(el, kind, { keyboard });
  }

  // A submit right after the page redrew its form: scan now rather than miss it.
  const freshGroups = () => {
    if (scanTimer) {
      clearTimeout(scanTimer);
      rescan();
    }
    return groups;
  };
  const capture = new Capture({ groups: freshGroups, send: (m) => void send(m) });

  function observe(root: ShadowRoot) {
    if (observed.has(root)) return;
    observed.add(root);
    roots.push(root);
    mo.observe(root, { childList: true, subtree: true, attributes: true, attributeFilter: WATCHED });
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
    shown = shownInputs(roots);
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
    signup.onScan();
  }

  function scheduleScan() {
    if (!scanTimer) scanTimer = window.setTimeout(rescan, SCAN_MS);
  }

  function report() {
    const fields = groups.length > 0;
    // Strict, so filling on load never even fetches a password for a field nobody can see, one already used, or a tab in the background.
    const open = (el: HTMLInputElement) => !el.value && !touched(el) && fills.fillable(el, true);
    const visible = !document.hidden && groups.some((g) => (g.kind === "login" || g.kind === "username") && g.fields.some((f) => open(f.el)));
    const forms = (["login", "signup", "change"] as FormKind[]).filter((k) =>
      groups.some((g) => g.kind === k && g.fields.some((f) => (f.role === "current" || f.role === "new") && fieldVisible(f.el))),
    );
    const key = `${fields}${visible}${forms.join()}`;
    if (key === reported) return;
    // Frames below the top only speak up once they have something to fill.
    if (!isTop && !fields && reported === "") return;
    reported = key;
    void send({ t: "frame", fields, visible, forms }).then((r) => {
      if (isObj(r) && isStr(r.state, 16)) setState(r.state as ConnState);
      signup.onScan();
    });
  }

  const mo = new MutationObserver((records) => {
    for (const r of records) {
      for (const n of r.addedNodes) if (n instanceof Element) for (const sr of shadowRoots(n)) observe(sr);
    }
    scheduleScan();
  });
  mo.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: WATCHED });

  const onFocus = (e: FocusEvent) => {
    const t = e.composedPath()[0];
    if (!(t instanceof HTMLInputElement)) return;
    const root = t.getRootNode();
    if (root instanceof ShadowRoot && root.mode === "open" && !observed.has(root)) {
      observe(root);
      scheduleScan();
    }
    signup.onFocus(t);
    if (!roleOf(t)) return;
    if (lastFocus !== t) void send({ t: "focus" });
    lastFocus = t;
  };

  const onInput = (e: Event) => {
    if (!e.isTrusted) return;
    const t = e.composedPath()[0];
    if (!(t instanceof HTMLInputElement)) return;
    // Typing in a field closes whatever of ours is open on it.
    if (menu.isOpen && menu.field === t) menu.close(false);
    signup.onInput(t);
  };

  const onKey = (e: KeyboardEvent) => {
    if (!e.isTrusted) return;
    if (e.key === "Escape" && (menu.isOpen || bar.kind === "signup")) {
      // The Escape was meant for what we showed, not for a page dialog behind it.
      e.stopPropagation();
      if (menu.isOpen) {
        if (menu.isAuto) signup.decline(menu.field);
        menu.close(document.activeElement === host.el);
      } else {
        signup.onEscape();
      }
      return;
    }
    const t = e.composedPath()[0];
    if (!(t instanceof HTMLInputElement)) return;
    if (e.key !== "ArrowDown" || e.ctrlKey || e.metaKey || e.shiftKey) return;
    // An offer we showed by ourselves: the arrow takes the keyboard into it.
    if (menu.isOpen && (menu.isAuto || menu.openKind === "email") && (menu.field === t || groupOf(t) === (menu.field && groupOf(menu.field)))) {
      e.preventDefault();
      e.stopPropagation();
      menu.focusFirst();
      return;
    }
    const g = groupOf(t);
    const role = roleOf(t);
    if (!g || !role) return;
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
    if (!e.isTrusted) return;
    const path = e.composedPath();
    if (menu.isOpen && !path.includes(host.el) && !(menu.field && path.includes(menu.field))) menu.close(false);
    const t = path[0];
    if (t instanceof HTMLInputElement && e.button === 0) queueMicrotask(() => signup.onPointerDown(t));
  };

  const onMessage = (raw: unknown, sender: chrome.runtime.MessageSender, respond: (r: unknown) => void) => {
    if (sender.id !== chrome.runtime.id || sender.tab) return false;
    const m = parseWorkerMessage(raw);
    if (!m) return false;
    respond(handle(m));
    return false;
  };

  function handle(m: WorkerMessage): object {
    switch (m.t) {
      case "zoom":
        return { dpr: devicePixelRatio };
      case "state":
        setState(m.state);
        return {};
      case "bar": {
        if (!isTop) return {};
        const offer = { host: m.host, username: m.username, title: m.title };
        if (m.action === "saved") bar.saved({ ...offer, action: "save" }, m.ms ?? 8000);
        else bar.ask({ ...offer, action: m.action });
        return {};
      }
      case "bar-close":
        if (bar.kind !== "signup") bar.hide();
        return {};
      case "command":
        return signup.command();
      case "open-menu": {
        const g = targetGroup(["login", "username", "change", "otp"]);
        const el = focused() && g && groupOf(focused()!) === g ? focused()! : g?.fields.find((f) => fills.fillable(f.el, false))?.el;
        const role = el && roleOf(el);
        const kind = g && role ? kindFor(role, g) : null;
        if (el && kind) openMenu(el, kind, true);
        return {};
      }
      case "fill": {
        if (m.auto && (!isTop || document.hidden || location.protocol !== "https:")) return { filled: false };
        if (m.mode === "signup") return { filled: signup.fillFromCommand(m.username, m.password) };
        if (m.mode === "new") return { filled: !!m.password && fillGenerated(m.password) };
        if (m.mode === "otp") {
          const g = targetGroup(["otp"]);
          return { filled: !!g && !!m.code && fills.code(g, m.code) };
        }
        const g = targetGroup(["login", "username", "change"]);
        return { filled: !!g && fills.login(g, { username: m.username, password: m.password }, m.auto, null) };
      }
    }
  }

  const tick = window.setInterval(() => {
    if (!alive || document.hidden) return;
    // A shadow root attached to an element already in the page, say by a
    // component defined late, causes no mutation we could see.
    if (performance.now() - lastWalk > FULL_WALK_MS && walkRoots()) scheduleScan();
    else if (shownInputs(roots) !== shown) scheduleScan();
    if (groups.length === 0) return;
    report();
    moons.schedule();
    signup.onScan();
  }, TICK_MS);

  /** The worker ignores pages in the back-forward cache or still prerendering, so speak up again once shown. */
  const onShown = () => {
    reported = "";
    report();
  };
  const onVisibility = () => report();
  const onPageShow = (e: PageTransitionEvent) => {
    if (e.persisted) onShown();
  };

  watchTyping();
  window.addEventListener("focusin", onFocus, true);
  window.addEventListener("input", onInput, true);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("pointerdown", onPointer, true);
  window.addEventListener("pageshow", onPageShow);
  document.addEventListener("prerenderingchange", onShown);
  document.addEventListener("visibilitychange", onVisibility);
  chrome.runtime.onMessage.addListener(onMessage);

  /** After the extension reloads, this copy is orphaned: take our UI out of the page. */
  function teardown() {
    if (!alive) return;
    alive = false;
    mo.disconnect();
    clearInterval(tick);
    clearTimeout(scanTimer);
    window.removeEventListener("focusin", onFocus, true);
    window.removeEventListener("input", onInput, true);
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("pointerdown", onPointer, true);
    window.removeEventListener("pageshow", onPageShow);
    document.removeEventListener("prerenderingchange", onShown);
    document.removeEventListener("visibilitychange", onVisibility);
    menu.close(false);
    bar.hide();
    host.el.remove();
  }

  rescan();
}

// A sandboxed document has an opaque origin and may hold anyone's markup at
// the site's own address. Stay out; the worker refuses its messages anyway.
if (window.origin === location.origin) start();
