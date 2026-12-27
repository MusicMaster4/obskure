import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

import { checkRust, checkWeb, crateNames, networkCrates, scanText } from "./guard.mjs";

const dir = mkdtempSync(path.join(tmpdir(), "obskure-guard-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

const hits = (code) => scanText(code, "f.ts").map((f) => f.replace(/^f\.ts:\d+: /, ""));

describe("web rules catch network calls", () => {
  test.each([
    ["fetch('/x')", "fetch"],
    ["await fetch(url, { method: 'POST' })", "fetch"],
    ["window.fetch", "fetch"],
    ["globalThis . fetch(u)", "fetch"],
    ["const x = new XMLHttpRequest()", "XMLHttpRequest"],
    ["new WebSocket('ws://localhost')", "WebSocket"],
    ["new EventSource('/stream')", "EventSource"],
    ["navigator.sendBeacon('/b', d)", "sendBeacon"],
    ["importScripts('a.js')", "importScripts"],
    ['<img src="https://evil.example/p.png">', "remote src or href"],
    ["<script src='//cdn.example/x.js'></script>", "remote src or href"],
    ['<link href="https://fonts.example/css" rel="stylesheet">', "remote src or href"],
    ['<img src={"https://x.example/a.png"} />', "remote src or href"],
    ["background: url(https://x.example/bg.png)", "remote url()"],
    ["background: url('//x.example/bg.png')", "remote url()"],
    ['@import "https://x.example/a.css";', "remote @import"],
    ["const m = await import('https://x.example/m.js')", "remote import"],
    ["import x from 'https://x.example/m.js'", "remote import"],
    ["img.src = 'https://x.example/t.gif'", "remote script or style element"],
  ])("%s", (code, rule) => {
    expect(hits(code)).toContain(rule);
  });
});

describe("web rules leave ordinary code alone", () => {
  test.each([
    "const prefetch = () => refetch(1)",
    "api.listItems().then(render)",
    "<img src=\"/moon.png\">",
    "<img src={moon} />",
    "background: url(data:image/png;base64,AAAA)",
    'const ns = "http://www.w3.org/2000/svg"',
    '<svg xmlns="http://www.w3.org/2000/svg"></svg>',
    "// the app reaches GitHub through gh, never from here",
    'const help = "https://github.com/MusicMaster4/obskure"',
    "import { api } from './lib/api'",
    "chrome.runtime.connectNative('com.obskure.host')",
    "fetchPriority: 'high'",
  ])("%s", (code) => {
    expect(hits(code)).toEqual([]);
  });

  test("findings name the file and line", () => {
    expect(scanText("ok\nfetch(x)", "app/src/a.ts")).toEqual(["app/src/a.ts:2: fetch"]);
  });
});

describe("web scan over a tree", () => {
  test("sources and dist are scanned, node_modules is not", () => {
    mkdirSync(path.join(dir, "app", "src", "lib"), { recursive: true });
    mkdirSync(path.join(dir, "extension", "dist", "node_modules"), { recursive: true });
    writeFileSync(path.join(dir, "app", "src", "lib", "a.ts"), "export const a = 1;\n");
    writeFileSync(path.join(dir, "extension", "dist", "worker.js"), "x=1;new WebSocket(u)");
    writeFileSync(path.join(dir, "extension", "dist", "node_modules", "skip.js"), "fetch(u)");
    expect(checkWeb(dir)).toEqual(["extension/dist/worker.js:1: WebSocket"]);
  });

  test("a missing dist fails when it is required", () => {
    expect(checkWeb(dir, { requireDist: true })).toContain("app/dist is missing: build it before the guard");
  });
});

describe("rust rules", () => {
  test("cargo tree lines become crate names", () => {
    expect(crateNames("tauri v2.13.1\nreqwest v0.12.0 (*)\n\ntauri v2.13.1\nobskure v0.1.0 (H:\\x)\n")).toEqual(["obskure", "reqwest", "tauri"]);
  });

  test("HTTP, TLS and WebSocket crates are flagged, plumbing is not", () => {
    expect(networkCrates(["reqwest", "rustls", "tokio-tungstenite", "tauri-plugin-updater", "schannel"])).toHaveLength(5);
    expect(networkCrates(["tokio", "mio", "socket2", "http", "url", "windows", "tauri"])).toEqual([]);
  });

  test("the real Windows tree of the app and host is clean", () => {
    expect(checkRust()).toEqual([]);
  }, 60_000);
});
